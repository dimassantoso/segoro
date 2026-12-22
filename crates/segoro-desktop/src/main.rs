mod app;
mod input;
mod install_modal;
mod ssh_drawer;
mod tab;
mod toolchain;

use std::path::PathBuf;

use eframe::egui;

use app::SegoroApp;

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
        .with_title("Segoro Terminal - Rust Mobile & Desktop SSH Terminal")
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
