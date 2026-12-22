use std::time::Instant;

use segoro_core::autocomplete::AutocompleteEngine;
use segoro_core::profiles::VISUAL_BELL_DURATION_SECS;
use segoro_core::pty::PtySession;
use segoro_core::ssh::SavedServer;
use segoro_core::terminal::TerminalEmulator;

pub struct TabSession {
    pub label: String,
    pub is_remote: bool,
    pub emulator: TerminalEmulator,
    pub pty: Option<PtySession>,
    pub autocomplete: AutocompleteEngine,
    pub scroll_offset: usize,
    pub pending_danger_confirm: bool,
    pub last_bell_count: u64,
    pub visual_bell_until: Option<Instant>,
}

impl TabSession {
    pub fn spawn_local(id: usize, cols: usize, rows: usize) -> Self {
        let mut emulator = TerminalEmulator::new(cols, rows);
        let cwd = std::env::var("HOME").ok();
        let pty = match PtySession::spawn_shell(cols, rows, cwd.as_deref()) {
            Ok(p) => Some(p),
            Err(e) => {
                emulator.feed(format!("\x1b[31mFailed to spawn shell: {}\x1b[0m\r\n", e).as_bytes());
                None
            }
        };
        let mut ac = AutocompleteEngine::new();
        ac.recompute(cwd.as_deref(), &[], &[]);
        Self {
            label: format!("zsh #{}", id),
            is_remote: false,
            emulator,
            pty,
            autocomplete: ac,
            scroll_offset: 0,
            pending_danger_confirm: false,
            last_bell_count: 0,
            visual_bell_until: None,
        }
    }

    pub fn spawn_remote(_id: usize, server: &SavedServer, cols: usize, rows: usize) -> Self {
        let mut emulator = TerminalEmulator::new(cols, rows);
        let title = if server.name.trim().is_empty() {
            server.display_target()
        } else {
            server.name.clone()
        };
        emulator.title = title.clone();

        let pty = match server.build_command() {
            Ok((prog, argv)) => {
                let banner = format!(
                    "\x1b[36m[segoro]\x1b[0m Connecting via \x1b[1m{}\x1b[0m...\r\n",
                    argv.join(" ")
                );
                emulator.feed(banner.as_bytes());
                match PtySession::spawn_program(&prog, &argv, cols, rows, None) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        emulator.feed(
                            format!("\x1b[31mConnection launch failed: {}\x1b[0m\r\n", e).as_bytes(),
                        );
                        None
                    }
                }
            }
            Err(e) => {
                emulator.feed(
                    format!("\x1b[31mInvalid server configuration: {}\x1b[0m\r\n", e).as_bytes(),
                );
                None
            }
        };

        let mut ac = AutocompleteEngine::new();
        ac.recompute(None, &[], &[]);

        Self {
            label: format!("{} {}", server.protocol.short_label(), title),
            is_remote: true,
            emulator,
            pty,
            autocomplete: ac,
            scroll_offset: 0,
            pending_danger_confirm: false,
            last_bell_count: 0,
            visual_bell_until: None,
        }
    }

    pub fn send_bytes(&mut self, data: &[u8]) {
        if let Some(ref pty) = self.pty {
            let _ = pty.write_bytes(data);
        }
        self.scroll_offset = 0;
    }

    pub fn poll_pty(&mut self) -> bool {
        if let Some(ref pty) = self.pty {
            let bytes = pty.drain_output();
            if !bytes.is_empty() {
                self.emulator.feed(&bytes);
                if self.emulator.bell_count > self.last_bell_count {
                    self.last_bell_count = self.emulator.bell_count;
                    self.visual_bell_until = Some(
                        Instant::now()
                            + std::time::Duration::from_secs_f32(VISUAL_BELL_DURATION_SECS),
                    );
                }
                return true;
            }
        }
        false
    }

    pub fn is_alive(&self) -> bool {
        self.pty.as_ref().map(|p| p.is_alive()).unwrap_or(false)
    }

    pub fn resize_if_needed(&mut self, cols: usize, rows: usize) {
        if cols != self.emulator.cols || rows != self.emulator.rows {
            self.emulator.resize(cols, rows);
            if let Some(ref pty) = self.pty {
                pty.resize(self.emulator.cols, self.emulator.rows);
            }
        }
    }
}
