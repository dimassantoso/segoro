use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::panic::catch_unwind;

use crate::ffi::frame::render_frame_string;
use crate::mobile_bridge::MobileTerminalBridge;
use crate::profiles::{MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS};
use crate::ssh::parse_ssh_config_text;
use crate::terminal::MAX_SEARCH_MATCHES;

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

/// Consume pending OSC 52 clipboard text if present, or return NULL. Free with `segoro_string_free`.
///
/// # Safety
/// `handle` must be a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_take_clipboard(handle: *mut SegoroHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let Some(text) = (*handle).bridge.take_clipboard() else {
            return std::ptr::null_mut();
        };
        CString::new(text)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Search scrollback + live screen case-insensitively and return a JSON array of matches.
/// Free with `segoro_string_free`.
///
/// # Safety
/// `handle` must be valid and `query_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn segoro_search_scrollback_json(
    handle: *mut SegoroHandle,
    query_utf8: *const c_char,
) -> *mut c_char {
    if handle.is_null() || query_utf8.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let Ok(query) = CStr::from_ptr(query_utf8).to_str() else {
            return std::ptr::null_mut();
        };
        let matches = (*handle)
            .bridge
            .emulator
            .search_scrollback(query, MAX_SEARCH_MATCHES);
        let mut json = String::with_capacity(matches.len() * 64 + 4);
        json.push('[');
        for (i, m) in matches.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"abs_line\":{},\"scroll_back\":{},\"row\":{},\"col\":{},\"len\":{}}}",
                m.abs_line, m.scroll_back, m.row, m.col, m.len
            ));
        }
        json.push(']');
        CString::new(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Switch the active color profile by index (0 = True Black, 1.. = built-in profiles).
/// Returns 1 on success, 0 if index is out of range.
///
/// # Safety
/// `handle` must be a valid pointer from `segoro_create`.
#[no_mangle]
pub unsafe extern "C" fn segoro_set_profile(handle: *mut SegoroHandle, index: c_int) -> c_int {
    if handle.is_null() || index < 0 {
        return 0;
    }
    let res = catch_unwind(|| {
        if (*handle).bridge.set_profile(index as usize) {
            1
        } else {
            0
        }
    });
    res.unwrap_or(0)
}

/// Return a JSON array of available mobile color profile names. Free with `segoro_string_free`.
#[no_mangle]
pub extern "C" fn segoro_profile_names_json() -> *mut c_char {
    let res = catch_unwind(|| {
        let names = MobileTerminalBridge::profile_names();
        let mut json = String::with_capacity(128);
        json.push('[');
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&json_escape(name));
        }
        json.push(']');
        CString::new(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Parse OpenSSH `~/.ssh/config` text into a JSON array of validated host records.
/// Free with `segoro_string_free`.
///
/// # Safety
/// `config_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn segoro_parse_ssh_config_json(
    config_utf8: *const c_char,
) -> *mut c_char {
    if config_utf8.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let Ok(text) = CStr::from_ptr(config_utf8).to_str() else {
            return std::ptr::null_mut();
        };
        let hosts = parse_ssh_config_text(text);
        let mut json = String::with_capacity(hosts.len() * 128 + 4);
        json.push('[');
        for (i, h) in hosts.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str("{\"alias\":");
            json.push_str(&json_escape(&h.alias));
            json.push_str(",\"hostname\":");
            if let Some(ref hn) = h.hostname {
                json.push_str(&json_escape(hn));
            } else {
                json.push_str("null");
            }
            json.push_str(",\"user\":");
            if let Some(ref u) = h.user {
                json.push_str(&json_escape(u));
            } else {
                json.push_str("null");
            }
            json.push_str(&format!(",\"port\":{},\"proxy_jump\":", h.port));
            if let Some(ref pj) = h.proxy_jump {
                json.push_str(&json_escape(pj));
            } else {
                json.push_str("null");
            }
            json.push_str(",\"local_forwards\":[");
            for (fi, f) in h.local_forwards.iter().enumerate() {
                if fi > 0 {
                    json.push(',');
                }
                json.push_str(&format!(
                    "{{\"local_port\":{},\"remote_host\":{},\"remote_port\":{}}}",
                    f.local_port,
                    json_escape(&f.remote_host),
                    f.remote_port
                ));
            }
            json.push_str("]}");
        }
        json.push(']');
        CString::new(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// Format clipboard text with bracketed paste protection (`\x1b[200~...\x1b[201~` when `?2004h` is active,
/// stripping embedded `\x1b[201~` escapes). Free with `segoro_string_free`.
///
/// # Safety
/// `handle` must be valid and `text_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn segoro_format_paste(
    handle: *mut SegoroHandle,
    text_utf8: *const c_char,
) -> *mut c_char {
    if handle.is_null() || text_utf8.is_null() {
        return std::ptr::null_mut();
    }
    let res = catch_unwind(|| {
        let Ok(raw) = CStr::from_ptr(text_utf8).to_str() else {
            return std::ptr::null_mut();
        };
        if raw.len() > MAX_FFI_INPUT_BYTES {
            return std::ptr::null_mut();
        }
        let bytes = (*handle).bridge.emulator.format_paste(raw);
        let formatted = String::from_utf8_lossy(&bytes).into_owned();
        CString::new(formatted)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `ptr` must be null or a string returned by `segoro_*` C-ABI functions.
#[no_mangle]
pub unsafe extern "C" fn segoro_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = catch_unwind(|| {
            drop(CString::from_raw(ptr));
        });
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
            assert!(frame_str.starts_with("60,20,5,0,1,0,0,0,000000,0,0,"));
            assert!(frame_str.contains("hello"));
            segoro_string_free(frame_ptr);

            // Bracketed paste formatting
            let bp_on = b"\x1b[?2004h";
            segoro_feed_bytes(h, bp_on.as_ptr(), bp_on.len());
            let raw_paste = CString::new("a\x1b[201~b").unwrap();
            let pasted_ptr = segoro_format_paste(h, raw_paste.as_ptr());
            assert!(!pasted_ptr.is_null());
            assert_eq!(
                CStr::from_ptr(pasted_ptr).to_str().unwrap(),
                "\x1b[200~ab\x1b[201~"
            );
            segoro_string_free(pasted_ptr);

            // SSH config JSON parser
            let ssh_cfg = CString::new("Host prod\n  HostName 10.0.0.8\n  User ops\n  Port 2222\n").unwrap();
            let cfg_ptr = segoro_parse_ssh_config_json(ssh_cfg.as_ptr());
            assert!(!cfg_ptr.is_null());
            let cfg_str = CStr::from_ptr(cfg_ptr).to_str().unwrap();
            assert!(cfg_str.contains("\"alias\":\"prod\""));
            assert!(cfg_str.contains("\"port\":2222"));
            segoro_string_free(cfg_ptr);

            // Profile switching + names
            let names_ptr = segoro_profile_names_json();
            assert!(!names_ptr.is_null());
            let names_str = CStr::from_ptr(names_ptr).to_str().unwrap();
            assert!(names_str.contains("True Black"));
            assert!(names_str.contains("Homebrew"));
            segoro_string_free(names_ptr);
            assert_eq!(segoro_set_profile(h, 2), 1);

            // OSC 52 clipboard
            let osc = b"\x1b]52;c;c2Vnb3Jv\x07";
            segoro_feed_bytes(h, osc.as_ptr(), osc.len());
            let clip_ptr = segoro_take_clipboard(h);
            assert!(!clip_ptr.is_null());
            assert_eq!(CStr::from_ptr(clip_ptr).to_str().unwrap(), "segoro");
            segoro_string_free(clip_ptr);
            assert!(segoro_take_clipboard(h).is_null());

            // Scrollback search
            let q = CString::new("HEL").unwrap();
            let search_ptr = segoro_search_scrollback_json(h, q.as_ptr());
            assert!(!search_ptr.is_null());
            let search_str = CStr::from_ptr(search_ptr).to_str().unwrap();
            assert!(search_str.contains("\"col\":0"));
            assert!(search_str.contains("\"len\":3"));
            segoro_string_free(search_ptr);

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
