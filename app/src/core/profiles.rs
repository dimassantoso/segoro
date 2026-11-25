/// Exact constants recovered from macOS Terminal.app ([TTBuiltinProfile init],
/// [TTProfile validateRowCount:error:], [TTProfile validateColumnCount:error:],
/// [TTVT100Emulator resetTabStops], [TTLogicalScreen colorAtIndex:],
/// [TTBlinker updateTimer], [TTViewVisualBellAnimation initWithView:]).
pub const DEFAULT_ROWS: usize = 24;
pub const DEFAULT_COLS: usize = 80;
pub const MIN_ROWS: usize = 1;
pub const MAX_ROWS: usize = 2048;
pub const MIN_COLS: usize = 20;
pub const MAX_COLS: usize = 2048;
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
pub const TAB_STOP_INTERVAL: usize = 8;
/// Verified from [TTBlinker updateTimer] @ 0x10003e88b (`double = 0.5`).
pub const CURSOR_BLINK_INTERVAL_SECS: f64 = 0.5;
/// Verified from [TTViewVisualBellAnimation initWithView:] @ 0x10000f1da (`double = 0.3`).
pub const VISUAL_BELL_DURATION_SECS: f32 = 0.3;
pub const DEFAULT_TERMINAL_TYPE: &str = "xterm-256color";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_norm(r: f32, g: f32, b: f32) -> Self {
        Self {
            r: (r * 255.0 + 0.5) as u8,
            g: (g * 255.0 + 0.5) as u8,
            b: (b * 255.0 + 0.5) as u8,
        }
    }
}

/// Cursor shapes matching macOS Terminal's CursorType enum (0=Block, 1=Underline, 2=Bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum CursorStyle {
    Block = 0,
    Underline = 1,
    Bar = 2,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct TerminalProfile {
    pub name: String,
    pub background: Rgb,
    pub background_alpha: f32,
    pub foreground: Rgb,
    pub bold_foreground: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    pub font_size: f32,
    pub is_light: bool,
    pub ansi: [Rgb; 16],
}

/// Exact 16-color ANSI palette from [TTBuiltinProfile init] @ 0x10000319a..0x100003501.
pub const MACOS_ANSI_16: [Rgb; 16] = [
    Rgb::from_norm(0.00, 0.00, 0.00), // 0 Black
    Rgb::from_norm(0.60, 0.00, 0.00), // 1 Red
    Rgb::from_norm(0.00, 0.65, 0.00), // 2 Green
    Rgb::from_norm(0.60, 0.60, 0.00), // 3 Yellow
    Rgb::from_norm(0.00, 0.00, 0.70), // 4 Blue
    Rgb::from_norm(0.70, 0.00, 0.70), // 5 Magenta
    Rgb::from_norm(0.00, 0.65, 0.70), // 6 Cyan
    Rgb::from_norm(0.75, 0.75, 0.75), // 7 White
    Rgb::from_norm(0.40, 0.40, 0.40), // 8 Bright Black
    Rgb::from_norm(0.90, 0.00, 0.00), // 9 Bright Red
    Rgb::from_norm(0.00, 0.85, 0.00), // 10 Bright Green
    Rgb::from_norm(0.90, 0.90, 0.00), // 11 Bright Yellow
    Rgb::from_norm(0.00, 0.00, 1.00), // 12 Bright Blue
    Rgb::from_norm(0.90, 0.00, 0.90), // 13 Bright Magenta
    Rgb::from_norm(0.00, 0.90, 0.90), // 14 Bright Cyan
    Rgb::from_norm(0.90, 0.90, 0.90), // 15 Bright White
];

/// High-legibility ANSI 16 palette tuned for dark backgrounds (Pro / OLED mobile).
pub const PRO_DARK_ANSI_16: [Rgb; 16] = [
    Rgb::new(36, 39, 46),    // 0 Black
    Rgb::new(230, 82, 82),   // 1 Red
    Rgb::new(66, 204, 114),  // 2 Green
    Rgb::new(235, 198, 72),  // 3 Yellow
    Rgb::new(92, 158, 255),  // 4 Blue
    Rgb::new(212, 122, 245), // 5 Magenta
    Rgb::new(72, 208, 224),  // 6 Cyan
    Rgb::new(212, 216, 224), // 7 White
    Rgb::new(112, 120, 134), // 8 Bright Black
    Rgb::new(255, 112, 112), // 9 Bright Red
    Rgb::new(102, 232, 148), // 10 Bright Green
    Rgb::new(252, 224, 118), // 11 Bright Yellow
    Rgb::new(130, 184, 255), // 12 Bright Blue
    Rgb::new(232, 156, 255), // 13 Bright Magenta
    Rgb::new(118, 232, 244), // 14 Bright Cyan
    Rgb::new(248, 250, 252), // 15 Bright White
];

/// Resolve an xterm 256-color index using [TTLogicalScreen colorAtIndex:] (0x10005e2bd):
/// - 0..=15: profile ANSI palette
/// - 16..=231: 6x6x6 RGB color cube (216 colors)
/// - 232..=255: 24-step grayscale ramp starting at 8, step 10
pub fn color_from_256(idx: u8, ansi16: &[Rgb; 16]) -> Rgb {
    if idx < 16 {
        return ansi16[idx as usize];
    }
    if idx < 232 {
        let cube = idx - 16;
        let r_i = cube / 36;
        let g_i = (cube % 36) / 6;
        let b_i = cube % 6;
        let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return Rgb::new(level(r_i), level(g_i), level(b_i));
    }
    let gray = 8u8.saturating_add((idx - 232).saturating_mul(10));
    Rgb::new(gray, gray, gray)
}

/// Built-in profiles derived from macOS Terminal's Initial Settings/*.terminal archives.
pub fn builtin_profiles() -> Vec<TerminalProfile> {
    vec![
        TerminalProfile {
            name: "Pro".to_string(),
            background: Rgb::new(14, 16, 20),
            background_alpha: 0.96,
            foreground: Rgb::from_norm(0.948, 0.948, 0.948),
            bold_foreground: Rgb::new(255, 255, 255),
            cursor: Rgb::new(102, 178, 255),
            selection: Rgb::new(56, 82, 118),
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            font_size: 13.5,
            is_light: false,
            ansi: PRO_DARK_ANSI_16,
        },
        TerminalProfile {
            name: "Basic".to_string(),
            background: Rgb::new(255, 255, 255),
            background_alpha: 1.0,
            foreground: Rgb::new(18, 18, 20),
            bold_foreground: Rgb::new(0, 0, 0),
            cursor: Rgb::new(127, 127, 127),
            selection: Rgb::new(178, 215, 255),
            cursor_style: CursorStyle::Block,
            cursor_blink: false,
            font_size: 13.0,
            is_light: true,
            ansi: MACOS_ANSI_16,
        },
        TerminalProfile {
            name: "Homebrew".to_string(),
            background: Rgb::new(6, 10, 8),
            background_alpha: 0.95,
            foreground: Rgb::from_norm(0.157, 0.996, 0.078),
            bold_foreground: Rgb::new(0, 255, 0),
            cursor: Rgb::from_norm(0.220, 0.996, 0.153),
            selection: Rgb::new(24, 52, 138),
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            font_size: 13.5,
            is_light: false,
            ansi: PRO_DARK_ANSI_16,
        },
        TerminalProfile {
            name: "Ocean".to_string(),
            background: Rgb::from_norm(0.132, 0.308, 0.739),
            background_alpha: 1.0,
            foreground: Rgb::new(255, 255, 255),
            bold_foreground: Rgb::new(255, 255, 255),
            cursor: Rgb::new(190, 220, 255),
            selection: Rgb::from_norm(0.131, 0.428, 1.0),
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            font_size: 13.5,
            is_light: false,
            ansi: PRO_DARK_ANSI_16,
        },
        TerminalProfile {
            name: "Grass".to_string(),
            background: Rgb::from_norm(0.075, 0.467, 0.239),
            background_alpha: 1.0,
            foreground: Rgb::from_norm(1.0, 0.941, 0.647),
            bold_foreground: Rgb::from_norm(1.0, 0.690, 0.231),
            cursor: Rgb::from_norm(0.557, 0.157, 0.0),
            selection: Rgb::from_norm(0.714, 0.286, 0.149),
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            font_size: 13.5,
            is_light: false,
            ansi: PRO_DARK_ANSI_16,
        },
        TerminalProfile {
            name: "Red Sands".to_string(),
            background: Rgb::from_norm(0.478, 0.145, 0.117),
            background_alpha: 0.95,
            foreground: Rgb::from_norm(0.843, 0.788, 0.655),
            bold_foreground: Rgb::from_norm(0.875, 0.740, 0.132),
            cursor: Rgb::new(255, 255, 255),
            selection: Rgb::from_norm(0.238, 0.098, 0.087),
            cursor_style: CursorStyle::Underline,
            cursor_blink: true,
            font_size: 13.5,
            is_light: false,
            ansi: PRO_DARK_ANSI_16,
        },
        TerminalProfile {
            name: "Novel".to_string(),
            background: Rgb::from_norm(0.875, 0.858, 0.766),
            background_alpha: 1.0,
            foreground: Rgb::from_norm(0.233, 0.135, 0.133),
            bold_foreground: Rgb::from_norm(0.500, 0.164, 0.099),
            cursor: Rgb::from_norm(0.227, 0.137, 0.133),
            selection: Rgb::from_norm(0.454, 0.451, 0.315),
            cursor_style: CursorStyle::Block,
            cursor_blink: false,
            font_size: 13.5,
            is_light: true,
            ansi: MACOS_ANSI_16,
        },
        TerminalProfile {
            name: "Man Page".to_string(),
            background: Rgb::from_norm(0.996, 0.957, 0.612),
            background_alpha: 1.0,
            foreground: Rgb::new(0, 0, 0),
            bold_foreground: Rgb::new(0, 0, 0),
            cursor: Rgb::new(110, 104, 64),
            selection: Rgb::from_norm(0.750, 0.720, 0.461),
            cursor_style: CursorStyle::Block,
            cursor_blink: false,
            font_size: 13.0,
            is_light: true,
            ansi: MACOS_ANSI_16,
        },
    ]
}
