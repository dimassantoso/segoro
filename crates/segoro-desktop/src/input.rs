use std::path::PathBuf;

use eframe::egui::{self, Key};

use segoro_core::autocomplete::SafetySeverity;

use crate::app::SegoroApp;

impl SegoroApp {
    pub(crate) fn process_terminal_keyboard(&mut self, ctx: &egui::Context) {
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
                                b"\x1bf"
                            } else if modifiers.ctrl {
                                b"\x1b[1;5C"
                            } else if modifiers.shift {
                                b"\x1b[1;2C"
                            } else if app_cursor {
                                b"\x1bOC"
                            } else {
                                b"\x1b[C"
                            };
                            tab.send_bytes(seq);
                        }
                        Key::ArrowLeft => {
                            let seq: &[u8] = if modifiers.alt {
                                b"\x1bb"
                            } else if modifiers.ctrl {
                                b"\x1b[1;5D"
                            } else if modifiers.shift {
                                b"\x1b[1;2D"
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
}

/// Pure-Rust zero-dependency PNG writer (standard RGBA PNG using stored zlib blocks).
pub(crate) fn save_color_image_png(path: &PathBuf, image: &egui::ColorImage) -> Result<(), String> {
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
        raw.push(0u8);
        let row_start = y * (width as usize);
        for px in &image.pixels[row_start..row_start + (width as usize)] {
            raw.extend_from_slice(&px.to_array());
        }
    }

    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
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
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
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
