//! Zero-dependency cross-platform Rust terminal core (`segoro_core`) for Android (JNI / `.so`),
//! iOS (C-ABI / `SegoroCore.xcframework`), and Desktop (`segoro-desktop`).

pub mod autocomplete;
pub mod ffi;
pub mod mobile_bridge;
pub mod profiles;
#[cfg(not(target_os = "android"))]
pub mod pty;
pub mod ssh;
pub mod terminal;
pub mod unicode_width;

pub use ffi::c_abi::*;

#[cfg(test)]
mod tests {
    use crate::profiles::{color_from_256, Rgb, MACOS_ANSI_16};
    use crate::ssh::{parse_remote_url, validate_hostname};
    use crate::terminal::TerminalEmulator;

    #[test]
    fn terminal_vt100_and_bracketed_paste_sanitization() {
        let mut term = TerminalEmulator::default_size();
        assert_eq!(term.cols, 80);
        assert_eq!(term.rows, 24);
        term.feed(b"\x1b]0;prod-box\x07Hello \x1b[32mWorld\x1b[0m\r\nLine2");
        assert_eq!(term.title, "prod-box");
        assert!(term.visible_text().contains("Hello World"));
        assert!(term.visible_text().contains("Line2"));

        term.feed(b"\x1b[?2004h");
        assert!(term.bracketed_paste);
        let pasted = term.format_paste("safe\x1b[201~evil");
        assert_eq!(pasted, b"\x1b[200~safeevil\x1b[201~");
    }

    #[test]
    fn xterm_256_grayscale_ramp_matches_macos_terminal() {
        assert_eq!(color_from_256(232, &MACOS_ANSI_16), Rgb::new(8, 8, 8));
        assert_eq!(color_from_256(255, &MACOS_ANSI_16), Rgb::new(238, 238, 238));
    }

    #[test]
    fn ssh_blocks_option_injection_and_parses_urls() {
        assert!(validate_hostname("-oProxyCommand=id").is_err());
        assert!(validate_hostname("server.example.com").is_ok());

        let srv = parse_remote_url("ssh://admin@10.0.0.5:2222").unwrap();
        let (prog, argv) = srv.build_command().unwrap();
        assert_eq!(prog, "ssh");
        assert_eq!(argv, vec!["ssh", "-p", "2222", "--", "admin@10.0.0.5"]);
    }
}
