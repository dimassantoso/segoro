//! Platform-agnostic bridge surface for Android (JNI / UniFFI + Jetpack Compose)
//! and iOS (C-ABI / UniFFI + SwiftUI).
//!
//! Because `core::terminal`, `core::autocomplete`, `core::profiles`, and `core::ssh`
//! have zero UI-toolkit dependencies, this facade compiles identically for:
//! - Desktop (macOS / Linux / Windows via `eframe`/`egui`)
//! - Android (`aarch64-linux-android` via `cargo-ndk` + UniFFI -> Kotlin Compose)
//! - iOS (`aarch64-apple-ios` via `cargo-lipo` / XCFramework + UniFFI -> SwiftUI)

use crate::autocomplete::{AutocompleteEngine, Suggestion};
use crate::profiles::{builtin_profiles, CursorStyle, Rgb, TerminalProfile, PRO_DARK_ANSI_16};
use crate::ssh::{discover_ssh_hosts, load_saved_servers, DiscoveredSshHost, SavedServer};
use crate::terminal::TerminalEmulator;

/// Ordered profiles available on mobile. Index 0 is Segoro's true-black OLED default.
pub fn mobile_profiles() -> Vec<TerminalProfile> {
    let mut profiles = Vec::with_capacity(9);
    profiles.push(TerminalProfile {
        name: "True Black".to_string(),
        background: Rgb::new(0, 0, 0),
        background_alpha: 1.0,
        foreground: Rgb::new(242, 242, 242),
        bold_foreground: Rgb::new(255, 255, 255),
        cursor: Rgb::new(88, 166, 255),
        selection: Rgb::new(56, 82, 118),
        cursor_style: CursorStyle::Block,
        cursor_blink: true,
        font_size: 13.5,
        is_light: false,
        ansi: PRO_DARK_ANSI_16,
    });
    profiles.extend(builtin_profiles());
    profiles
}

#[allow(dead_code)]
pub struct MobileTerminalBridge {
    pub emulator: TerminalEmulator,
    pub autocomplete: AutocompleteEngine,
    pub profile: TerminalProfile,
    pub profile_index: usize,
    pub saved_servers: Vec<SavedServer>,
    pub ssh_hosts: Vec<DiscoveredSshHost>,
}

#[allow(dead_code)]
impl MobileTerminalBridge {
    pub fn new(cols: usize, rows: usize) -> Self {
        let profile = mobile_profiles().into_iter().next().unwrap();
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
            profile_index: 0,
            saved_servers: load_saved_servers(),
            ssh_hosts: discover_ssh_hosts(),
        }
    }

    pub fn set_profile(&mut self, index: usize) -> bool {
        let profiles = mobile_profiles();
        if let Some(p) = profiles.into_iter().nth(index) {
            self.profile = p;
            self.profile_index = index;
            true
        } else {
            false
        }
    }

    pub fn profile_names() -> Vec<String> {
        mobile_profiles().into_iter().map(|p| p.name).collect()
    }

    pub fn take_clipboard(&mut self) -> Option<String> {
        self.emulator.take_clipboard()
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
