mod core;
mod ui;

use std::path::PathBuf;

use eframe::egui;
use ui::app::SegoroApp;

fn parse_cli_args() -> (Option<PathBuf>, bool) {
    let mut args = std::env::args().skip(1);
    let mut screenshot_path: Option<PathBuf> = None;
    let mut start_mobile = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot" => {
                if let Some(p) = args.next() {
                    if !p.is_empty() && !p.contains('\0') {
                        screenshot_path = Some(PathBuf::from(p));
                    }
                }
            }
            "--mobile" => {
                start_mobile = true;
            }
            _ => {}
        }
    }

    (screenshot_path, start_mobile)
}

fn main() -> eframe::Result<()> {
    let (screenshot_path, start_mobile) = parse_cli_args();
    let is_screenshot = screenshot_path.is_some();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Segoro Terminal — Rust Mobile & Desktop SSH Terminal")
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([420.0, 480.0]);

    if is_screenshot {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let mut native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    if is_screenshot {
        #[cfg(target_os = "macos")]
        {
            native_options.event_loop_builder = Some(Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            }));
        }
    }

    eframe::run_native(
        "Segoro Terminal",
        native_options,
        Box::new(move |cc| Ok(Box::new(SegoroApp::new(cc, screenshot_path, start_mobile)))),
    )
}

#[cfg(test)]
mod tests {
    use crate::core::autocomplete::{check_safety_warning, AutocompleteEngine, SafetySeverity, SuggestionKind};
    use crate::core::profiles::{color_from_256, MACOS_ANSI_16, Rgb};
    use crate::core::ssh::{parse_remote_url, validate_hostname, RemoteProtocol, SavedServer};
    use crate::core::terminal::TerminalEmulator;

    #[test]
    fn terminal_vt100_and_bracketed_paste_sanitization() {
        let mut term = TerminalEmulator::default_size();
        assert_eq!(term.cols, 80);
        assert_eq!(term.rows, 24);
        term.feed(b"\x1b]0;prod-box\x07Hello \x1b[32mWorld\x1b[0m\r\nLine2");
        assert_eq!(term.title, "prod-box");
        assert!(term.visible_text().contains("Hello World"));
        assert!(term.visible_text().contains("Line2"));

        // Bracketed paste strips injected end-of-paste escape sequence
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
    fn autocomplete_zero_mistake_typo_and_ssh_hosts() {
        let mut ac = AutocompleteEngine::new();
        let servers = vec![SavedServer {
            name: "Production".to_string(),
            protocol: RemoteProtocol::Ssh,
            host: "prod.example.com".to_string(),
            port: 2222,
            username: "deploy".to_string(),
            identity_file: String::new(),
        }];

        // Typo detection: "shh" -> "ssh"
        ac.push_str("shh", None, &servers, &[]);
        assert_eq!(
            ac.state.typo_detected,
            Some(("shh".to_string(), "ssh".to_string()))
        );
        assert_eq!(ac.state.suggestions[0].kind, SuggestionKind::TypoFix);

        // Accepting typo fix sends 3 backspaces + "ssh "
        let pty = ac.accept_suggestion(0, None, &servers, &[]).unwrap();
        assert_eq!(pty, b"\x7f\x7f\x7fssh ");

        // Now SSH saved server appears automatically!
        assert!(ac
            .state
            .suggestions
            .iter()
            .any(|s| s.kind == SuggestionKind::SshHost && s.replacement.contains("deploy@prod.example.com")));
    }

    #[test]
    fn safety_guard_catches_dangerous_commands() {
        let w = check_safety_warning("rm -rf /tmp/test && rm -rf /").unwrap();
        assert_eq!(w.severity, SafetySeverity::Danger);
        assert!(check_safety_warning("ls -la").is_none());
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
