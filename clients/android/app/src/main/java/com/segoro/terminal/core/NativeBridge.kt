package com.segoro.terminal.core

/**
 * Thread-safe JNI bridge to the zero-dependency Rust `segoro_core` library.
 * Symbol names MUST stay in lockstep with `crates/segoro-core/src/ffi/jni.rs`.
 */
object NativeBridge {
    init {
        System.loadLibrary("segoro_core")
    }

    private val lock = Any()

    private external fun nativeCreate(cols: Int, rows: Int): Long
    private external fun nativeDestroy(handle: Long)
    private external fun nativeResize(handle: Long, cols: Int, rows: Int)
    private external fun nativeClear(handle: Long)
    private external fun nativeFeedText(handle: Long, text: String)
    private external fun nativeRenderFrame(handle: Long, scrollBack: Int): String
    private external fun nativeVisibleText(handle: Long): String
    private external fun nativeAutocompleteJson(handle: Long, line: String): String
    private external fun nativeTakeClipboard(handle: Long): String?
    private external fun nativeSearchScrollbackJson(handle: Long, query: String): String?
    private external fun nativeSetProfile(handle: Long, index: Int): Int
    private external fun nativeProfileNamesJson(): String?
    private external fun nativeParseSshConfigJson(config: String): String?
    private external fun nativeFormatPaste(handle: Long, text: String): String?

    fun create(cols: Int, rows: Int): Long = synchronized(lock) { nativeCreate(cols, rows) }

    fun destroy(handle: Long) {
        if (handle == 0L) return
        synchronized(lock) { nativeDestroy(handle) }
    }

    fun resize(handle: Long, cols: Int, rows: Int) {
        if (handle == 0L) return
        synchronized(lock) { nativeResize(handle, cols, rows) }
    }

    fun clear(handle: Long) {
        if (handle == 0L) return
        synchronized(lock) { nativeClear(handle) }
    }

    fun feedText(handle: Long, text: String) {
        if (handle == 0L || text.isEmpty()) return
        synchronized(lock) { nativeFeedText(handle, text) }
    }

    fun renderFrame(handle: Long, scrollBack: Int): String {
        if (handle == 0L) return ""
        return synchronized(lock) { nativeRenderFrame(handle, scrollBack) }
    }

    fun visibleText(handle: Long): String {
        if (handle == 0L) return ""
        return synchronized(lock) { nativeVisibleText(handle) }
    }

    fun autocompleteJson(handle: Long, line: String): String? {
        if (handle == 0L) return null
        return synchronized(lock) { nativeAutocompleteJson(handle, line) }
    }

    fun takeClipboard(handle: Long): String? {
        if (handle == 0L) return null
        return synchronized(lock) { nativeTakeClipboard(handle) }
    }

    fun searchScrollbackJson(handle: Long, query: String): String? {
        if (handle == 0L || query.isEmpty()) return null
        return synchronized(lock) { nativeSearchScrollbackJson(handle, query) }
    }

    fun setProfile(handle: Long, index: Int): Boolean {
        if (handle == 0L || index < 0) return false
        return synchronized(lock) { nativeSetProfile(handle, index) == 1 }
    }

    fun profileNamesJson(): String? = synchronized(lock) { nativeProfileNamesJson() }

    fun parseSshConfigJson(config: String): String? {
        if (config.isBlank()) return "[]"
        return synchronized(lock) { nativeParseSshConfigJson(config) }
    }

    fun formatPaste(handle: Long, text: String): String {
        if (handle == 0L || text.isEmpty()) return text
        return synchronized(lock) { nativeFormatPaste(handle, text) ?: text }
    }
}
