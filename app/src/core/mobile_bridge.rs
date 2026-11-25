//! Platform-agnostic bridge surface for Android (JNI / UniFFI + Jetpack Compose)
//! and iOS (C-ABI / UniFFI + SwiftUI).
//!
//! Because `core::terminal`, `core::autocomplete`, `core::profiles`, and `core::ssh`
//! have zero UI-toolkit dependencies, this facade compiles identically for:
//! - Desktop (macOS / Linux / Windows via `eframe`/`egui`)
//! - Android (`aarch64-linux-android` via `cargo-ndk` + UniFFI -> Kotlin Compose)
//! - iOS (`aarch64-apple-ios` via `cargo-lipo` / XCFramework + UniFFI -> SwiftUI)

use crate::core::autocomplete::{AutocompleteEngine, Suggestion};
use crate::core::profiles::{builtin_profiles, TerminalProfile};
use crate::core::ssh::{discover_ssh_hosts, load_saved_servers, DiscoveredSshHost, SavedServer};
use crate::core::terminal::TerminalEmulator;

#[allow(dead_code)]
pub struct MobileTerminalBridge {
    pub emulator: TerminalEmulator,
    pub autocomplete: AutocompleteEngine,
    pub profile: TerminalProfile,
    pub saved_servers: Vec<SavedServer>,
    pub ssh_hosts: Vec<DiscoveredSshHost>,
}

#[allow(dead_code)]
impl MobileTerminalBridge {
    pub fn new(cols: usize, rows: usize) -> Self {
        let profile = builtin_profiles().into_iter().next().unwrap();
        #[allow(unused_mut)]
        let mut emulator = TerminalEmulator::new(cols, rows);
        #[cfg(target_os = "android")]
        {
            emulator.max_scrollback = 2_000;
        }
        Self {
            emulator,
            autocomplete: AutocompleteEngine::new(),
            profile,
            saved_servers: load_saved_servers(),
            ssh_hosts: discover_ssh_hosts(),
        }
    }

    pub fn feed_remote_bytes(&mut self, bytes: &[u8]) {
        self.emulator.feed(bytes);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.emulator.resize(cols, rows);
    }

    pub fn on_key_char(&mut self, ch: char) -> Vec<Suggestion> {
        let cwd = self.emulator.current_dir.clone();
        self.autocomplete
            .push_char(ch, cwd.as_deref(), &self.saved_servers, &self.ssh_hosts);
        self.autocomplete.state.suggestions.clone()
    }

    pub fn snapshot_visible_text(&self) -> String {
        self.emulator.visible_text()
    }
}
