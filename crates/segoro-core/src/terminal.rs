use std::collections::VecDeque;

use crate::profiles::{
    color_from_256, Rgb, TerminalProfile, DEFAULT_COLS, DEFAULT_ROWS, DEFAULT_SCROLLBACK_LINES,
    MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, TAB_STOP_INTERVAL,
};
use crate::unicode_width::char_display_width;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermColor {
    DefaultFg,
    DefaultBg,
    Indexed(u8),
    TrueColor(Rgb),
}

impl TermColor {
    pub fn resolve_fg(self, profile: &TerminalProfile, bold: bool) -> Rgb {
        match self {
            TermColor::DefaultFg => {
                if bold {
                    profile.bold_foreground
                } else {
                    profile.foreground
                }
            }
            TermColor::DefaultBg => profile.background,
            TermColor::Indexed(i) => {
                let idx = if bold && i < 8 { i + 8 } else { i };
                color_from_256(idx, &profile.ansi)
            }
            TermColor::TrueColor(rgb) => rgb,
        }
    }

    pub fn resolve_bg(self, profile: &TerminalProfile) -> Rgb {
        match self {
            TermColor::DefaultBg => profile.background,
            TermColor::DefaultFg => profile.foreground,
            TermColor::Indexed(i) => color_from_256(i, &profile.ansi),
            TermColor::TrueColor(rgb) => rgb,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAttrs {
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl Default for CellAttrs {
    fn default() -> Self {
        Self {
            fg: TermColor::DefaultFg,
            bg: TermColor::DefaultBg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub attrs: CellAttrs,
    /// True for the trailing cell of a 2-column wide character (CJK/Emoji).
    pub wide_continuation: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            attrs: CellAttrs::default(),
            wide_continuation: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Normal,
    Escape,
    Csi,
    Osc,
    OscEsc,
    Charset,
}

/// Maximum decoded OSC 52 clipboard payload (64 KiB) to prevent memory abuse.
const MAX_OSC52_DECODED_BYTES: usize = 64 * 1024;
/// Maximum raw OSC 52 sequence buffer (~64 KiB base64-encoded + header).
const MAX_OSC52_BUF_BYTES: usize = 90 * 1024;
/// Maximum scrollback search results returned per query.
pub const MAX_SEARCH_MATCHES: usize = 200;

/// Single search hit in scrollback + viewport space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    /// Absolute line index (0 = oldest scrollback line, sb_len = top row of live screen).
    pub abs_line: usize,
    /// Suggested `scroll_back` offset that brings this line into view.
    pub scroll_back: usize,
    /// Viewport row index when scrolled to `scroll_back`.
    pub row: usize,
    /// Starting column index in the line.
    pub col: usize,
    /// Match length in cells.
    pub len: usize,
}

/// Platform-independent VT100 / xterm-256color terminal emulator.
pub struct TerminalEmulator {
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<Vec<Cell>>,
    pub scrollback: VecDeque<Vec<Cell>>,
    pub max_scrollback: usize,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    pub attrs: CellAttrs,
    pub title: String,
    pub current_dir: Option<String>,
    pub bracketed_paste: bool,
    pub app_cursor_keys: bool,
    pub mouse_tracking: bool,
    pub mouse_sgr: bool,
    pub pending_clipboard: Option<String>,
    pub bell_count: u64,
    pub alt_screen_active: bool,

    saved_cursor: (usize, usize, CellAttrs),
    alt_grid: Option<Vec<Vec<Cell>>>,
    alt_saved_cursor: (usize, usize),
    scroll_top: usize,
    scroll_bottom: usize,
    wrap_pending: bool,
    state: ParseState,
    csi_buf: String,
    osc_buf: Vec<u8>,
    osc_overflow: bool,
    utf8_buf: Vec<u8>,
}

impl TerminalEmulator {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.clamp(MIN_COLS, MAX_COLS);
        let rows = rows.clamp(MIN_ROWS, MAX_ROWS);
        let grid = vec![vec![Cell::default(); cols]; rows];
        Self {
            cols,
            rows,
            grid,
            scrollback: VecDeque::with_capacity(512),
            max_scrollback: DEFAULT_SCROLLBACK_LINES,
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: true,
            attrs: CellAttrs::default(),
            title: String::from("zsh"),
            current_dir: None,
            bracketed_paste: false,
            app_cursor_keys: false,
            mouse_tracking: false,
            mouse_sgr: false,
            pending_clipboard: None,
            bell_count: 0,
            alt_screen_active: false,
            saved_cursor: (0, 0, CellAttrs::default()),
            alt_grid: None,
            alt_saved_cursor: (0, 0),
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
            wrap_pending: false,
            state: ParseState::Normal,
            csi_buf: String::new(),
            osc_buf: Vec::new(),
            osc_overflow: false,
            utf8_buf: Vec::with_capacity(4),
        }
    }

    #[allow(dead_code)]
    pub fn default_size() -> Self {
        Self::new(DEFAULT_COLS, DEFAULT_ROWS)
    }

    /// Resize grid while preserving content and clamping bounds to macOS Terminal's limits.
    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.clamp(MIN_COLS, MAX_COLS);
        let new_rows = new_rows.clamp(MIN_ROWS, MAX_ROWS);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }

        let mut next = vec![vec![Cell::default(); new_cols]; new_rows];
        let copy_rows = self.rows.min(new_rows);
        for r in 0..copy_rows {
            let copy_cols = self.cols.min(new_cols);
            next[r][..copy_cols].copy_from_slice(&self.grid[r][..copy_cols]);
        }

        self.grid = next;
        self.cols = new_cols;
        self.rows = new_rows;
        self.scroll_top = 0;
        self.scroll_bottom = new_rows.saturating_sub(1);
        self.cursor_row = self.cursor_row.min(self.rows.saturating_sub(1));
        self.cursor_col = self.cursor_col.min(self.cols.saturating_sub(1));
        self.wrap_pending = false;
    }

    pub fn clear_all(&mut self) {
        for row in &mut self.grid {
            row.fill(Cell::default());
        }
        self.scrollback.clear();
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.wrap_pending = false;
    }

    /// Sanitize text for bracketed paste mode, stripping embedded `\x1b[201~` end sequences
    /// (matching macOS Terminal's Bracketed Paste security check in Localizable.loctable).
    pub fn format_paste(&self, raw: &str) -> Vec<u8> {
        let sanitized = raw.replace("\x1b[201~", "");
        if self.bracketed_paste {
            let mut out = Vec::with_capacity(sanitized.len() + 12);
            out.extend_from_slice(b"\x1b[200~");
            out.extend_from_slice(sanitized.as_bytes());
            out.extend_from_slice(b"\x1b[201~");
            out
        } else {
            sanitized.into_bytes()
        }
    }

    /// Total lines (scrollback + active viewport).
    pub fn total_lines(&self) -> usize {
        if self.alt_screen_active {
            self.rows
        } else {
            self.scrollback.len() + self.rows
        }
    }

    /// Get a line by absolute index (`0` = oldest scrollback line).
    pub fn line_at(&self, abs_index: usize) -> Option<&[Cell]> {
        if self.alt_screen_active {
            return self.grid.get(abs_index).map(|v| v.as_slice());
        }
        let sb_len = self.scrollback.len();
        if abs_index < sb_len {
            self.scrollback.get(abs_index).map(|v| v.as_slice())
        } else {
            self.grid.get(abs_index - sb_len).map(|v| v.as_slice())
        }
    }

    /// Consume and return the latest OSC 52 clipboard payload, if any.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.pending_clipboard.take()
    }

    /// Case-insensitive search across scrollback and active screen, newest lines first.
    pub fn search_scrollback(&self, query: &str, max_matches: usize) -> Vec<SearchMatch> {
        let query_chars: Vec<char> = query
            .chars()
            .take(256)
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect();
        if query_chars.is_empty() {
            return Vec::new();
        }
        let limit = max_matches.min(MAX_SEARCH_MATCHES);
        if limit == 0 {
            return Vec::new();
        }

        let sb_len = if self.alt_screen_active {
            0
        } else {
            self.scrollback.len()
        };
        let total = sb_len + self.rows;
        let qlen = query_chars.len();
        let mut results = Vec::new();

        for abs_line in (0..total).rev() {
            let Some(line) = self.line_at(abs_line) else {
                continue;
            };
            if line.len() < qlen {
                continue;
            }
            let mut col = 0;
            while col + qlen <= line.len() {
                let mut matched = true;
                for offset in 0..qlen {
                    let lc = line[col + offset]
                        .ch
                        .to_lowercase()
                        .next()
                        .unwrap_or(line[col + offset].ch);
                    if lc != query_chars[offset] {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    let scroll_back = if abs_line >= sb_len {
                        0
                    } else {
                        let desired_start = abs_line.saturating_sub(self.rows / 3);
                        sb_len.saturating_sub(desired_start).min(sb_len)
                    };
                    let start_line = sb_len.saturating_sub(scroll_back);
                    let row = abs_line.saturating_sub(start_line);
                    results.push(SearchMatch {
                        abs_line,
                        scroll_back,
                        row,
                        col,
                        len: qlen,
                    });
                    if results.len() >= limit {
                        return results;
                    }
                    col += qlen;
                } else {
                    col += 1;
                }
            }
        }
        results
    }

    /// Extract visible screen text (used for copy, search, and diagnostics).
    pub fn visible_text(&self) -> String {
        let mut out = String::new();
        for (i, row) in self.grid.iter().enumerate() {
            let line: String = row
                .iter()
                .filter(|c| !c.wide_continuation)
                .map(|c| c.ch)
                .collect();
            out.push_str(line.trim_end());
            if i + 1 < self.grid.len() {
                out.push('\n');
            }
        }
        out
    }

    /// Extract the current cursor row text up to cursor_col (helpful for prompt sync).
    #[allow(dead_code)]
    pub fn current_line_prefix(&self) -> String {
        if let Some(row) = self.grid.get(self.cursor_row) {
            let end = self.cursor_col.min(row.len());
            row[..end].iter().map(|c| c.ch).collect()
        } else {
            String::new()
        }
    }

    /// Feed raw PTY output bytes into the VT100 state machine.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.process_byte(b);
        }
    }

    fn process_byte(&mut self, b: u8) {
        // CAN / SUB abort any escape sequence or partial UTF-8 character
        if b == 0x18 || b == 0x1A {
            self.state = ParseState::Normal;
            self.osc_overflow = false;
            self.utf8_buf.clear();
            return;
        }
        match self.state {
            ParseState::Normal => {
                if !self.utf8_buf.is_empty() {
                    if (b & 0xC0) == 0x80 {
                        self.utf8_buf.push(b);
                        if let Ok(s) = std::str::from_utf8(&self.utf8_buf) {
                            let chars: Vec<char> = s.chars().collect();
                            self.utf8_buf.clear();
                            for ch in chars {
                                self.put_char(ch);
                            }
                        } else if self.utf8_buf.len() >= 4 {
                            self.utf8_buf.clear();
                        }
                        return;
                    } else {
                        self.utf8_buf.clear();
                    }
                }

                match b {
                    0x1B => {
                        self.state = ParseState::Escape;
                    }
                    0x07 => {
                        self.bell_count = self.bell_count.saturating_add(1);
                    }
                    0x08 => {
                        self.wrap_pending = false;
                        if self.cursor_col > 0 {
                            self.cursor_col -= 1;
                        }
                    }
                    0x09 => {
                        // Tab stops every 8 columns ([TTVT100Emulator resetTabStops] @ 0x10000dfc2)
                        self.wrap_pending = false;
                        let next = ((self.cursor_col / TAB_STOP_INTERVAL) + 1) * TAB_STOP_INTERVAL;
                        self.cursor_col = next.min(self.cols.saturating_sub(1));
                    }
                    0x0A | 0x0B | 0x0C => {
                        self.line_feed();
                    }
                    0x0D => {
                        self.wrap_pending = false;
                        self.cursor_col = 0;
                    }
                    0x00..=0x1F | 0x7F => {}
                    0x20..=0x7E => {
                        self.put_char(b as char);
                    }
                    _ => {
                        self.utf8_buf.clear();
                        self.utf8_buf.push(b);
                    }
                }
            }
            ParseState::Escape => match b {
                b'[' => {
                    self.csi_buf.clear();
                    self.state = ParseState::Csi;
                }
                b']' => {
                    self.osc_buf.clear();
                    self.osc_overflow = false;
                    self.state = ParseState::Osc;
                }
                b'(' | b')' | b'*' | b'+' => {
                    self.state = ParseState::Charset;
                }
                b'7' => {
                    self.saved_cursor = (self.cursor_row, self.cursor_col, self.attrs);
                    self.state = ParseState::Normal;
                }
                b'8' => {
                    let (r, c, a) = self.saved_cursor;
                    self.cursor_row = r.min(self.rows.saturating_sub(1));
                    self.cursor_col = c.min(self.cols.saturating_sub(1));
                    self.attrs = a;
                    self.wrap_pending = false;
                    self.state = ParseState::Normal;
                }
                b'M' => {
                    self.reverse_index();
                    self.state = ParseState::Normal;
                }
                b'D' => {
                    self.line_feed();
                    self.state = ParseState::Normal;
                }
                b'E' => {
                    self.cursor_col = 0;
                    self.line_feed();
                    self.state = ParseState::Normal;
                }
                b'c' => {
                    self.reset_state();
                    self.state = ParseState::Normal;
                }
                _ => {
                    self.state = ParseState::Normal;
                }
            },
            ParseState::Charset => {
                self.state = ParseState::Normal;
            }
            ParseState::Csi => {
                if (0x40..=0x7E).contains(&b) {
                    let seq = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&seq, b as char);
                    self.state = ParseState::Normal;
                } else if self.csi_buf.len() < 128 {
                    self.csi_buf.push(b as char);
                } else {
                    self.csi_buf.clear();
                    self.state = ParseState::Normal;
                }
            }
            ParseState::Osc => {
                if b == 0x07 {
                    let osc = std::mem::take(&mut self.osc_buf);
                    let overflowed = std::mem::replace(&mut self.osc_overflow, false);
                    if !overflowed {
                        let decoded = String::from_utf8_lossy(&osc);
                        self.handle_osc(&decoded);
                    }
                    self.state = ParseState::Normal;
                } else if b == 0x1B {
                    self.state = ParseState::OscEsc;
                } else if !self.osc_overflow {
                    let max_len = if self.osc_buf.starts_with(b"52;") {
                        MAX_OSC52_BUF_BYTES
                    } else {
                        512
                    };
                    if self.osc_buf.len() < max_len {
                        self.osc_buf.push(b);
                    } else {
                        self.osc_overflow = true;
                        self.osc_buf.clear();
                    }
                }
            }
            ParseState::OscEsc => {
                if b == b'\\' {
                    let osc = std::mem::take(&mut self.osc_buf);
                    let overflowed = std::mem::replace(&mut self.osc_overflow, false);
                    if !overflowed {
                        let decoded = String::from_utf8_lossy(&osc);
                        self.handle_osc(&decoded);
                    }
                } else {
                    self.osc_overflow = false;
                    self.osc_buf.clear();
                }
                self.state = ParseState::Normal;
            }
        }
    }

    fn reset_state(&mut self) {
        self.attrs = CellAttrs::default();
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.cursor_visible = true;
        self.bracketed_paste = false;
        self.app_cursor_keys = false;
        self.mouse_tracking = false;
        self.mouse_sgr = false;
        self.pending_clipboard = None;
        self.osc_overflow = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
        self.wrap_pending = false;
        for row in &mut self.grid {
            row.fill(Cell::default());
        }
    }

    fn clear_wide_overlap(&mut self, row: usize, col: usize) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        if self.grid[row][col].wide_continuation && col > 0 {
            self.grid[row][col - 1] = Cell::default();
            self.grid[row][col] = Cell::default();
        } else if col + 1 < self.cols && self.grid[row][col + 1].wide_continuation {
            self.grid[row][col + 1] = Cell::default();
        }
    }

    fn put_char(&mut self, ch: char) {
        let width = char_display_width(ch);
        if width == 0 {
            return;
        }
        if self.wrap_pending {
            self.wrap_pending = false;
            self.cursor_col = 0;
            self.line_feed();
        }
        if width == 2 && self.cursor_col + 1 >= self.cols && self.cols >= 2 {
            if self.cursor_row < self.rows && self.cursor_col < self.cols {
                self.clear_wide_overlap(self.cursor_row, self.cursor_col);
                self.grid[self.cursor_row][self.cursor_col] = Cell::default();
            }
            self.cursor_col = 0;
            self.line_feed();
        }
        if self.cursor_row < self.rows && self.cursor_col < self.cols {
            let r = self.cursor_row;
            let c = self.cursor_col;
            self.clear_wide_overlap(r, c);
            self.grid[r][c] = Cell {
                ch,
                attrs: self.attrs,
                wide_continuation: false,
            };
            if width == 2 && c + 1 < self.cols {
                self.clear_wide_overlap(r, c + 1);
                self.grid[r][c + 1] = Cell {
                    ch: ' ',
                    attrs: self.attrs,
                    wide_continuation: true,
                };
            }
        }
        let advance = if width == 2 && self.cols >= 2 { 2 } else { 1 };
        if self.cursor_col + advance >= self.cols {
            self.cursor_col = self.cols.saturating_sub(1);
            self.wrap_pending = true;
        } else {
            self.cursor_col += advance;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up_region(1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.wrap_pending = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down_region(1);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

    fn scroll_up_region(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows.saturating_sub(1));
        let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let n = count.min(region_len);
        for _ in 0..n {
            let removed = self.grid.remove(top);
            if !self.alt_screen_active && top == 0 && bottom == self.rows.saturating_sub(1) {
                if self.scrollback.len() >= self.max_scrollback {
                    self.scrollback.pop_front();
                }
                self.scrollback.push_back(removed);
            }
            self.grid.insert(bottom, vec![Cell::default(); self.cols]);
        }
    }

    fn scroll_down_region(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows.saturating_sub(1));
        let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let n = count.min(region_len);
        for _ in 0..n {
            self.grid.remove(bottom);
            self.grid.insert(top, vec![Cell::default(); self.cols]);
        }
    }

    fn enter_alt_screen(&mut self) {
        if self.alt_screen_active {
            return;
        }
        self.alt_saved_cursor = (self.cursor_row, self.cursor_col);
        let old = std::mem::replace(&mut self.grid, vec![vec![Cell::default(); self.cols]; self.rows]);
        self.alt_grid = Some(old);
        self.alt_screen_active = true;
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
        self.wrap_pending = false;
    }

    fn leave_alt_screen(&mut self) {
        if !self.alt_screen_active {
            return;
        }
        if let Some(saved) = self.alt_grid.take() {
            self.grid = saved;
            if self.grid.len() != self.rows || self.grid.first().map(|r| r.len()).unwrap_or(0) != self.cols {
                let mut resized = vec![vec![Cell::default(); self.cols]; self.rows];
                for r in 0..self.rows.min(self.grid.len()) {
                    let c_max = self.cols.min(self.grid[r].len());
                    resized[r][..c_max].copy_from_slice(&self.grid[r][..c_max]);
                }
                self.grid = resized;
            }
        }
        self.alt_screen_active = false;
        self.cursor_row = self.alt_saved_cursor.0.min(self.rows.saturating_sub(1));
        self.cursor_col = self.alt_saved_cursor.1.min(self.cols.saturating_sub(1));
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
        self.wrap_pending = false;
    }

    fn handle_osc(&mut self, osc: &str) {
        if let Some((code, rest)) = osc.split_once(';') {
            match code {
                "0" | "1" | "2" => {
                    let trimmed = rest.trim();
                    if !trimmed.is_empty() {
                        self.title = trimmed.chars().take(80).collect();
                    }
                }
                "7" => {
                    // OSC 7 working directory (file://host/path)
                    if let Some(idx) = rest.find("://") {
                        let after = &rest[idx + 3..];
                        if let Some(slash) = after.find('/') {
                            let path = &after[slash..];
                            let decoded = percent_decode(path);
                            if !decoded.is_empty() {
                                self.current_dir = Some(decoded);
                            }
                        }
                    }
                }
                "52" => {
                    // OSC 52 clipboard write: 52;<selection>;<base64>
                    // Clipboard read queries (`?`) are intentionally ignored for security.
                    if let Some((_selection, b64_raw)) = rest.split_once(';') {
                        let b64 = b64_raw.trim();
                        if !b64.is_empty() && b64 != "?" {
                            if let Some(decoded) =
                                decode_base64_capped(b64, MAX_OSC52_DECODED_BYTES)
                            {
                                if let Ok(text) = String::from_utf8(decoded) {
                                    if !text.is_empty() {
                                        self.pending_clipboard = Some(text);
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn handle_csi(&mut self, params_raw: &str, final_ch: char) {
        // `>`, `<` and `=` (and `?` outside modes/erase) mark different commands that share a final
        // byte, e.g. kitty keyboard `CSI > 1 u` is not "restore cursor" and `CSI > 4 ; 2 m` is not SGR.
        let is_private = params_raw.starts_with('?');
        if params_raw.starts_with(['>', '<', '='])
            || (is_private && !matches!(final_ch, 'h' | 'l' | 'J' | 'K'))
        {
            return;
        }
        let cleaned = params_raw.trim_start_matches(['?', '>', '!', '=']);
        let params: Vec<u16> = if cleaned.is_empty() {
            Vec::new()
        } else {
            cleaned
                .split(';')
                .map(|p| p.parse::<u16>().unwrap_or(0))
                .collect()
        };
        let p = |idx: usize, default: usize| -> usize {
            params
                .get(idx)
                .copied()
                .map(|v| if v == 0 { default } else { v as usize })
                .unwrap_or(default)
        };

        match final_ch {
            'A' => {
                self.wrap_pending = false;
                self.cursor_row = self.cursor_row.saturating_sub(p(0, 1));
            }
            'B' | 'e' => {
                self.wrap_pending = false;
                self.cursor_row = (self.cursor_row + p(0, 1)).min(self.rows.saturating_sub(1));
            }
            'C' | 'a' => {
                self.wrap_pending = false;
                self.cursor_col = (self.cursor_col + p(0, 1)).min(self.cols.saturating_sub(1));
            }
            'D' => {
                self.wrap_pending = false;
                self.cursor_col = self.cursor_col.saturating_sub(p(0, 1));
            }
            'E' => {
                self.wrap_pending = false;
                self.cursor_col = 0;
                self.cursor_row = (self.cursor_row + p(0, 1)).min(self.rows.saturating_sub(1));
            }
            'F' => {
                self.wrap_pending = false;
                self.cursor_col = 0;
                self.cursor_row = self.cursor_row.saturating_sub(p(0, 1));
            }
            'G' | '`' => {
                self.wrap_pending = false;
                self.cursor_col = p(0, 1).saturating_sub(1).min(self.cols.saturating_sub(1));
            }
            'd' => {
                self.wrap_pending = false;
                self.cursor_row = p(0, 1).saturating_sub(1).min(self.rows.saturating_sub(1));
            }
            'H' | 'f' => {
                self.wrap_pending = false;
                let row = p(0, 1).saturating_sub(1);
                let col = p(1, 1).saturating_sub(1);
                self.cursor_row = row.min(self.rows.saturating_sub(1));
                self.cursor_col = col.min(self.cols.saturating_sub(1));
            }
            'J' => {
                let mode = params.first().copied().unwrap_or(0);
                let blank = Cell {
                    ch: ' ',
                    attrs: CellAttrs {
                        bg: self.attrs.bg,
                        ..CellAttrs::default()
                    },
                    wide_continuation: false,
                };
                match mode {
                    0 => {
                        for c in self.cursor_col..self.cols {
                            self.grid[self.cursor_row][c] = blank;
                        }
                        for r in (self.cursor_row + 1)..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    1 => {
                        for r in 0..self.cursor_row {
                            self.grid[r].fill(blank);
                        }
                        for c in 0..=self.cursor_col.min(self.cols.saturating_sub(1)) {
                            self.grid[self.cursor_row][c] = blank;
                        }
                    }
                    2 => {
                        for r in 0..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    3 => {
                        self.scrollback.clear();
                        for r in 0..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    _ => {}
                }
            }
            'K' => {
                let mode = params.first().copied().unwrap_or(0);
                let blank = Cell {
                    ch: ' ',
                    attrs: CellAttrs {
                        bg: self.attrs.bg,
                        ..CellAttrs::default()
                    },
                    wide_continuation: false,
                };
                let r = self.cursor_row;
                match mode {
                    0 => {
                        for c in self.cursor_col..self.cols {
                            self.grid[r][c] = blank;
                        }
                    }
                    1 => {
                        for c in 0..=self.cursor_col.min(self.cols.saturating_sub(1)) {
                            self.grid[r][c] = blank;
                        }
                    }
                    2 => {
                        self.grid[r].fill(blank);
                    }
                    _ => {}
                }
            }
            'L' => {
                let n = p(0, 1);
                let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
                if self.cursor_row <= bottom {
                    for _ in 0..n.min(bottom - self.cursor_row + 1) {
                        self.grid.remove(bottom);
                        self.grid
                            .insert(self.cursor_row, vec![Cell::default(); self.cols]);
                    }
                }
            }
            'M' => {
                let n = p(0, 1);
                let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
                if self.cursor_row <= bottom {
                    for _ in 0..n.min(bottom - self.cursor_row + 1) {
                        self.grid.remove(self.cursor_row);
                        self.grid.insert(bottom, vec![Cell::default(); self.cols]);
                    }
                }
            }
            'P' => {
                let n = p(0, 1);
                let row = &mut self.grid[self.cursor_row];
                let start = self.cursor_col.min(self.cols);
                let end = (start + n).min(self.cols);
                row.drain(start..end);
                row.resize(self.cols, Cell::default());
            }
            '@' => {
                let n = p(0, 1);
                let row = &mut self.grid[self.cursor_row];
                let start = self.cursor_col.min(self.cols);
                for _ in 0..n.min(self.cols - start) {
                    row.pop();
                    row.insert(start, Cell::default());
                }
            }
            'X' => {
                let n = p(0, 1);
                let row = &mut self.grid[self.cursor_row];
                for c in self.cursor_col..(self.cursor_col + n).min(self.cols) {
                    row[c] = Cell::default();
                }
            }
            'S' => {
                self.scroll_up_region(p(0, 1));
            }
            'T' => {
                self.scroll_down_region(p(0, 1));
            }
            'r' => {
                let top = p(0, 1).saturating_sub(1);
                let bottom = p(1, self.rows).saturating_sub(1).min(self.rows.saturating_sub(1));
                if top < bottom {
                    self.scroll_top = top;
                    self.scroll_bottom = bottom;
                } else {
                    self.scroll_top = 0;
                    self.scroll_bottom = self.rows.saturating_sub(1);
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.wrap_pending = false;
            }
            's' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col, self.attrs);
            }
            'u' => {
                let (r, c, a) = self.saved_cursor;
                self.cursor_row = r.min(self.rows.saturating_sub(1));
                self.cursor_col = c.min(self.cols.saturating_sub(1));
                self.attrs = a;
            }
            'm' => {
                self.handle_sgr(&params);
            }
            'h' if is_private => {
                for &code in &params {
                    match code {
                        1 => self.app_cursor_keys = true,
                        25 => self.cursor_visible = true,
                        1000 | 1002 | 1003 => self.mouse_tracking = true,
                        1006 => self.mouse_sgr = true,
                        1049 | 1047 | 47 => self.enter_alt_screen(),
                        2004 => self.bracketed_paste = true,
                        _ => {}
                    }
                }
            }
            'l' if is_private => {
                for &code in &params {
                    match code {
                        1 => self.app_cursor_keys = false,
                        25 => self.cursor_visible = false,
                        1000 | 1002 | 1003 => self.mouse_tracking = false,
                        1006 => self.mouse_sgr = false,
                        1049 | 1047 | 47 => self.leave_alt_screen(),
                        2004 => self.bracketed_paste = false,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_sgr(&mut self, params: &[u16]) {
        if params.is_empty() {
            self.attrs = CellAttrs::default();
            return;
        }
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => self.attrs = CellAttrs::default(),
                1 => self.attrs.bold = true,
                2 => self.attrs.dim = true,
                3 => self.attrs.italic = true,
                4 => self.attrs.underline = true,
                7 => self.attrs.inverse = true,
                22 => {
                    self.attrs.bold = false;
                    self.attrs.dim = false;
                }
                23 => self.attrs.italic = false,
                24 => self.attrs.underline = false,
                27 => self.attrs.inverse = false,
                30..=37 => self.attrs.fg = TermColor::Indexed((params[i] - 30) as u8),
                39 => self.attrs.fg = TermColor::DefaultFg,
                40..=47 => self.attrs.bg = TermColor::Indexed((params[i] - 40) as u8),
                49 => self.attrs.bg = TermColor::DefaultBg,
                90..=97 => self.attrs.fg = TermColor::Indexed((params[i] - 90 + 8) as u8),
                100..=107 => self.attrs.bg = TermColor::Indexed((params[i] - 100 + 8) as u8),
                38 | 48 => {
                    let is_fg = params[i] == 38;
                    if i + 2 < params.len() && params[i + 1] == 5 {
                        let color = TermColor::Indexed(params[i + 2].min(255) as u8);
                        if is_fg {
                            self.attrs.fg = color;
                        } else {
                            self.attrs.bg = color;
                        }
                        i += 2;
                    } else if i + 4 < params.len() && params[i + 1] == 2 {
                        let rgb = Rgb::new(
                            params[i + 2].min(255) as u8,
                            params[i + 3].min(255) as u8,
                            params[i + 4].min(255) as u8,
                        );
                        let color = TermColor::TrueColor(rgb);
                        if is_fg {
                            self.attrs.fg = color;
                        } else {
                            self.attrs.bg = color;
                        }
                        i += 4;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_csi_does_not_move_cursor_or_change_style() {
        let mut emu = TerminalEmulator::new(40, 10);
        emu.feed(b"one\r\ntwo\x1b[>1u\x1b[<u\x1b[?u\x1b[=1;1u\x1b[>4;2m\x1b[?1;2r");
        assert_eq!((emu.cursor_row, emu.cursor_col), (1, 3));
        assert!(!emu.attrs.underline && !emu.attrs.dim);
        // Plain save / restore cursor still works
        emu.feed(b"\x1b[s\x1b[H\x1b[u!");
        assert_eq!(emu.visible_text().lines().nth(1), Some("two!"));
    }

    #[test]
    fn can_aborts_partial_sequence() {
        let mut emu = TerminalEmulator::new(40, 10);
        emu.feed(b"a\x1b[38;5\x18b\xe2\x95\x18c\x1b]0;ti\x18d");
        assert_eq!(emu.visible_text().lines().next(), Some("abcd"));
    }

    #[test]
    fn osc52_clipboard_sets_and_ignores_queries() {
        let mut emu = TerminalEmulator::new(40, 10);
        // "hello segoro" in base64 = aGVsbG8gc2Vnb3Jv
        emu.feed(b"\x1b]52;c;aGVsbG8gc2Vnb3Jv\x07");
        assert_eq!(emu.take_clipboard().as_deref(), Some("hello segoro"));
        assert_eq!(emu.take_clipboard(), None);

        // ST terminator also works
        emu.feed(b"\x1b]52;c;b2s=\x1b\\");
        assert_eq!(emu.take_clipboard().as_deref(), Some("ok"));

        // Read query `?` must be ignored
        emu.feed(b"\x1b]52;c;?\x07");
        assert_eq!(emu.take_clipboard(), None);
    }

    #[test]
    fn sgr_mouse_modes_toggle_cleanly() {
        let mut emu = TerminalEmulator::new(40, 10);
        assert!(!emu.mouse_tracking && !emu.mouse_sgr);
        emu.feed(b"\x1b[?1000;1006h");
        assert!(emu.mouse_tracking && emu.mouse_sgr);
        emu.feed(b"\x1b[?1000l");
        assert!(!emu.mouse_tracking && emu.mouse_sgr);
        emu.feed(b"\x1b[?1006l");
        assert!(!emu.mouse_tracking && !emu.mouse_sgr);
    }

    #[test]
    fn scrollback_search_finds_newest_first() {
        let mut emu = TerminalEmulator::new(40, 4);
        emu.feed(b"first error line\r\n");
        emu.feed(b"ok line\r\n");
        emu.feed(b"line 3\r\n");
        emu.feed(b"line 4\r\n");
        emu.feed(b"line 5\r\n");
        emu.feed(b"second ERROR here");
        let hits = emu.search_scrollback("error", 20);
        assert_eq!(hits.len(), 2);
        // Newest match first (in live screen, scroll_back == 0)
        assert_eq!(hits[0].scroll_back, 0);
        assert_eq!(hits[0].col, 7);
        assert_eq!(hits[0].len, 5);
        // Older match in scrollback
        assert!(hits[1].scroll_back > 0);
        assert_eq!(hits[1].col, 6);
    }

    #[test]
    fn wide_chars_advance_two_cols_and_wrap_cleanly() {
        let mut emu = TerminalEmulator::new(20, 4);
        emu.feed("日本語🚀ok".as_bytes());
        assert_eq!(emu.cursor_col, 10);
        assert!(emu.grid[0][1].wide_continuation);
        assert!(!emu.grid[0][2].wide_continuation);
        assert_eq!(emu.visible_text().lines().next(), Some("日本語🚀ok"));
    }

    #[test]
    fn bell_and_decckm_and_osc_title_tracked() {
        let mut emu = TerminalEmulator::new(40, 10);
        emu.feed(b"\x1b[?1h\x1b]2;tmux:prod\x07\x07");
        assert!(emu.app_cursor_keys);
        assert_eq!(emu.title, "tmux:prod");
        assert_eq!(emu.bell_count, 1);
    }

    #[test]
    fn utf8_osc_window_titles_decode_without_mojibake() {
        let mut emu = TerminalEmulator::new(40, 10);
        // UTF-8 Braille spinner (U+2833 = E2 A0 B3) + ASCII title via BEL and ST terminators
        emu.feed(b"\x1b]0;\xe2\xa0\xb3 core-platform\x07");
        assert_eq!(emu.title, "\u{2833} core-platform");
        emu.feed(b"\x1b]2;\xe2\x9c\xb3 Delegating work\x1b\\");
        assert_eq!(emu.title, "\u{2733} Delegating work");
    }

    #[test]
    fn record_bullet_occupies_one_column() {
        let mut emu = TerminalEmulator::new(40, 4);
        emu.feed("\u{23FA} Running".as_bytes());
        assert_eq!(emu.grid[0][0].ch, '\u{23FA}');
        assert_eq!(emu.grid[0][1].ch, ' ');
        assert!(!emu.grid[0][1].wide_continuation);
        assert_eq!(emu.grid[0][2].ch, 'R');
        assert_eq!(emu.cursor_col, 9);
    }
}

fn decode_base64_capped(input: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3 / 4).min(max_bytes));
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if out.len() >= max_bytes {
                return None;
            }
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
