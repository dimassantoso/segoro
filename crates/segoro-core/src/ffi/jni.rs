//! Zero-dependency Android JNI bindings targeting `com.segoro.terminal.core.NativeBridge`.

use std::ffi::CStr;
use std::os::raw::{c_char, c_int, c_void};

use crate::ffi::c_abi::{
    segoro_autocomplete_json, segoro_clear, segoro_create, segoro_destroy, segoro_feed_bytes,
    segoro_format_paste, segoro_parse_ssh_config_json, segoro_profile_names_json,
    segoro_render_frame, segoro_resize, segoro_search_scrollback_json, segoro_set_profile,
    segoro_string_free, segoro_take_clipboard, segoro_visible_text, SegoroHandle,
};

#[repr(C)]
pub struct JNINativeInterface {
    _reserved: [*const c_void; 167],
    pub new_string_utf:
        unsafe extern "C" fn(*mut *const JNINativeInterface, *const c_char) -> *mut c_void,
    _skip: *const c_void,
    pub get_string_utf_chars:
        unsafe extern "C" fn(*mut *const JNINativeInterface, *mut c_void, *mut u8) -> *const c_char,
    pub release_string_utf_chars:
        unsafe extern "C" fn(*mut *const JNINativeInterface, *mut c_void, *const c_char),
}

#[no_mangle]
pub extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeCreate(
    _env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    cols: c_int,
    rows: c_int,
) -> i64 {
    segoro_create(cols, rows) as usize as i64
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeDestroy(
    _env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
) {
    if handle != 0 {
        segoro_destroy(handle as usize as *mut SegoroHandle);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeResize(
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
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeClear(
    _env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
) {
    if handle != 0 {
        segoro_clear(handle as usize as *mut SegoroHandle);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeFeedText(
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
            segoro_feed_bytes(
                handle as usize as *mut SegoroHandle,
                bytes.as_ptr(),
                bytes.len(),
            );
        }
        (vtable.release_string_utf_chars)(env, jtext, chars);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeRenderFrame(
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
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeVisibleText(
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
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeAutocompleteJson(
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

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeTakeClipboard(
    env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
) -> *mut c_void {
    if env.is_null() || handle == 0 {
        return std::ptr::null_mut();
    }
    let ptr = segoro_take_clipboard(handle as usize as *mut SegoroHandle);
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    let vtable = &**env;
    let jstr = (vtable.new_string_utf)(env, ptr);
    segoro_string_free(ptr);
    jstr
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeSearchScrollbackJson(
    env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
    jquery: *mut c_void,
) -> *mut c_void {
    if env.is_null() || handle == 0 || jquery.is_null() {
        return std::ptr::null_mut();
    }
    let vtable = &**env;
    let chars = (vtable.get_string_utf_chars)(env, jquery, std::ptr::null_mut());
    if chars.is_null() {
        return std::ptr::null_mut();
    }
    let json_ptr = segoro_search_scrollback_json(handle as usize as *mut SegoroHandle, chars);
    (vtable.release_string_utf_chars)(env, jquery, chars);
    if json_ptr.is_null() {
        return std::ptr::null_mut();
    }
    let jstr = (vtable.new_string_utf)(env, json_ptr);
    segoro_string_free(json_ptr);
    jstr
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeSetProfile(
    _env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
    index: c_int,
) -> c_int {
    if handle == 0 {
        return 0;
    }
    segoro_set_profile(handle as usize as *mut SegoroHandle, index)
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeProfileNamesJson(
    env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
) -> *mut c_void {
    if env.is_null() {
        return std::ptr::null_mut();
    }
    let ptr = segoro_profile_names_json();
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    let vtable = &**env;
    let jstr = (vtable.new_string_utf)(env, ptr);
    segoro_string_free(ptr);
    jstr
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeParseSshConfigJson(
    env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    jconfig: *mut c_void,
) -> *mut c_void {
    if env.is_null() || jconfig.is_null() {
        return std::ptr::null_mut();
    }
    let vtable = &**env;
    let chars = (vtable.get_string_utf_chars)(env, jconfig, std::ptr::null_mut());
    if chars.is_null() {
        return std::ptr::null_mut();
    }
    let json_ptr = segoro_parse_ssh_config_json(chars);
    (vtable.release_string_utf_chars)(env, jconfig, chars);
    if json_ptr.is_null() {
        return std::ptr::null_mut();
    }
    let jstr = (vtable.new_string_utf)(env, json_ptr);
    segoro_string_free(json_ptr);
    jstr
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_segoro_terminal_core_NativeBridge_nativeFormatPaste(
    env: *mut *const JNINativeInterface,
    _obj: *mut c_void,
    handle: i64,
    jtext: *mut c_void,
) -> *mut c_void {
    if env.is_null() || handle == 0 || jtext.is_null() {
        return std::ptr::null_mut();
    }
    let vtable = &**env;
    let chars = (vtable.get_string_utf_chars)(env, jtext, std::ptr::null_mut());
    if chars.is_null() {
        return std::ptr::null_mut();
    }
    let ptr = segoro_format_paste(handle as usize as *mut SegoroHandle, chars);
    (vtable.release_string_utf_chars)(env, jtext, chars);
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    let jstr = (vtable.new_string_utf)(env, ptr);
    segoro_string_free(ptr);
    jstr
}
