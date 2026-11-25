use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    Vec2,
};

use crate::core::autocomplete::{
    AutocompleteEngine, SafetySeverity, SuggestionKind,
};
use crate::core::profiles::{
    builtin_profiles, CursorStyle, Rgb, TerminalProfile, CURSOR_BLINK_INTERVAL_SECS, DEFAULT_COLS,
    DEFAULT_ROWS, VISUAL_BELL_DURATION_SECS,
};
use crate::core::pty::PtySession;
use crate::core::ssh::{
    discover_ssh_hosts, load_saved_servers, parse_remote_url, save_servers, DiscoveredSshHost,
    RemoteProtocol, SavedServer,
};
use crate::core::terminal::TerminalEmulator;

fn rgb_to_c32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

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
                emulator.feed(format!("\x1b[31mInvalid server configuration: {}\x1b[0m\r\n", e).as_bytes());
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

pub struct SshFormState {
    pub name: String,
    pub protocol: RemoteProtocol,
    pub host: String,
    pub port_text: String,
    pub username: String,
    pub identity_file: String,
    pub quick_url: String,
    pub error: Option<String>,
}

impl Default for SshFormState {
    fn default() -> Self {
        Self {
            name: String::new(),
            protocol: RemoteProtocol::Ssh,
            host: String::new(),
            port_text: "22".to_string(),
            username: std::env::var("USER").unwrap_or_default(),
            identity_file: String::new(),
            quick_url: String::new(),
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobileGuideTab {
    Android,
    Ios,
}

#[derive(Debug, Clone)]
struct MobileToolchainStatus {
    apk_exists: bool,
    apk_path: PathBuf,
    has_adb: bool,
    usb_android_connected: bool,
    has_java: bool,
    has_android_sdk: bool,
    has_cargo_ndk: bool,
    has_android_rust_target: bool,
    has_xcode: bool,
    has_ios_rust_target: bool,
}

impl MobileToolchainStatus {
    fn detect() -> Self {
        let cmd_ok = |prog: &str, args: &[&str]| -> bool {
            std::process::Command::new(prog)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };

        let rust_targets = std::process::Command::new("rustup")
            .args(["target", "list", "--installed"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();

        let adb_devices_out = std::process::Command::new("adb")
            .args(["devices"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let usb_android_connected = adb_devices_out
            .lines()
            .skip(1)
            .any(|l| l.trim().ends_with("device"));

        let home = std::env::var("HOME").unwrap_or_default();
        let default_sdk = PathBuf::from(&home).join("Library/Android/sdk");
        let brew_sdk = PathBuf::from("/opt/homebrew/share/android-commandlinetools");
        let has_android_sdk = std::env::var("ANDROID_HOME").map(|v| !v.is_empty()).unwrap_or(false)
            || std::env::var("ANDROID_NDK_HOME").map(|v| !v.is_empty()).unwrap_or(false)
            || default_sdk.exists()
            || brew_sdk.exists();

        let has_java = cmd_ok("java", &["-version"])
            || PathBuf::from("/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home/bin/java").exists();

        let apk_path = resolve_mobile_dir().join("segoro-terminal.apk");
        let apk_exists = apk_path.exists();

        Self {
            apk_exists,
            apk_path,
            has_adb: cmd_ok("adb", &["--version"]),
            usb_android_connected,
            has_java,
            has_android_sdk,
            has_cargo_ndk: cmd_ok("cargo-ndk", &["--version"]),
            has_android_rust_target: rust_targets.lines().any(|l| l.trim() == "aarch64-linux-android"),
            has_xcode: cmd_ok("xcodebuild", &["-version"]),
            has_ios_rust_target: rust_targets.lines().any(|l| l.trim() == "aarch64-apple-ios"),
        }
    }
}

fn resolve_mobile_dir() -> PathBuf {
    // Check relative to current working directory or executable parent (target/debug -> app/)
    let cwd_mobile = PathBuf::from("mobile");
    if cwd_mobile.exists() {
        return cwd_mobile;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(app_root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let candidate = app_root.join("mobile");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    cwd_mobile
}

pub struct SegoroApp {
    tabs: Vec<TabSession>,
    active_tab: usize,
    next_tab_id: usize,
    profiles: Vec<TerminalProfile>,
    active_profile_idx: usize,
    saved_servers: Vec<SavedServer>,
    ssh_hosts: Vec<DiscoveredSshHost>,
    ssh_form: SshFormState,

    // UI Panels & Modes
    show_ssh_drawer: bool,
    show_find_bar: bool,
    show_install_modal: bool,
    mobile_guide_tab: MobileGuideTab,
    toolchain_status: Option<MobileToolchainStatus>,
    mobile_mode: bool,
    find_query: String,
    sticky_ctrl: bool,
    sticky_alt: bool,
    started_at: Instant,

    // Screenshot automation mode (--screenshot <file.png>)
    screenshot_path: Option<PathBuf>,
    frame_count: u64,
    screenshot_requested: bool,
    screenshot_done: Arc<AtomicBool>,
}

impl SegoroApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        screenshot_path: Option<PathBuf>,
        start_mobile: bool,
    ) -> Self {
        let profiles = builtin_profiles();
        let saved_servers = load_saved_servers();
        let ssh_hosts = discover_ssh_hosts();

        let mut tab = TabSession::spawn_local(1, DEFAULT_COLS, DEFAULT_ROWS);
        let cwd = tab.emulator.current_dir.clone();
        tab.autocomplete
            .recompute(cwd.as_deref(), &saved_servers, &ssh_hosts);

        // Configure dark visual defaults aligned with Pro profile.
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(18, 20, 26);
        visuals.window_fill = Color32::from_rgb(22, 25, 32);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(32, 36, 46);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 50, 64);
        visuals.widgets.active.bg_fill = Color32::from_rgb(58, 114, 214);
        visuals.selection.bg_fill = Color32::from_rgb(56, 110, 206);
        cc.egui_ctx.set_visuals(visuals);

        Self {
            tabs: vec![tab],
            active_tab: 0,
            next_tab_id: 2,
            profiles,
            active_profile_idx: 0, // Pro (dark)
            saved_servers,
            ssh_hosts,
            ssh_form: SshFormState::default(),
            show_ssh_drawer: !start_mobile,
            show_find_bar: false,
            show_install_modal: false,
            mobile_guide_tab: MobileGuideTab::Android,
            toolchain_status: None,
            mobile_mode: start_mobile,
            find_query: String::new(),
            sticky_ctrl: false,
            sticky_alt: false,
            started_at: Instant::now(),
            screenshot_path,
            frame_count: 0,
            screenshot_requested: false,
            screenshot_done: Arc::new(AtomicBool::new(false)),
        }
    }

    fn current_profile(&self) -> &TerminalProfile {
        &self.profiles[self.active_profile_idx]
    }

    fn spawn_new_local_tab(&mut self) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let (cols, rows) = self
            .tabs
            .get(self.active_tab)
            .map(|t| (t.emulator.cols, t.emulator.rows))
            .unwrap_or((DEFAULT_COLS, DEFAULT_ROWS));
        let mut tab = TabSession::spawn_local(id, cols, rows);
        let cwd = tab.emulator.current_dir.clone();
        tab.autocomplete
            .recompute(cwd.as_deref(), &self.saved_servers, &self.ssh_hosts);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    fn connect_server(&mut self, server: &SavedServer) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let (cols, rows) = self
            .tabs
            .get(self.active_tab)
            .map(|t| (t.emulator.cols, t.emulator.rows))
            .unwrap_or((DEFAULT_COLS, DEFAULT_ROWS));
        let mut tab = TabSession::spawn_remote(id, server, cols, rows);
        tab.autocomplete
            .recompute(None, &self.saved_servers, &self.ssh_hosts);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        if self.mobile_mode {
            self.show_ssh_drawer = false;
        }
    }

    fn spawn_command_tab(&mut self, label: &str, program: &str, argv: &[String]) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let (cols, rows) = self
            .tabs
            .get(self.active_tab)
            .map(|t| (t.emulator.cols, t.emulator.rows))
            .unwrap_or((DEFAULT_COLS, DEFAULT_ROWS));
        let mut emulator = TerminalEmulator::new(cols, rows);
        emulator.title = label.to_string();
        let pty = match PtySession::spawn_program(program, argv, cols, rows, None) {
            Ok(p) => Some(p),
            Err(e) => {
                emulator.feed(format!("\x1b[31mFailed to launch {}: {}\x1b[0m\r\n", label, e).as_bytes());
                None
            }
        };
        let mut ac = AutocompleteEngine::new();
        ac.recompute(None, &self.saved_servers, &self.ssh_hosts);
        self.tabs.push(TabSession {
            label: format!("{} #{}", label, id),
            is_remote: false,
            emulator,
            pty,
            autocomplete: ac,
            scroll_offset: 0,
            pending_danger_confirm: false,
            last_bell_count: 0,
            visual_bell_until: None,
        });
        self.active_tab = self.tabs.len() - 1;
    }

    fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
    }

    fn handle_screenshot_lifecycle(&mut self, ctx: &egui::Context) {
        let Some(ref path) = self.screenshot_path else {
            return;
        };
        self.frame_count += 1;
        ctx.request_repaint();

        if self.screenshot_done.load(Ordering::SeqCst) || self.frame_count > 260 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if !self.screenshot_requested && self.frame_count >= 120 {
            self.screenshot_requested = true;
            let out_path = path.clone();
            let done = Arc::clone(&self.screenshot_done);
            ctx.request_screenshot(move |image: Arc<egui::ColorImage>| {
                if let Err(err) = save_color_image_png(&out_path, &image) {
                    eprintln!("Screenshot save failed: {}", err);
                }
                done.store(true, Ordering::SeqCst);
            });
        }
    }

    fn process_terminal_keyboard(&mut self, ctx: &egui::Context) {
        // Don't hijack typing when a TextEdit (SSH form or Find box) has focus.
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        let events = ctx.input(|i| i.events.clone());
        let saved_servers = self.saved_servers.clone();
        let ssh_hosts = self.ssh_hosts.clone();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let cwd = tab.emulator.current_dir.clone();

        for event in events {
            match event {
                egui::Event::Paste(text) => {
                    let bytes = tab.emulator.format_paste(&text);
                    tab.send_bytes(&bytes);
                    tab.autocomplete
                        .push_str(&text, cwd.as_deref(), &saved_servers, &ssh_hosts);
                }
                egui::Event::Text(text) => {
                    if self.sticky_ctrl {
                        for ch in text.chars() {
                            if let Some(ctrl_byte) = char_to_ctrl_byte(ch) {
                                tab.send_bytes(&[ctrl_byte]);
                                if ctrl_byte == 0x03 || ctrl_byte == 0x15 {
                                    tab.autocomplete.clear_line(
                                        cwd.as_deref(),
                                        &saved_servers,
                                        &ssh_hosts,
                                    );
                                }
                            }
                        }
                        self.sticky_ctrl = false;
                        continue;
                    }
                    if self.sticky_alt {
                        for ch in text.chars() {
                            let mut seq = vec![0x1B];
                            let mut buf = [0u8; 4];
                            seq.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                            tab.send_bytes(&seq);
                        }
                        self.sticky_alt = false;
                        continue;
                    }
                    tab.pending_danger_confirm = false;
                    tab.send_bytes(text.as_bytes());
                    tab.autocomplete
                        .push_str(&text, cwd.as_deref(), &saved_servers, &ssh_hosts);
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // Global app shortcuts (Cmd on macOS)
                    if modifiers.command && !modifiers.ctrl {
                        match key {
                            Key::T => {
                                self.spawn_new_local_tab();
                                return;
                            }
                            Key::W => {
                                let idx = self.active_tab;
                                self.close_tab(idx);
                                return;
                            }
                            Key::F => {
                                self.show_find_bar = !self.show_find_bar;
                                return;
                            }
                            Key::K if modifiers.shift => {
                                self.show_ssh_drawer = !self.show_ssh_drawer;
                                return;
                            }
                            Key::K => {
                                tab.emulator.clear_all();
                                tab.send_bytes(b"\x0c");
                                return;
                            }
                            Key::C => {
                                let copy_txt = tab.emulator.visible_text();
                                ctx.copy_text(copy_txt);
                                return;
                            }
                            _ => {}
                        }
                    }

                    // Ctrl+<letter> combinations
                    if modifiers.ctrl || self.sticky_ctrl {
                        if let Some(ctrl_byte) = key_to_ctrl_byte(key) {
                            self.sticky_ctrl = false;
                            tab.pending_danger_confirm = false;
                            tab.send_bytes(&[ctrl_byte]);
                            match ctrl_byte {
                                0x03 | 0x15 | 0x04 => {
                                    tab.autocomplete.clear_line(
                                        cwd.as_deref(),
                                        &saved_servers,
                                        &ssh_hosts,
                                    );
                                }
                                0x17 => {
                                    tab.autocomplete.delete_word(
                                        cwd.as_deref(),
                                        &saved_servers,
                                        &ssh_hosts,
                                    );
                                }
                                _ => {}
                            }
                            continue;
                        }
                    }

                    // Key mappings matching macOS Terminal keyMappings.plist
                    let app_cursor = tab.emulator.app_cursor_keys;
                    match key {
                        Key::Enter => {
                            let is_danger = tab
                                .autocomplete
                                .state
                                .safety_warning
                                .as_ref()
                                .map(|w| w.severity == SafetySeverity::Danger)
                                .unwrap_or(false);
                            if is_danger && !tab.pending_danger_confirm && !modifiers.shift {
                                tab.pending_danger_confirm = true;
                            } else {
                                tab.pending_danger_confirm = false;
                                tab.send_bytes(b"\r");
                                tab.autocomplete.on_enter(
                                    cwd.as_deref(),
                                    &saved_servers,
                                    &ssh_hosts,
                                );
                            }
                        }
                        Key::Backspace => {
                            tab.pending_danger_confirm = false;
                            tab.send_bytes(&[0x7F]);
                            tab.autocomplete.backspace(
                                cwd.as_deref(),
                                &saved_servers,
                                &ssh_hosts,
                            );
                        }
                        Key::Tab => {
                            if modifiers.shift {
                                tab.autocomplete.select_next();
                            } else if !tab.autocomplete.state.current_line.trim().is_empty()
                                && !tab.autocomplete.state.suggestions.is_empty()
                            {
                                let idx = tab.autocomplete.state.selected_index;
                                if let Some(bytes) = tab.autocomplete.accept_suggestion(
                                    idx,
                                    cwd.as_deref(),
                                    &saved_servers,
                                    &ssh_hosts,
                                ) {
                                    tab.send_bytes(&bytes);
                                }
                            } else {
                                tab.send_bytes(b"\t");
                            }
                        }
                        Key::Escape => {
                            tab.pending_danger_confirm = false;
                            tab.send_bytes(&[0x1B]);
                        }
                        Key::Delete => {
                            let seq: &[u8] = if modifiers.ctrl {
                                b"\x1b[3;5~"
                            } else if modifiers.shift {
                                b"\x1b[3;2~"
                            } else {
                                b"\x1b[3~"
                            };
                            tab.send_bytes(seq);
                        }
                        Key::ArrowUp => {
                            tab.send_bytes(if app_cursor { b"\x1bOA" } else { b"\x1b[A" });
                        }
                        Key::ArrowDown => {
                            tab.send_bytes(if app_cursor { b"\x1bOB" } else { b"\x1b[B" });
                        }
                        Key::ArrowRight => {
                            let seq: &[u8] = if modifiers.alt {
                                b"\x1bf" // keyMappings.plist ~F703
                            } else if modifiers.ctrl {
                                b"\x1b[1;5C" // ^F703
                            } else if modifiers.shift {
                                b"\x1b[1;2C" // $F703
                            } else if app_cursor {
                                b"\x1bOC"
                            } else {
                                b"\x1b[C"
                            };
                            tab.send_bytes(seq);
                        }
                        Key::ArrowLeft => {
                            let seq: &[u8] = if modifiers.alt {
                                b"\x1bb" // keyMappings.plist ~F702
                            } else if modifiers.ctrl {
                                b"\x1b[1;5D" // ^F702
                            } else if modifiers.shift {
                                b"\x1b[1;2D" // $F702
                            } else if app_cursor {
                                b"\x1bOD"
                            } else {
                                b"\x1b[D"
                            };
                            tab.send_bytes(seq);
                        }
                        Key::Home => tab.send_bytes(b"\x1b[H"),
                        Key::End => tab.send_bytes(b"\x1b[F"),
                        Key::PageUp => {
                            let max_scroll = tab.emulator.scrollback.len();
                            tab.scroll_offset = (tab.scroll_offset + 10).min(max_scroll);
                        }
                        Key::PageDown => {
                            tab.scroll_offset = tab.scroll_offset.saturating_sub(10);
                        }
                        Key::F1 => tab.send_bytes(b"\x1bOP"),
                        Key::F2 => tab.send_bytes(b"\x1bOQ"),
                        Key::F3 => tab.send_bytes(b"\x1bOR"),
                        Key::F4 => tab.send_bytes(b"\x1bOS"),
                        Key::F5 => tab.send_bytes(b"\x1b[15~"),
                        Key::F6 => tab.send_bytes(b"\x1b[17~"),
                        Key::F7 => tab.send_bytes(b"\x1b[18~"),
                        Key::F8 => tab.send_bytes(b"\x1b[19~"),
                        Key::F9 => tab.send_bytes(b"\x1b[20~"),
                        Key::F10 => tab.send_bytes(b"\x1b[21~"),
                        Key::F11 => tab.send_bytes(b"\x1b[23~"),
                        Key::F12 => tab.send_bytes(b"\x1b[24~"),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        let mut tab_to_select = None;
        let mut tab_to_close = None;
        let mut spawn_local = false;

        egui::Frame::new()
            .fill(Color32::from_rgb(20, 23, 30))
            .inner_margin(egui::Margin::symmetric(12, 7))
            .stroke(Stroke::new(1.0, Color32::from_rgb(38, 44, 56)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Brand mark
                    ui.label(
                        RichText::new("SEGORO")
                            .strong()
                            .size(13.0)
                            .color(Color32::from_rgb(112, 184, 255)),
                    );
                    ui.label(
                        RichText::new("Rust Terminal")
                            .size(11.5)
                            .color(Color32::from_rgb(132, 142, 162)),
                    );
                    ui.separator();

                    // Tabs strip
                    for (idx, tab) in self.tabs.iter().enumerate() {
                        let is_active = idx == self.active_tab;
                        let fill = if is_active {
                            Color32::from_rgb(38, 46, 62)
                        } else {
                            Color32::from_rgb(25, 29, 38)
                        };
                        let border = if is_active {
                            Color32::from_rgb(86, 148, 240)
                        } else {
                            Color32::from_rgb(42, 48, 62)
                        };

                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0, border))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let dot_color = if tab.is_alive() {
                                        if tab.is_remote {
                                            Color32::from_rgb(90, 210, 255)
                                        } else {
                                            Color32::from_rgb(76, 214, 128)
                                        }
                                    } else {
                                        Color32::from_rgb(150, 150, 160)
                                    };
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(7.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot_rect.center(), 3.2, dot_color);

                                    let title = if tab.emulator.title.is_empty() {
                                        tab.label.clone()
                                    } else {
                                        tab.emulator.title.chars().take(22).collect()
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(title)
                                                    .size(12.0)
                                                    .color(if is_active {
                                                        Color32::WHITE
                                                    } else {
                                                        Color32::from_rgb(176, 184, 200)
                                                    }),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        tab_to_select = Some(idx);
                                    }

                                    if self.tabs.len() > 1
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("x")
                                                        .size(11.0)
                                                        .color(Color32::from_rgb(148, 156, 172)),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        tab_to_close = Some(idx);
                                    }
                                });
                            });
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("+").strong().size(13.0))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_text("New Shell Tab (Cmd+T)")
                        .clicked()
                    {
                        spawn_local = true;
                    }

                    // Right-side controls
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Mobile / Desktop preview toggle
                        let mode_label = if self.mobile_mode {
                            "Desktop View"
                        } else {
                            "Mobile App View"
                        };
                        let mode_btn = egui::Button::new(
                            RichText::new(mode_label)
                                .size(11.5)
                                .strong()
                                .color(if self.mobile_mode {
                                    Color32::from_rgb(112, 232, 168)
                                } else {
                                    Color32::from_rgb(220, 228, 242)
                                }),
                        )
                        .fill(if self.mobile_mode {
                            Color32::from_rgb(24, 62, 48)
                        } else {
                            Color32::from_rgb(36, 42, 54)
                        })
                        .corner_radius(CornerRadius::same(6));
                        if ui
                            .add(mode_btn)
                            .on_hover_text("Switch between Android/iOS Mobile App layout and macOS Desktop layout")
                            .clicked()
                        {
                            self.mobile_mode = !self.mobile_mode;
                            if self.mobile_mode {
                                self.show_ssh_drawer = false;
                            }
                        }

                        // SSH Drawer toggle
                        let ssh_btn = egui::Button::new(
                            RichText::new("SSH Servers")
                                .size(11.5)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(if self.show_ssh_drawer {
                            Color32::from_rgb(46, 102, 204)
                        } else {
                            Color32::from_rgb(36, 42, 54)
                        })
                        .corner_radius(CornerRadius::same(6));
                        if ui
                            .add(ssh_btn)
                            .on_hover_text("Open Remote Connections & SSH Bookmarks (Cmd+Shift+K)")
                            .clicked()
                        {
                            self.show_ssh_drawer = !self.show_ssh_drawer;
                        }

                        // Get .APK / iOS guide button
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Get .APK / iOS")
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::from_rgb(255, 224, 148)),
                                )
                                .fill(if self.show_install_modal {
                                    Color32::from_rgb(84, 62, 24)
                                } else {
                                    Color32::from_rgb(44, 38, 26)
                                })
                                .stroke(Stroke::new(1.0, Color32::from_rgb(138, 108, 52)))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .on_hover_text("Check .apk status and build for Android or iPhone")
                            .clicked()
                        {
                            self.show_install_modal = !self.show_install_modal;
                            if self.show_install_modal {
                                self.toolchain_status = Some(MobileToolchainStatus::detect());
                            }
                        }

                        // Find toggle
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Find").size(11.5))
                                    .fill(if self.show_find_bar {
                                        Color32::from_rgb(56, 78, 120)
                                    } else {
                                        Color32::from_rgb(32, 36, 46)
                                    })
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.show_find_bar = !self.show_find_bar;
                        }

                        // macOS Terminal Profile picker
                        let cur_name = self.profiles[self.active_profile_idx].name.clone();
                        egui::ComboBox::from_id_salt("profile_picker")
                            .selected_text(RichText::new(format!("Theme: {}", cur_name)).size(11.5))
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for (i, p) in self.profiles.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.active_profile_idx,
                                        i,
                                        &p.name,
                                    );
                                }
                            });
                    });
                });
            });

        if let Some(i) = tab_to_select {
            self.active_tab = i;
        }
        if let Some(i) = tab_to_close {
            self.close_tab(i);
        }
        if spawn_local {
            self.spawn_new_local_tab();
        }
    }

    fn render_find_bar(&mut self, ui: &mut egui::Ui) {
        if !self.show_find_bar {
            return;
        }
        egui::Frame::new()
            .fill(Color32::from_rgb(26, 30, 40))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .stroke(Stroke::new(1.0, Color32::from_rgb(46, 54, 70)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Find in terminal:").size(12.0).color(Color32::from_rgb(180, 190, 210)));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.find_query)
                            .desired_width(240.0)
                            .hint_text("Type to highlight matches..."),
                    );
                    if !self.find_query.is_empty() {
                        if ui.button("Clear").clicked() {
                            self.find_query.clear();
                        }
                    }
                    if ui.button("Close").clicked() {
                        self.show_find_bar = false;
                    }
                });
            });
    }

    fn render_terminal_viewport(&mut self, ui: &mut egui::Ui, desired_height: f32) {
        let profile = self.current_profile().clone();
        let bg_color = rgb_to_c32(profile.background);
        let font_size = if self.mobile_mode {
            (profile.font_size - 1.0).max(11.5)
        } else {
            profile.font_size
        };
        let font_id = FontId::monospace(font_size);

        // Measure exact monospace glyph cell size
        let (char_w, line_h) = ui.fonts_mut(|f| {
            let w = f.glyph_width(&font_id, 'M').max(6.0);
            let h = f.row_height(&font_id).max(12.0);
            (w, h)
        });

        let avail = ui.available_size();
        let rect_size = Vec2::new(avail.x.max(240.0), desired_height.max(160.0));
        let (rect, response) = ui.allocate_exact_size(rect_size, Sense::click_and_drag());

        let pad_x = 12.0;
        let pad_y = 10.0;
        let inner = rect.shrink2(Vec2::new(pad_x, pad_y));
        let new_cols = ((inner.width() / char_w).floor() as usize).clamp(20, 240);
        let new_rows = ((inner.height() / line_h).floor() as usize).clamp(6, 120);

        let find_lower = self.find_query.to_ascii_lowercase();
        let blink_on = !profile.cursor_blink
            || ((self.started_at.elapsed().as_secs_f64() / CURSOR_BLINK_INTERVAL_SECS) as u64 % 2
                == 0);

        // Handle scroll wheel over terminal canvas
        if response.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 1.0 {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    let delta = (scroll_y / line_h).round() as isize;
                    let max_sb = tab.emulator.scrollback.len() as isize;
                    let next = (tab.scroll_offset as isize + delta).clamp(0, max_sb) as usize;
                    tab.scroll_offset = next;
                }
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, bg_color);

        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        tab.resize_if_needed(new_cols, new_rows);

        let total = tab.emulator.total_lines();
        let visible_rows = tab.emulator.rows;
        let bottom_start = total.saturating_sub(visible_rows);
        let start_line = bottom_start.saturating_sub(tab.scroll_offset);
        let at_bottom = tab.scroll_offset == 0;

        for r in 0..visible_rows {
            let abs_idx = start_line + r;
            let Some(cells) = tab.emulator.line_at(abs_idx) else {
                continue;
            };
            let y = inner.top() + (r as f32) * line_h;

            // Optional Find highlight
            let row_text_lower: Option<String> = if !find_lower.is_empty() {
                Some(cells.iter().map(|c| c.ch).collect::<String>().to_ascii_lowercase())
            } else {
                None
            };
            if let Some(ref rt) = row_text_lower {
                let mut search_start = 0;
                while let Some(pos) = rt[search_start..].find(&find_lower) {
                    let abs_pos = search_start + pos;
                    let hl = Rect::from_min_size(
                        Pos2::new(inner.left() + (abs_pos as f32) * char_w, y),
                        Vec2::new((find_lower.chars().count() as f32) * char_w, line_h),
                    );
                    painter.rect_filled(
                        hl,
                        CornerRadius::same(2),
                        Color32::from_rgba_unmultiplied(245, 198, 42, 110),
                    );
                    search_start = abs_pos + find_lower.len().max(1);
                    if search_start >= rt.len() {
                        break;
                    }
                }
            }

            // Batch adjacent cells with identical styling for fast, crisp rendering
            let mut c = 0;
            while c < cells.len() {
                let cell = cells[c];
                let mut fg_rgb = cell.attrs.fg.resolve_fg(&profile, cell.attrs.bold);
                let mut bg_rgb = cell.attrs.bg.resolve_bg(&profile);
                if cell.attrs.inverse {
                    std::mem::swap(&mut fg_rgb, &mut bg_rgb);
                }
                if cell.attrs.dim {
                    fg_rgb = Rgb::new(fg_rgb.r / 2, fg_rgb.g / 2, fg_rgb.b / 2);
                }

                // Collect run of same attrs
                let run_start = c;
                let mut run_str = String::new();
                while c < cells.len() && cells[c].attrs == cell.attrs {
                    run_str.push(cells[c].ch);
                    c += 1;
                }

                let run_x = inner.left() + (run_start as f32) * char_w;
                let run_w = ((c - run_start) as f32) * char_w;

                if bg_rgb != profile.background || cell.attrs.inverse {
                    painter.rect_filled(
                        Rect::from_min_size(Pos2::new(run_x, y), Vec2::new(run_w, line_h)),
                        CornerRadius::ZERO,
                        rgb_to_c32(bg_rgb),
                    );
                }

                if run_str.chars().any(|ch| ch != ' ') {
                    let fg_c32 = rgb_to_c32(fg_rgb);
                    painter.text(
                        Pos2::new(run_x, y),
                        egui::Align2::LEFT_TOP,
                        &run_str,
                        font_id.clone(),
                        fg_c32,
                    );
                    if cell.attrs.underline {
                        let uy = y + line_h - 1.5;
                        painter.line_segment(
                            [Pos2::new(run_x, uy), Pos2::new(run_x + run_w, uy)],
                            Stroke::new(1.0, fg_c32),
                        );
                    }
                }
            }
        }

        // Draw cursor + inline dimmed ghost-text autocomplete right after cursor!
        if at_bottom && tab.emulator.cursor_visible {
            let cx = inner.left() + (tab.emulator.cursor_col as f32) * char_w;
            let cy = inner.top() + (tab.emulator.cursor_row as f32) * line_h;
            let cur_color = rgb_to_c32(profile.cursor);

            // Inline ghost-text preview (shows exact completion before you press Tab)
            let ghost = &tab.autocomplete.state.ghost_suffix;
            if !ghost.is_empty() && !tab.autocomplete.state.current_line.trim().is_empty() {
                let ghost_color = if profile.is_light {
                    Color32::from_rgba_unmultiplied(90, 100, 118, 150)
                } else {
                    Color32::from_rgba_unmultiplied(140, 165, 200, 130)
                };
                painter.text(
                    Pos2::new(cx, cy),
                    egui::Align2::LEFT_TOP,
                    ghost,
                    font_id.clone(),
                    ghost_color,
                );
            }

            if blink_on {
                match profile.cursor_style {
                    CursorStyle::Block => {
                        painter.rect_filled(
                            Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(char_w, line_h)),
                            CornerRadius::same(1),
                            Color32::from_rgba_unmultiplied(
                                cur_color.r(),
                                cur_color.g(),
                                cur_color.b(),
                                185,
                            ),
                        );
                    }
                    CursorStyle::Underline => {
                        painter.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(cx, cy + line_h - 2.5),
                                Vec2::new(char_w, 2.5),
                            ),
                            CornerRadius::ZERO,
                            cur_color,
                        );
                    }
                    CursorStyle::Bar => {
                        painter.rect_filled(
                            Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(2.0, line_h)),
                            CornerRadius::ZERO,
                            cur_color,
                        );
                    }
                }
            }
        }

        // Visual bell flash matching [TTViewVisualBellAnimation initWithView:] (0.3s @ 0x10000f1da)
        if let Some(until) = tab.visual_bell_until {
            let now = Instant::now();
            if now < until {
                let remaining = (until - now).as_secs_f32() / VISUAL_BELL_DURATION_SECS;
                let alpha = (remaining * 52.0).clamp(0.0, 60.0) as u8;
                painter.rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                );
            } else {
                tab.visual_bell_until = None;
            }
        }

        // Subtle terminal size badge in bottom-right corner (like macOS Terminal's dimension indicator)
        let dim_text = if tab.scroll_offset > 0 {
            format!(
                "↑ {} lines  |  {}x{}",
                tab.scroll_offset, tab.emulator.cols, tab.emulator.rows
            )
        } else {
            format!("{}x{}  xterm-256color", tab.emulator.cols, tab.emulator.rows)
        };
        let badge_color = if profile.is_light {
            Color32::from_rgba_unmultiplied(60, 65, 80, 145)
        } else {
            Color32::from_rgba_unmultiplied(150, 165, 190, 135)
        };
        painter.text(
            Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0),
            egui::Align2::RIGHT_BOTTOM,
            dim_text,
            FontId::monospace(10.5),
            badge_color,
        );
    }

    fn render_autocomplete_strip(&mut self, ui: &mut egui::Ui) {
        let saved_servers = self.saved_servers.clone();
        let ssh_hosts = self.ssh_hosts.clone();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let cwd = tab.emulator.current_dir.clone();

        // High-visibility Safety Guard banner when a destructive command is detected
        if let Some(warning) = tab.autocomplete.state.safety_warning.clone() {
            let (bg, border, fg) = match warning.severity {
                SafetySeverity::Danger => (
                    Color32::from_rgb(74, 22, 26),
                    Color32::from_rgb(230, 72, 78),
                    Color32::from_rgb(255, 196, 198),
                ),
                SafetySeverity::Caution => (
                    Color32::from_rgb(68, 52, 18),
                    Color32::from_rgb(235, 178, 52),
                    Color32::from_rgb(255, 232, 172),
                ),
            };
            egui::Frame::new()
                .fill(bg)
                .stroke(Stroke::new(1.0, border))
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("SAFETY GUARD: {}", warning.title))
                                .strong()
                                .size(12.0)
                                .color(fg),
                        );
                        ui.label(RichText::new(warning.detail).size(11.5).color(fg));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if tab.pending_danger_confirm {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Run Anyway")
                                                .size(11.5)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(Color32::from_rgb(198, 46, 54)),
                                    )
                                    .clicked()
                                {
                                    tab.pending_danger_confirm = false;
                                    tab.send_bytes(b"\r");
                                    tab.autocomplete.on_enter(
                                        cwd.as_deref(),
                                        &saved_servers,
                                        &ssh_hosts,
                                    );
                                }
                                if ui.button("Cancel (Ctrl+C)").clicked() {
                                    tab.pending_danger_confirm = false;
                                    tab.send_bytes(&[0x03]);
                                    tab.autocomplete.clear_line(
                                        cwd.as_deref(),
                                        &saved_servers,
                                        &ssh_hosts,
                                    );
                                }
                            }
                        });
                    });
                });
        }

        // Main Zero-Mistake Autocomplete Bar
        let mut accept_idx: Option<usize> = None;
        egui::Frame::new()
            .fill(Color32::from_rgb(22, 26, 34))
            .stroke(Stroke::new(1.0, Color32::from_rgb(40, 48, 62)))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // Status shield pill
                    if let Some((ref wrong, ref right)) = tab.autocomplete.state.typo_detected {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(76, 56, 18))
                            .corner_radius(CornerRadius::same(5))
                            .stroke(Stroke::new(1.0, Color32::from_rgb(235, 178, 56)))
                            .inner_margin(egui::Margin::symmetric(7, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("TYPO: {} -> {}", wrong, right))
                                        .strong()
                                        .size(11.0)
                                        .color(Color32::from_rgb(255, 224, 130)),
                                );
                            });
                    } else {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(20, 52, 38))
                            .corner_radius(CornerRadius::same(5))
                            .stroke(Stroke::new(1.0, Color32::from_rgb(56, 178, 114)))
                            .inner_margin(egui::Margin::symmetric(7, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("NO-MISTAKE")
                                        .strong()
                                        .size(10.5)
                                        .color(Color32::from_rgb(112, 238, 168)),
                                );
                            });
                    }

                    let max_chips = if self.mobile_mode { 3 } else { 5 };
                    let selected = tab.autocomplete.state.selected_index;
                    for (idx, sug) in tab
                        .autocomplete
                        .state
                        .suggestions
                        .iter()
                        .take(max_chips)
                        .enumerate()
                    {
                        let is_sel = idx == selected;
                        let badge_color = match sug.kind {
                            SuggestionKind::TypoFix => Color32::from_rgb(255, 198, 72),
                            SuggestionKind::SshHost => Color32::from_rgb(92, 212, 255),
                            SuggestionKind::History => Color32::from_rgb(196, 146, 255),
                            SuggestionKind::Flag => Color32::from_rgb(122, 224, 152),
                            SuggestionKind::Subcommand => Color32::from_rgb(128, 184, 255),
                            SuggestionKind::Path => Color32::from_rgb(248, 172, 112),
                            SuggestionKind::Command => Color32::from_rgb(170, 196, 232),
                        };

                        let chip_fill = if is_sel {
                            Color32::from_rgb(38, 56, 86)
                        } else {
                            Color32::from_rgb(30, 35, 46)
                        };
                        let chip_stroke = if is_sel {
                            Color32::from_rgb(94, 158, 255)
                        } else {
                            Color32::from_rgb(48, 56, 72)
                        };

                        let btn_text = format!("[{}] {}", sug.kind.badge(), sug.label);
                        let resp = ui.add(
                            egui::Button::new(
                                RichText::new(btn_text)
                                    .size(11.5)
                                    .monospace()
                                    .color(badge_color),
                            )
                            .fill(chip_fill)
                            .stroke(Stroke::new(1.0, chip_stroke))
                            .corner_radius(CornerRadius::same(6)),
                        );
                        if resp
                            .on_hover_text(format!("{} (Tab or tap to apply)", sug.description))
                            .clicked()
                        {
                            accept_idx = Some(idx);
                        }
                    }

                    // Show plain-English explanation for the currently selected suggestion
                    if !self.mobile_mode {
                        if let Some(top) = tab.autocomplete.state.suggestions.get(selected) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("Tab -> {}", top.description))
                                        .size(11.0)
                                        .color(Color32::from_rgb(142, 154, 176)),
                                );
                            });
                        }
                    }
                });
            });

        if let Some(idx) = accept_idx {
            if let Some(bytes) = tab.autocomplete.accept_suggestion(
                idx,
                cwd.as_deref(),
                &saved_servers,
                &ssh_hosts,
            ) {
                tab.send_bytes(&bytes);
            }
        }
    }

    fn render_touch_accessory_bar(&mut self, ui: &mut egui::Ui) {
        let saved_servers = self.saved_servers.clone();
        let ssh_hosts = self.ssh_hosts.clone();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let cwd = tab.emulator.current_dir.clone();

        egui::Frame::new()
            .fill(Color32::from_rgb(16, 18, 24))
            .stroke(Stroke::new(1.0, Color32::from_rgb(34, 40, 52)))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let key_btn = |ui: &mut egui::Ui, label: &str, active: bool| {
                        ui.add(
                            egui::Button::new(
                                RichText::new(label)
                                    .monospace()
                                    .strong()
                                    .size(11.5)
                                    .color(if active {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_rgb(206, 214, 230)
                                    }),
                            )
                            .fill(if active {
                                Color32::from_rgb(56, 114, 214)
                            } else {
                                Color32::from_rgb(30, 35, 46)
                            })
                            .min_size(Vec2::new(34.0, 26.0))
                            .corner_radius(CornerRadius::same(6)),
                        )
                    };

                    if key_btn(ui, "ESC", false).clicked() {
                        tab.send_bytes(&[0x1B]);
                    }
                    if key_btn(ui, "TAB", false).clicked() {
                        if !tab.autocomplete.state.current_line.trim().is_empty()
                            && !tab.autocomplete.state.suggestions.is_empty()
                        {
                            let idx = tab.autocomplete.state.selected_index;
                            if let Some(bytes) = tab.autocomplete.accept_suggestion(
                                idx,
                                cwd.as_deref(),
                                &saved_servers,
                                &ssh_hosts,
                            ) {
                                tab.send_bytes(&bytes);
                            }
                        } else {
                            tab.send_bytes(b"\t");
                        }
                    }
                    if key_btn(ui, "CTRL", self.sticky_ctrl).clicked() {
                        self.sticky_ctrl = !self.sticky_ctrl;
                    }
                    if key_btn(ui, "ALT", self.sticky_alt).clicked() {
                        self.sticky_alt = !self.sticky_alt;
                    }
                    if key_btn(ui, "^C", false).on_hover_text("Interrupt process (Ctrl+C)").clicked() {
                        tab.send_bytes(&[0x03]);
                        tab.autocomplete
                            .clear_line(cwd.as_deref(), &saved_servers, &ssh_hosts);
                    }

                    ui.separator();

                    for sym in ["|", "~", "/", "-", "_"] {
                        if key_btn(ui, sym, false).clicked() {
                            tab.send_bytes(sym.as_bytes());
                            tab.autocomplete.push_str(
                                sym,
                                cwd.as_deref(),
                                &saved_servers,
                                &ssh_hosts,
                            );
                        }
                    }

                    ui.separator();

                    let app_cursor = tab.emulator.app_cursor_keys;
                    if key_btn(ui, "Left", false).clicked() {
                        tab.send_bytes(if app_cursor { b"\x1bOD" } else { b"\x1b[D" });
                    }
                    if key_btn(ui, "Up", false).clicked() {
                        tab.send_bytes(if app_cursor { b"\x1bOA" } else { b"\x1b[A" });
                    }
                    if key_btn(ui, "Down", false).clicked() {
                        tab.send_bytes(if app_cursor { b"\x1bOB" } else { b"\x1b[B" });
                    }
                    if key_btn(ui, "Right", false).clicked() {
                        tab.send_bytes(if app_cursor { b"\x1bOC" } else { b"\x1b[C" });
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if key_btn(ui, "Clear", false).clicked() {
                            tab.emulator.clear_all();
                            tab.send_bytes(b"\x0c");
                        }
                    });
                });
            });
    }

    fn render_ssh_panel_contents(&mut self, ui: &mut egui::Ui) {
        let mut connect_target: Option<SavedServer> = None;
        let mut remove_idx: Option<usize> = None;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Remote Connections (SSH)")
                    .strong()
                    .size(14.0)
                    .color(Color32::WHITE),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Refresh").clicked() {
                    self.ssh_hosts = discover_ssh_hosts();
                }
            });
        });
        ui.label(
            RichText::new("Compatible with macOS Terminal ServiceBrowser & ~/.ssh/config")
                .size(11.0)
                .color(Color32::from_rgb(138, 148, 168)),
        );
        ui.add_space(6.0);

        // Quick ssh:// URL bar
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.ssh_form.quick_url)
                    .desired_width(ui.available_width() - 62.0)
                    .hint_text("ssh://user@server:22"),
            );
            if ui.button("Go").clicked() {
                if let Some(srv) = parse_remote_url(&self.ssh_form.quick_url) {
                    self.ssh_form.error = None;
                    connect_target = Some(srv);
                } else {
                    self.ssh_form.error = Some("Use format ssh://user@host:22".to_string());
                }
            }
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        // New Remote Connection Builder
        ui.label(RichText::new("New Connection").strong().size(12.5).color(Color32::from_rgb(190, 210, 240)));
        ui.add_space(4.0);

        egui::Grid::new("ssh_form_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Service").size(11.5));
                egui::ComboBox::from_id_salt("ssh_proto_combo")
                    .selected_text(self.ssh_form.protocol.short_label())
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for proto in [
                            RemoteProtocol::Ssh,
                            RemoteProtocol::SshV2,
                            RemoteProtocol::Sftp,
                            RemoteProtocol::Ftp,
                            RemoteProtocol::Telnet,
                        ] {
                            if ui
                                .selectable_value(&mut self.ssh_form.protocol, proto, proto.label())
                                .clicked()
                            {
                                self.ssh_form.port_text = proto.default_port().to_string();
                            }
                        }
                    });
                ui.end_row();

                ui.label(RichText::new("Label").size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.ssh_form.name)
                        .desired_width(168.0)
                        .hint_text("Production VPS"),
                );
                ui.end_row();

                ui.label(RichText::new("Host").size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.ssh_form.host)
                        .desired_width(168.0)
                        .hint_text("203.0.113.10 or host.com"),
                );
                ui.end_row();

                ui.label(RichText::new("User").size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.ssh_form.username)
                        .desired_width(168.0)
                        .hint_text("root / ubuntu"),
                );
                ui.end_row();

                ui.label(RichText::new("Port").size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.ssh_form.port_text)
                        .desired_width(72.0)
                        .hint_text("22"),
                );
                ui.end_row();

                ui.label(RichText::new("Key (-i)").size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.ssh_form.identity_file)
                        .desired_width(168.0)
                        .hint_text("~/.ssh/id_ed25519 (optional)"),
                );
                ui.end_row();
            });

        let parsed_port = self
            .ssh_form
            .port_text
            .trim()
            .parse::<u16>()
            .unwrap_or_else(|_| self.ssh_form.protocol.default_port());
        let draft = SavedServer {
            name: if self.ssh_form.name.trim().is_empty() {
                self.ssh_form.host.trim().to_string()
            } else {
                self.ssh_form.name.trim().to_string()
            },
            protocol: self.ssh_form.protocol,
            host: self.ssh_form.host.trim().to_string(),
            port: parsed_port,
            username: self.ssh_form.username.trim().to_string(),
            identity_file: self.ssh_form.identity_file.trim().to_string(),
        };

        if !draft.host.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(draft.preview_command_line())
                    .monospace()
                    .size(10.5)
                    .color(Color32::from_rgb(122, 210, 240)),
            );
        }

        if let Some(ref err) = self.ssh_form.error {
            ui.label(
                RichText::new(err)
                    .size(11.0)
                    .color(Color32::from_rgb(248, 114, 118)),
            );
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let connect_btn = egui::Button::new(
                RichText::new("Connect").strong().size(12.0).color(Color32::WHITE),
            )
            .fill(Color32::from_rgb(46, 116, 224))
            .corner_radius(CornerRadius::same(6));
            if ui.add(connect_btn).clicked() {
                match draft.build_command() {
                    Ok(_) => {
                        self.ssh_form.error = None;
                        connect_target = Some(draft.clone());
                    }
                    Err(e) => self.ssh_form.error = Some(e),
                }
            }

            if ui.button("Save Server").clicked() {
                match draft.build_command() {
                    Ok(_) => {
                        self.ssh_form.error = None;
                        if !self.saved_servers.iter().any(|s| s == &draft) {
                            self.saved_servers.push(draft.clone());
                            if let Err(e) = save_servers(&self.saved_servers) {
                                self.ssh_form.error = Some(format!("Save error: {}", e));
                            }
                        }
                    }
                    Err(e) => self.ssh_form.error = Some(e),
                }
            }
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Saved bookmarks
            ui.label(
                RichText::new(format!("Saved Servers ({})", self.saved_servers.len()))
                    .strong()
                    .size(12.0)
                    .color(Color32::from_rgb(190, 210, 240)),
            );
            if self.saved_servers.is_empty() {
                ui.label(
                    RichText::new("No bookmarked servers yet. Save one above for 1-tap SSH.")
                        .size(11.0)
                        .color(Color32::from_rgb(126, 136, 154)),
                );
            } else {
                for (i, srv) in self.saved_servers.iter().enumerate() {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(28, 33, 44))
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(44, 52, 68)))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&srv.name).strong().size(12.0));
                                    ui.label(
                                        RichText::new(format!(
                                            "{}  {}",
                                            srv.protocol.short_label(),
                                            srv.display_target()
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .color(Color32::from_rgb(144, 160, 186)),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        remove_idx = Some(i);
                                    }
                                    if ui.small_button("Connect").clicked() {
                                        connect_target = Some(srv.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("Discovered SSH Hosts ({})", self.ssh_hosts.len()))
                    .strong()
                    .size(12.0)
                    .color(Color32::from_rgb(190, 210, 240)),
            );
            if self.ssh_hosts.is_empty() {
                ui.label(
                    RichText::new("Hosts from ~/.ssh/config & known_hosts appear here automatically.")
                        .size(11.0)
                        .color(Color32::from_rgb(126, 136, 154)),
                );
            } else {
                for host in self.ssh_hosts.iter().take(20) {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(24, 28, 38))
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(40, 48, 62)))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&host.alias)
                                            .monospace()
                                            .strong()
                                            .size(11.5),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} (port {})",
                                            host.source, host.port
                                        ))
                                        .size(10.0)
                                        .color(Color32::from_rgb(134, 146, 166)),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("SSH").clicked() {
                                        connect_target = Some(host.to_saved_server());
                                    }
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            }
        });

        if let Some(i) = remove_idx {
            self.saved_servers.remove(i);
            let _ = save_servers(&self.saved_servers);
        }
        if let Some(srv) = connect_target {
            self.connect_server(&srv);
        }
    }

    fn render_install_modal(&mut self, ctx: &egui::Context) {
        if !self.show_install_modal {
            return;
        }
        let status = self
            .toolchain_status
            .get_or_insert_with(MobileToolchainStatus::detect)
            .clone();

        let mut open = true;
        let mut recheck = false;
        let mut run_install_tools = false;
        let mut run_build_apk = false;

        egui::Window::new("Get .APK for Android & Install on iPhone")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(580.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.mobile_guide_tab,
                        MobileGuideTab::Android,
                        RichText::new("Android Phone (APK)").strong(),
                    );
                    ui.selectable_value(
                        &mut self.mobile_guide_tab,
                        MobileGuideTab::Ios,
                        RichText::new("iPhone / iPad (iOS)").strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Re-check Mac Tools").clicked() {
                            recheck = true;
                        }
                    });
                });
                ui.separator();
                ui.add_space(4.0);

                let status_row = |ui: &mut egui::Ui, label: &str, ok: bool, hint: &str| {
                    ui.horizontal(|ui| {
                        let (badge, color) = if ok {
                            ("READY", Color32::from_rgb(92, 224, 148))
                        } else {
                            ("NEEDED", Color32::from_rgb(248, 178, 72))
                        };
                        ui.label(RichText::new(format!("[{}]", badge)).strong().monospace().size(11.0).color(color));
                        ui.label(RichText::new(label).strong().size(11.5));
                        if !ok {
                            ui.label(RichText::new(format!("- {}", hint)).size(11.0).color(Color32::from_rgb(164, 174, 194)));
                        }
                    });
                };

                let copy_cmd = |ui: &mut egui::Ui, cmd: &str| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(15, 18, 24))
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(44, 52, 68)))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(cmd).monospace().size(11.0).color(Color32::from_rgb(138, 214, 255)));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Copy").clicked() {
                                        ctx.copy_text(cmd.to_string());
                                    }
                                });
                            });
                        });
                };

                match self.mobile_guide_tab {
                    MobileGuideTab::Android => {
                        if status.apk_exists {
                            ui.label(
                                RichText::new(format!("APK READY: {}", status.apk_path.display()))
                                    .strong()
                                    .size(12.5)
                                    .color(Color32::from_rgb(92, 232, 148)),
                            );
                        } else {
                            ui.label(
                                RichText::new("No .apk file exists yet — this Mac is missing Java 17 + Android SDK/NDK needed to sign and package an Android .apk.")
                                    .strong()
                                    .size(11.5)
                                    .color(Color32::from_rgb(255, 210, 120)),
                            );
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("Your Mac's Android APK Readiness:").strong().size(12.0));
                        status_row(ui, "ADB (USB phone installer)", status.has_adb, "Already installed on this Mac");
                        status_row(ui, "Android phone plugged in via USB", status.usb_android_connected, "Connect USB cable with USB Debugging ON");
                        status_row(ui, "Java JDK 17", status.has_java, "Needed by Android APK packager");
                        status_row(ui, "Android SDK / NDK", status.has_android_sdk, "CLI tools or Android Studio NDK");
                        status_row(ui, "Rust Android target", status.has_android_rust_target, "Auto-added by build script");
                        status_row(ui, "cargo-ndk builder", status.has_cargo_ndk, "Auto-added by build script");

                        ui.add_space(8.0);
                        ui.label(RichText::new("Option A — Build .apk Right Here in 2 Clicks:").strong().size(12.0).color(Color32::from_rgb(122, 198, 255)));
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("1. Install CLI Tools (Homebrew)").strong().size(11.5))
                                        .fill(Color32::from_rgb(44, 72, 118))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                run_install_tools = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("2. Build segoro-terminal.apk Now").strong().size(11.5).color(Color32::WHITE))
                                        .fill(Color32::from_rgb(38, 128, 76))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                run_build_apk = true;
                            }
                        });
                        ui.add_space(4.0);
                        copy_cmd(ui, "brew install openjdk@17 gradle && brew install --cask android-commandlinetools");
                        copy_cmd(ui, "bash mobile/build-android.sh");
                        ui.add_space(6.0);
                        ui.label(RichText::new("Option B — Zero Mac Storage (Free Cloud APK Build):").strong().size(12.0).color(Color32::from_rgb(112, 232, 168)));
                        ui.label(
                            RichText::new("Upload the project to a private GitHub repo using mobile/build-apk-workflow.yml to download segoro-terminal.apk straight to your Android phone with zero tools installed on your Mac.")
                                .size(11.5)
                                .color(Color32::from_rgb(190, 198, 216)),
                        );
                    }
                    MobileGuideTab::Ios => {
                        ui.label(
                            RichText::new("No .apk on iPhone — iOS does not run Android .apk files. Apple requires signing and installing directly with free Xcode on your Mac.")
                                .size(11.5)
                                .color(Color32::from_rgb(206, 224, 248)),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new("Your Mac's iPhone/iPad Readiness:").strong().size(12.0));
                        status_row(ui, "Apple Xcode", status.has_xcode, "Install free from the Mac App Store");
                        status_row(ui, "Rust iOS target", status.has_ios_rust_target, "Add with rustup below");

                        ui.add_space(8.0);
                        ui.label(RichText::new("3 Simple Steps to Install on iPhone / iPad:").strong().size(12.5).color(Color32::from_rgb(122, 198, 255)));
                        ui.label("1. Install free Xcode from the Mac App Store and open it once to finish setup.");
                        ui.label("2. Build the zero-dependency SegoroCore.xcframework (~360 KB):");
                        copy_cmd(ui, "bash mobile/build-ios.sh");
                        ui.add_space(4.0);
                        ui.label("3. Drag SegoroCore.xcframework into a SwiftUI iOS App in Xcode, select your free Apple ID under Signing, plug in your iPhone (Developer Mode On), and click Play.");
                    }
                }
            });

        if run_install_tools {
            self.show_install_modal = false;
            self.spawn_command_tab(
                "APK Tools Setup",
                "/bin/zsh",
                &[
                    "/bin/zsh".to_string(),
                    "-lc".to_string(),
                    "brew install openjdk@17 gradle && brew install --cask android-commandlinetools && sdkmanager --sdk_root=/opt/homebrew/share/android-commandlinetools \"platforms;android-34\" \"build-tools;34.0.0\" \"ndk;26.3.11579264\"".to_string(),
                ],
            );
        }
        if run_build_apk {
            self.show_install_modal = false;
            let script = resolve_mobile_dir().join("build-android.sh");
            self.spawn_command_tab(
                "Build APK",
                "bash",
                &["bash".to_string(), script.to_string_lossy().into_owned()],
            );
        }
        if recheck {
            self.toolchain_status = Some(MobileToolchainStatus::detect());
        }
        if !open {
            self.show_install_modal = false;
        }
    }
}

impl eframe::App for SegoroApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Drain live PTY output across all open tabs
        let mut got_output = false;
        for tab in &mut self.tabs {
            if tab.poll_pty() {
                got_output = true;
            }
        }
        if got_output {
            ctx.request_repaint();
        } else {
            // Keep cursor blink & PTY responsiveness smooth without burning CPU
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        // Handle screenshot lifecycle when launched with --screenshot <file.png>
        self.handle_screenshot_lifecycle(&ctx);

        // Process hardware keyboard input for the active terminal tab
        self.process_terminal_keyboard(&ctx);

        // Top Bar
        egui::Panel::top("top_bar")
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.render_top_bar(ui);
                self.render_find_bar(ui);
            });

        // Right SSH Drawer in Desktop Mode
        if !self.mobile_mode && self.show_ssh_drawer {
            egui::Panel::right("ssh_drawer")
                .resizable(true)
                .default_size(290.0)
                .min_size(250.0)
                .max_size(420.0)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(19, 22, 29))
                        .inner_margin(egui::Margin::same(12))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(38, 44, 58))),
                )
                .show(ui, |ui| {
                    self.render_ssh_panel_contents(ui);
                });
        }

        // Bottom Autocomplete + Touch Accessory Bars in Desktop Mode (dynamic zero-gap fit)
        if !self.mobile_mode {
            egui::Panel::bottom("bottom_bars")
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    self.render_autocomplete_strip(ui);
                    self.render_touch_accessory_bar(ui);
                });
        }

        // Main Area: either full Desktop Terminal or sleek Mobile App Preview Frame
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(12, 14, 19)))
            .show(ui, |ui| {
                if self.mobile_mode {
                    // Centered portrait phone frame (Android / iOS touch layout)
                    let avail = ui.available_size();
                    let phone_w = 420.0_f32.min(avail.x - 24.0).max(340.0);
                    let phone_h = (avail.y - 24.0).clamp(480.0, 760.0);
                    let x_pad = ((avail.x - phone_w) * 0.5).max(0.0);
                    let y_pad = ((avail.y - phone_h) * 0.5).max(4.0);

                    ui.add_space(y_pad);
                    ui.horizontal(|ui| {
                        ui.add_space(x_pad);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(18, 21, 28))
                            .corner_radius(CornerRadius::same(24))
                            .stroke(Stroke::new(2.0, Color32::from_rgb(66, 78, 102)))
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(phone_w, phone_h));
                                ui.set_max_size(Vec2::new(phone_w, phone_h));
                                ui.vertical(|ui| {
                                    ui.set_width(phone_w);

                                    // Mobile status bar
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("9:41")
                                                .strong()
                                                .size(12.0)
                                                .color(Color32::WHITE),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new("5G  SSH-READY  RUST CORE")
                                                    .size(10.5)
                                                    .strong()
                                                    .color(Color32::from_rgb(112, 232, 168)),
                                            );
                                        });
                                    });
                                    ui.add_space(6.0);

                                    // Mobile compact header bar with SSH toggle
                                    ui.horizontal(|ui| {
                                        let active_label = self
                                            .tabs
                                            .get(self.active_tab)
                                            .map(|t| {
                                                if t.emulator.title.is_empty() {
                                                    t.label.clone()
                                                } else {
                                                    t.emulator.title.clone()
                                                }
                                            })
                                            .unwrap_or_else(|| "zsh".to_string());
                                        ui.label(
                                            RichText::new(format!("Session: {}", active_label))
                                                .strong()
                                                .size(12.0)
                                                .color(Color32::from_rgb(196, 212, 238)),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let label = if self.show_ssh_drawer {
                                                "Back to Terminal"
                                            } else {
                                                "Servers (SSH)"
                                            };
                                            if ui.small_button(label).clicked() {
                                                self.show_ssh_drawer = !self.show_ssh_drawer;
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);

                                    if self.show_ssh_drawer {
                                        self.render_ssh_panel_contents(ui);
                                    } else {
                                        let term_h = (phone_h - 196.0).max(240.0);
                                        self.render_terminal_viewport(ui, term_h);
                                        ui.add_space(4.0);
                                        self.render_autocomplete_strip(ui);
                                        ui.add_space(4.0);
                                        self.render_touch_accessory_bar(ui);
                                    }
                                });
                            });
                    });
                } else {
                    let term_h = ui.available_height().max(180.0);
                    self.render_terminal_viewport(ui, term_h);
                }
            });

        self.render_install_modal(&ctx);
    }
}

/// Pure-Rust zero-dependency PNG writer (standard RGBA PNG using stored zlib blocks).
fn save_color_image_png(path: &PathBuf, image: &egui::ColorImage) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let width = image.width() as u32;
    let height = image.height() as u32;
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0u8); // Filter type 0 (None)
        let row_start = y * (width as usize);
        for px in &image.pixels[row_start..row_start + (width as usize)] {
            raw.extend_from_slice(&px.to_array());
        }
    }

    // Wrap raw scanlines in valid zlib stored blocks + Adler-32 checksum.
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid (0x7801 % 31 == 0)
    let mut offset = 0;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65535);
        let is_final = offset + chunk_len == raw.len();
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = chunk_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in &raw {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    let adler = (s2 << 16) | s1;
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png_bytes = Vec::with_capacity(zlib.len() + 64);
    png_bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let write_chunk = |out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in tag.iter().chain(data.iter()) {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_chunk(&mut png_bytes, b"IHDR", &ihdr);
    write_chunk(&mut png_bytes, b"IDAT", &zlib);
    write_chunk(&mut png_bytes, b"IEND", &[]);

    std::fs::write(path, png_bytes).map_err(|e| e.to_string())
}

fn char_to_ctrl_byte(ch: char) -> Option<u8> {
    let lower = ch.to_ascii_lowercase();
    if lower.is_ascii_lowercase() {
        Some((lower as u8) - b'a' + 1)
    } else {
        None
    }
}

fn key_to_ctrl_byte(key: Key) -> Option<u8> {
    match key {
        Key::A => Some(0x01),
        Key::B => Some(0x02),
        Key::C => Some(0x03),
        Key::D => Some(0x04),
        Key::E => Some(0x05),
        Key::F => Some(0x06),
        Key::G => Some(0x07),
        Key::H => Some(0x08),
        Key::I => Some(0x09),
        Key::J => Some(0x0A),
        Key::K => Some(0x0B),
        Key::L => Some(0x0C),
        Key::M => Some(0x0D),
        Key::N => Some(0x0E),
        Key::O => Some(0x0F),
        Key::P => Some(0x10),
        Key::Q => Some(0x11),
        Key::R => Some(0x12),
        Key::S => Some(0x13),
        Key::T => Some(0x14),
        Key::U => Some(0x15),
        Key::V => Some(0x16),
        Key::W => Some(0x17),
        Key::X => Some(0x18),
        Key::Y => Some(0x19),
        Key::Z => Some(0x1A),
        _ => None,
    }
}
