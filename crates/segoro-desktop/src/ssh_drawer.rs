use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Stroke};

use segoro_core::ssh::{discover_ssh_hosts, parse_remote_url, save_servers, RemoteProtocol, SavedServer};

use crate::app::SegoroApp;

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

impl SegoroApp {
    pub(crate) fn render_ssh_panel_contents(&mut self, ui: &mut egui::Ui) {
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

        ui.label(
            RichText::new("New Connection")
                .strong()
                .size(12.5)
                .color(Color32::from_rgb(190, 210, 240)),
        );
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
                RichText::new("Connect")
                    .strong()
                    .size(12.0)
                    .color(Color32::WHITE),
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
                    RichText::new(
                        "Hosts from ~/.ssh/config & known_hosts appear here automatically.",
                    )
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

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Quick Snippets ({})", self.snippets.len()))
                    .strong()
                    .size(12.0)
                    .color(Color32::from_rgb(190, 210, 240)),
            );
            let mut run_snippet: Option<String> = None;
            let mut del_snippet: Option<usize> = None;
            for (idx, (label, cmd)) in self.snippets.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(label).monospace().size(11.0)).clicked() {
                        run_snippet = Some(format!("{}\r", cmd));
                    }
                    if ui.small_button("x").clicked() {
                        del_snippet = Some(idx);
                    }
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_snippet_label).desired_width(80.0).hint_text("Label"));
                ui.add(egui::TextEdit::singleline(&mut self.new_snippet_cmd).desired_width(120.0).hint_text("Command"));
                if ui.small_button("+").clicked() && !self.new_snippet_cmd.trim().is_empty() {
                    let lbl = if self.new_snippet_label.trim().is_empty() {
                        self.new_snippet_cmd.trim().chars().take(18).collect()
                    } else {
                        self.new_snippet_label.trim().to_string()
                    };
                    self.snippets.push((lbl, self.new_snippet_cmd.trim().to_string()));
                    self.new_snippet_label.clear();
                    self.new_snippet_cmd.clear();
                    crate::app::save_desktop_snippets(&self.snippets);
                }
            });
            if let Some(i) = del_snippet {
                self.snippets.remove(i);
                crate::app::save_desktop_snippets(&self.snippets);
            }
            if let Some(payload) = run_snippet {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.send_bytes(payload.as_bytes());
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
}
