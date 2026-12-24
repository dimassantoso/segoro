use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use segoro_core::autocomplete::{AutocompleteEngine, SafetySeverity, SuggestionKind};
use segoro_core::profiles::{
    builtin_profiles, CursorStyle, Rgb, TerminalProfile, CURSOR_BLINK_INTERVAL_SECS, DEFAULT_COLS,
    DEFAULT_ROWS, VISUAL_BELL_DURATION_SECS,
};
use segoro_core::pty::PtySession;
use segoro_core::ssh::{
    discover_ssh_hosts, load_saved_servers, DiscoveredSshHost, SavedServer,
};
use segoro_core::terminal::TerminalEmulator;

use crate::input::save_color_image_png;
use crate::ssh_drawer::SshFormState;
use crate::tab::TabSession;
use crate::toolchain::{MobileGuideTab, MobileToolchainStatus};

fn rgb_to_c32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

pub(crate) fn snippets_tsv_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config").join("segoro").join("snippets.tsv"))
}

pub(crate) fn load_desktop_snippets() -> Vec<(String, String)> {
    let Some(path) = snippets_tsv_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return vec![
            ("tmux attach".to_string(), "tmux attach || tmux".to_string()),
            ("docker ps".to_string(), "docker ps".to_string()),
        ];
    };
    let mut out = Vec::new();
    for line in content.lines().take(100) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((label, cmd)) = line.split_once('\t') {
            if !cmd.trim().is_empty() {
                out.push((label.trim().to_string(), cmd.to_string()));
            }
        }
    }
    out
}

pub(crate) fn save_desktop_snippets(items: &[(String, String)]) {
    let Some(path) = snippets_tsv_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::from("# label\tcommand\n");
    for (label, cmd) in items.iter().take(100) {
        let l = label.replace(['\t', '\n', '\r'], " ");
        let c = cmd.replace(['\t', '\n', '\r'], " ");
        out.push_str(&format!("{}\t{}\n", l, c));
    }
    let _ = std::fs::write(path, out);
}

pub struct SegoroApp {
    pub(crate) tabs: Vec<TabSession>,
    pub(crate) active_tab: usize,
    pub(crate) next_tab_id: usize,
    pub(crate) profiles: Vec<TerminalProfile>,
    pub(crate) active_profile_idx: usize,
    pub(crate) saved_servers: Vec<SavedServer>,
    pub(crate) ssh_hosts: Vec<DiscoveredSshHost>,
    pub(crate) ssh_form: SshFormState,

    // UI Panels & Modes
    pub(crate) show_ssh_drawer: bool,
    pub(crate) show_find_bar: bool,
    pub(crate) show_install_modal: bool,
    pub(crate) mobile_guide_tab: MobileGuideTab,
    pub(crate) toolchain_status: Option<MobileToolchainStatus>,
    pub(crate) mobile_mode: bool,
    pub(crate) find_query: String,
    pub(crate) find_index: usize,
    pub(crate) snippets: Vec<(String, String)>,
    pub(crate) new_snippet_label: String,
    pub(crate) new_snippet_cmd: String,
    pub(crate) sticky_ctrl: bool,
    pub(crate) sticky_alt: bool,
    pub(crate) started_at: Instant,

    // Screenshot automation mode (--screenshot <file.png>)
    pub(crate) screenshot_path: Option<PathBuf>,
    pub(crate) frame_count: u64,
    pub(crate) screenshot_requested: bool,
    pub(crate) screenshot_done: Arc<AtomicBool>,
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
            find_index: 0,
            snippets: load_desktop_snippets(),
            new_snippet_label: String::new(),
            new_snippet_cmd: String::new(),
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

    pub(crate) fn spawn_new_local_tab(&mut self) {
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

    pub(crate) fn connect_server(&mut self, server: &SavedServer) {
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

    pub(crate) fn spawn_command_tab(&mut self, label: &str, program: &str, argv: &[String]) {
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

    pub(crate) fn close_tab(&mut self, idx: usize) {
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
        let hits = self
            .tabs
            .get(self.active_tab)
            .map(|t| t.emulator.search_scrollback(&self.find_query, 200))
            .unwrap_or_default();
        if hits.is_empty() {
            self.find_index = 0;
        } else if self.find_index >= hits.len() {
            self.find_index = hits.len() - 1;
        }

        egui::Frame::new()
            .fill(Color32::from_rgb(26, 30, 40))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .stroke(Stroke::new(1.0, Color32::from_rgb(46, 54, 70)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Find in terminal:").size(12.0).color(Color32::from_rgb(180, 190, 210)));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.find_query)
                            .desired_width(220.0)
                            .hint_text("Type to search scrollback..."),
                    );
                    if resp.changed() {
                        self.find_index = 0;
                        if let (Some(hit), Some(tab)) = (hits.first(), self.tabs.get_mut(self.active_tab)) {
                            tab.scroll_offset = hit.scroll_back;
                        }
                    }
                    let counter = if hits.is_empty() {
                        "0/0".to_string()
                    } else {
                        format!("{}/{}", self.find_index + 1, hits.len())
                    };
                    ui.label(RichText::new(counter).monospace().size(11.0).color(Color32::from_rgb(150, 160, 180)));
                    if ui.button("Prev").clicked() && !hits.is_empty() {
                        self.find_index = (self.find_index + 1) % hits.len();
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            tab.scroll_offset = hits[self.find_index].scroll_back;
                        }
                    }
                    if ui.button("Next").clicked() && !hits.is_empty() {
                        self.find_index = (self.find_index + hits.len() - 1) % hits.len();
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            tab.scroll_offset = hits[self.find_index].scroll_back;
                        }
                    }
                    if !self.find_query.is_empty() && ui.button("Clear").clicked() {
                        self.find_query.clear();
                        self.find_index = 0;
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

                // Collect run of same attrs, skipping wide continuation placeholders
                let run_start = c;
                let mut run_str = String::new();
                while c < cells.len() && cells[c].attrs == cell.attrs {
                    if !cells[c].wide_continuation {
                        run_str.push(cells[c].ch);
                    }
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

}

impl eframe::App for SegoroApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Drain live PTY output across all open tabs (+ OSC 52 clipboard sync)
        let mut got_output = false;
        let mut osc_clipboard: Option<String> = None;
        for tab in &mut self.tabs {
            if tab.poll_pty() {
                got_output = true;
            }
            if let Some(clip) = tab.emulator.take_clipboard() {
                osc_clipboard = Some(clip);
            }
        }
        if let Some(clip) = osc_clipboard {
            ctx.copy_text(clip);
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

