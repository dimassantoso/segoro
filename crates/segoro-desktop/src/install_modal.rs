use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke};

use crate::app::SegoroApp;
use crate::toolchain::{resolve_repo_root, MobileGuideTab, MobileToolchainStatus};

impl SegoroApp {
    pub(crate) fn render_install_modal(&mut self, ctx: &egui::Context) {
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
                        ui.label(
                            RichText::new(format!("[{}]", badge))
                                .strong()
                                .monospace()
                                .size(11.0)
                                .color(color),
                        );
                        ui.label(RichText::new(label).strong().size(11.5));
                        if !ok {
                            ui.label(
                                RichText::new(format!("- {}", hint))
                                    .size(11.0)
                                    .color(Color32::from_rgb(164, 174, 194)),
                            );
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
                                ui.label(
                                    RichText::new(cmd)
                                        .monospace()
                                        .size(11.0)
                                        .color(Color32::from_rgb(138, 214, 255)),
                                );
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
                                RichText::new("No local .apk built yet. Build locally with Android SDK/NDK or via Docker.")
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
                        ui.label(RichText::new("Option A: Build .apk Locally:").strong().size(12.0).color(Color32::from_rgb(122, 198, 255)));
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
                        copy_cmd(ui, "bash scripts/build-android-local.sh");
                        ui.add_space(6.0);
                        ui.label(RichText::new("Option B: Self-Hosted Docker / GitHub Release:").strong().size(12.0).color(Color32::from_rgb(112, 232, 168)));
                        copy_cmd(ui, "bash scripts/build-android-docker.sh");
                    }
                    MobileGuideTab::Ios => {
                        ui.label(
                            RichText::new("iOS requires Xcode on macOS or GitHub Actions macos-15 to build SegoroCore.xcframework and the iOS app.")
                                .size(11.5)
                                .color(Color32::from_rgb(206, 224, 248)),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new("Your Mac's iPhone/iPad Readiness:").strong().size(12.0));
                        status_row(ui, "Apple Xcode", status.has_xcode, "Install free from the Mac App Store");
                        status_row(ui, "Rust iOS target", status.has_ios_rust_target, "Add with rustup below");

                        ui.add_space(8.0);
                        ui.label(RichText::new("Steps to Build for iPhone / iPad:").strong().size(12.5).color(Color32::from_rgb(122, 198, 255)));
                        ui.label("1. Install free Xcode from the Mac App Store and open it once to finish setup.");
                        ui.label("2. Build the zero-dependency SegoroCore.xcframework:");
                        copy_cmd(ui, "bash scripts/build-ios.sh");
                        ui.add_space(4.0);
                        ui.label("3. Generate clients/ios/SegoroTerminal.xcodeproj with xcodegen generate, choose your Apple ID under Signing, and press Play.");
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
            let script = resolve_repo_root().join("scripts/build-android-local.sh");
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
