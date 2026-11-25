//! Zero-dependency cross-platform Rust library target (`segoro_core`) for Android (JNI / `.so`)
//! and iOS (Swift / `.xcframework`), plus Desktop (`segoro-terminal`).

pub mod core;

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::panic::catch_unwind;

use crate::core::mobile_bridge::MobileTerminalBridge;
use crate::core::profiles::{MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS};
use crate::core::terminal::TermColor;

const MAX_FFI_INPUT_BYTES: usize = 64 * 1024;

/// Opaque handle passed across C-ABI to Swift (iOS) or Kotlin/JNI (Android).
pub struct SegoroHandle {
    bridge: MobileTerminalBridge,
}

#[no_mangle]
pub extern "C" fn segoro_create(cols: c_int, rows: c_int) -> *mut SegoroHandle {
    let result = catch_unwind(|| {
        let c = (cols.max(0) as usize).clamp(MIN_COLS, MAX_COLS);
        let r = (rows.max(0) as usize).clamp(MIN_ROWS, MAX_ROWS);
        Box::into_raw(Box::new(SegoroHandle {
            bridge: MobileTerminalBridge::new(c, r),
        }))
    });
    result.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `handle` must be null or a pointer returned by `segoro_create` not yet freed.
#[no_mangle]
pub unsafe extern "C" fn segoro_destroy(handle: *mut SegoroHandle) {
    if !handle.is_null() {
        let _ = catch_unwind(|| {
            drop(Box::from_raw(handle));
        });
    }
}

/// # Safety
/// `handle` must be a valid pointer from `segoro_create`; `data` must point to `len` valid bytes.
#[no_mangle]
pub unsafe extern "C" fn segoro_feed_bytes(
    handle: *mut SegoroHandle,
    data: *const u8,
    len: usize,
) {
    if handle.is_null() || data.is_null() || len == 0 {
        return;
    }
    let bounded_len = len.min(MAX_FFI_INPUT_BYTES);
    let _ = catch_unwind(|| {
        let slice = std::slice::from_raw_parts(data, bounded_len);
        (*handle).bridge.feed_remote_bytes(slice);
    });
}

/// # Safety
/// `handle` must be a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_resize(handle: *mut SegoroHandle, cols: c_int, rows: c_int) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(|| {
        let c = (cols.max(0) as usize).clamp(MIN_COLS, MAX_COLS);
        let r = (rows.max(0) as usize).clamp(MIN_ROWS, MAX_ROWS);
        (*handle).bridge.resize(c, r);
    });
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Evaluate Zero-Mistake autocomplete + typo fix + safety guard for a typed command line.
/// Returns a newly allocated JSON C string; free with `segoro_string_free`. Zero external deps.
///
/// # Safety
/// `handle` must be valid and `line_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn segoro_autocomplete_json(
    handle: *mut SegoroHandle,
    line_utf8: *const c_char,
) -> *mut c_char {
    if handle.is_null() || line_utf8.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let Ok(cstr) = CStr::from_ptr(line_utf8).to_str() else {
            return std::ptr::null_mut();
        };
        if cstr.len() > MAX_FFI_INPUT_BYTES {
            return std::ptr::null_mut();
        }
        let bridge = &mut (*handle).bridge;
        bridge.autocomplete.state.current_line = cstr.to_string();
        let cwd = bridge.emulator.current_dir.clone();
        bridge
            .autocomplete
            .recompute(cwd.as_deref(), &bridge.saved_servers, &bridge.ssh_hosts);

        let mut json = String::with_capacity(512);
        json.push('{');
        json.push_str("\"typo_fix\":");
        if let Some((ref wrong, ref right)) = bridge.autocomplete.state.typo_detected {
            json.push('[');
            json.push_str(&json_escape(wrong));
            json.push(',');
            json.push_str(&json_escape(right));
            json.push(']');
        } else {
            json.push_str("null");
        }
        json.push_str(",\"ghost_suffix\":");
        json.push_str(&json_escape(&bridge.autocomplete.state.ghost_suffix));
        json.push_str(",\"safety_warning\":");
        if let Some(ref w) = bridge.autocomplete.state.safety_warning {
            json.push_str("{\"title\":");
            json.push_str(&json_escape(&w.title));
            json.push_str(",\"detail\":");
            json.push_str(&json_escape(&w.detail));
            json.push('}');
        } else {
            json.push_str("null");
        }
        json.push_str(",\"suggestions\":[");
        for (i, s) in bridge.autocomplete.state.suggestions.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str("{\"label\":");
            json.push_str(&json_escape(&s.label));
            json.push_str(",\"replacement\":");
            json.push_str(&json_escape(&s.replacement));
            json.push_str(",\"description\":");
            json.push_str(&json_escape(&s.description));
            json.push_str(",\"badge\":");
            json.push_str(&json_escape(s.kind.badge()));
            json.push_str(&format!(",\"erase_chars\":{}}}", s.erase_chars));
        }
        json.push_str("]}");

        CString::new(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `ptr` must be null or a string returned by `segoro_autocomplete_json`, `segoro_render_frame`, or `segoro_visible_text`.
#[no_mangle]
pub unsafe extern "C" fn segoro_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = catch_unwind(|| {
            drop(CString::from_raw(ptr));
        });
    }
}

/// Clear screen and scrollback buffer.
///
/// # Safety
/// `handle` must be null or a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_clear(handle: *mut SegoroHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(|| {
        (*handle).bridge.emulator.clear_all();
    });
}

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

fn render_frame_string(bridge: &MobileTerminalBridge, scroll_back: usize) -> String {
    let emu = &bridge.emulator;
    let profile = &bridge.profile;
    let cols = emu.cols;
    let rows = emu.rows;
    let sb_len = if emu.alt_screen_active { 0 } else { emu.scrollback.len() };
    let clamped_scroll = scroll_back.min(sb_len);
    let start_line = sb_len.saturating_sub(clamped_scroll);

    let mut out = String::with_capacity(rows * (cols + 16) + 64);
    out.push_str(&format!(
        "{},{},{},{},{},{},{}\n",
        cols,
        rows,
        emu.cursor_col,
        emu.cursor_row,
        if emu.cursor_visible && clamped_scroll == 0 { 1 } else { 0 },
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

/// Render the current terminal viewport (with ANSI colors + cursor metadata) as a compact UTF-8 frame.
/// Free with `segoro_string_free`.
///
/// # Safety
/// `handle` must be a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_render_frame(
    handle: *mut SegoroHandle,
    scroll_back: c_int,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let frame = render_frame_string(&(*handle).bridge, scroll_back.max(0) as usize);
        CString::new(frame)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Return plain visible terminal text for clipboard copy. Free with `segoro_string_free`.
///
/// # Safety
/// `handle` must be a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_visible_text(handle: *mut SegoroHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let text = (*handle).bridge.snapshot_visible_text();
        CString::new(text)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Zero-dependency JNI bindings for the included Android APK wrapper (`MainActivity.kt`).
#[cfg(target_os = "android")]
mod android_jni {
    use super::*;
    use std::os::raw::c_void;

    #[repr(C)]
    pub struct JNINativeInterface {
        _reserved: [*const c_void; 167],
        pub new_string_utf: unsafe extern "C" fn(*mut *const JNINativeInterface, *const c_char) -> *mut c_void,
        _skip: *const c_void,
        pub get_string_utf_chars:
            unsafe extern "C" fn(*mut *const JNINativeInterface, *mut c_void, *mut u8) -> *const c_char,
        pub release_string_utf_chars:
            unsafe extern "C" fn(*mut *const JNINativeInterface, *mut c_void, *const c_char),
    }

    #[no_mangle]
    pub extern "C" fn Java_com_segoro_terminal_MainActivity_nativeCreate(
        _env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        cols: c_int,
        rows: c_int,
    ) -> i64 {
        segoro_create(cols, rows) as usize as i64
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeDestroy(
        _env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
    ) {
        if handle != 0 {
            segoro_destroy(handle as usize as *mut SegoroHandle);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeResize(
        _env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
        cols: c_int,
        rows: c_int,
    ) {
        if handle != 0 {
            segoro_resize(handle as usize as *mut SegoroHandle, cols, rows);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeClear(
        _env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
    ) {
        if handle != 0 {
            segoro_clear(handle as usize as *mut SegoroHandle);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeFeedText(
        env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
        jtext: *mut c_void,
    ) {
        if env.is_null() || handle == 0 || jtext.is_null() {
            return;
        }
        let vtable = &**env;
        let chars = (vtable.get_string_utf_chars)(env, jtext, std::ptr::null_mut());
        if !chars.is_null() {
            if let Ok(cstr) = CStr::from_ptr(chars).to_str() {
                let bytes = cstr.as_bytes();
                segoro_feed_bytes(handle as usize as *mut SegoroHandle, bytes.as_ptr(), bytes.len());
            }
            (vtable.release_string_utf_chars)(env, jtext, chars);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeRenderFrame(
        env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
        scroll_back: c_int,
    ) -> *mut c_void {
        if env.is_null() || handle == 0 {
            return std::ptr::null_mut();
        }
        let frame_ptr = segoro_render_frame(handle as usize as *mut SegoroHandle, scroll_back);
        if frame_ptr.is_null() {
            return std::ptr::null_mut();
        }
        let vtable = &**env;
        let jstr = (vtable.new_string_utf)(env, frame_ptr);
        segoro_string_free(frame_ptr);
        jstr
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeVisibleText(
        env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
    ) -> *mut c_void {
        if env.is_null() || handle == 0 {
            return std::ptr::null_mut();
        }
        let ptr = segoro_visible_text(handle as usize as *mut SegoroHandle);
        if ptr.is_null() {
            return std::ptr::null_mut();
        }
        let vtable = &**env;
        let jstr = (vtable.new_string_utf)(env, ptr);
        segoro_string_free(ptr);
        jstr
    }

    #[no_mangle]
    pub unsafe extern "C" fn Java_com_segoro_terminal_MainActivity_nativeAutocompleteJson(
        env: *mut *const JNINativeInterface,
        _obj: *mut c_void,
        handle: i64,
        jline: *mut c_void,
    ) -> *mut c_void {
        if env.is_null() || handle == 0 || jline.is_null() {
            return std::ptr::null_mut();
        }
        let vtable = &**env;
        let chars = (vtable.get_string_utf_chars)(env, jline, std::ptr::null_mut());
        let json_ptr = segoro_autocomplete_json(handle as usize as *mut SegoroHandle, chars);
        (vtable.release_string_utf_chars)(env, jline, chars);
        if json_ptr.is_null() {
            return std::ptr::null_mut();
        }
        let jstr = (vtable.new_string_utf)(env, json_ptr);
        segoro_string_free(json_ptr);
        jstr
    }
}

#[cfg(test)]
mod ffi_tests {
    use super::*;

    #[test]
    fn c_abi_mobile_bridge_roundtrip() {
        unsafe {
            let h = segoro_create(80, 24);
            assert!(!h.is_null());
            segoro_feed_bytes(h, b"\x1b[32mhello\x1b[0m".as_ptr(), 14);
            segoro_resize(h, 60, 20);
            let frame_ptr = segoro_render_frame(h, 0);
            assert!(!frame_ptr.is_null());
            let frame_str = CStr::from_ptr(frame_ptr).to_str().unwrap();
            assert!(frame_str.starts_with("60,20,5,0,1,0,0\n"));
            assert!(frame_str.contains("hello"));
            segoro_string_free(frame_ptr);

            let input = CString::new("shh").unwrap();
            let json_ptr = segoro_autocomplete_json(h, input.as_ptr());
            assert!(!json_ptr.is_null());
            let json_str = CStr::from_ptr(json_ptr).to_str().unwrap();
            assert!(json_str.contains("\"ssh\""));
            segoro_string_free(json_ptr);
            segoro_clear(h);
            segoro_destroy(h);
        }
    }
}
