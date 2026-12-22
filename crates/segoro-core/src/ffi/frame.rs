use crate::mobile_bridge::MobileTerminalBridge;
use crate::terminal::TermColor;

fn format_hex_rgb(r: u8, g: u8, b: u8) -> [u8; 6] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    [
        HEX[(r >> 4) as usize],
        HEX[(r & 0x0f) as usize],
        HEX[(g >> 4) as usize],
        HEX[(g & 0x0f) as usize],
        HEX[(b >> 4) as usize],
        HEX[(b & 0x0f) as usize],
    ]
}

/// Encode the visible viewport (with ANSI 16/256/truecolor runs + cursor metadata)
/// into the compact line-oriented wire format consumed by mobile canvas renderers.
pub(crate) fn render_frame_string(bridge: &MobileTerminalBridge, scroll_back: usize) -> String {
    let emu = &bridge.emulator;
    let profile = &bridge.profile;
    let cols = emu.cols;
    let rows = emu.rows;
    let sb_len = if emu.alt_screen_active {
        0
    } else {
        emu.scrollback.len()
    };
    let clamped_scroll = scroll_back.min(sb_len);
    let start_line = sb_len.saturating_sub(clamped_scroll);

    let mut out = String::with_capacity(rows * (cols + 16) + 64);
    out.push_str(&format!(
        "{},{},{},{},{},{},{}\n",
        cols,
        rows,
        emu.cursor_col,
        emu.cursor_row,
        if emu.cursor_visible && clamped_scroll == 0 {
            1
        } else {
            0
        },
        sb_len,
        if emu.alt_screen_active { 1 } else { 0 },
    ));

    for r in 0..rows {
        let mut last_style: Option<(u32, u32, u8)> = None;
        if let Some(line) = emu.line_at(start_line + r) {
            for c in 0..cols {
                let cell = line.get(c).copied().unwrap_or_default();
                let attrs = cell.attrs;

                let (mut fg_r, mut fg_g, mut fg_b) = match attrs.fg {
                    TermColor::DefaultFg => {
                        if attrs.bold {
                            (255u8, 255u8, 255u8)
                        } else {
                            (242u8, 242u8, 242u8)
                        }
                    }
                    other => {
                        let rgb = other.resolve_fg(profile, attrs.bold);
                        (rgb.r, rgb.g, rgb.b)
                    }
                };
                let (mut bg_r, mut bg_g, mut bg_b) = match attrs.bg {
                    TermColor::DefaultBg => (0u8, 0u8, 0u8),
                    other => {
                        let rgb = other.resolve_bg(profile);
                        (rgb.r, rgb.g, rgb.b)
                    }
                };

                if attrs.inverse {
                    std::mem::swap(&mut fg_r, &mut bg_r);
                    std::mem::swap(&mut fg_g, &mut bg_g);
                    std::mem::swap(&mut fg_b, &mut bg_b);
                }

                let mut flags: u8 = 0;
                if attrs.bold {
                    flags |= 1;
                }
                if attrs.dim {
                    flags |= 2;
                }
                if attrs.underline {
                    flags |= 4;
                }

                let fg_key = ((fg_r as u32) << 16) | ((fg_g as u32) << 8) | (fg_b as u32);
                let bg_key = ((bg_r as u32) << 16) | ((bg_g as u32) << 8) | (bg_b as u32);
                let style = (fg_key, bg_key, flags);

                if last_style != Some(style) {
                    out.push('\x01');
                    let fh = format_hex_rgb(fg_r, fg_g, fg_b);
                    let bh = format_hex_rgb(bg_r, bg_g, bg_b);
                    out.push_str(std::str::from_utf8(&fh).unwrap_or("f2f2f2"));
                    out.push(',');
                    out.push_str(std::str::from_utf8(&bh).unwrap_or("000000"));
                    out.push(',');
                    out.push((b'0' + flags) as char);
                    out.push('\x02');
                    last_style = Some(style);
                }

                let ch = if (cell.ch as u32) < 0x20 || cell.ch == '\x7f' {
                    ' '
                } else {
                    cell.ch
                };
                out.push(ch);
            }
        }
        out.push('\n');
    }
    out
}
