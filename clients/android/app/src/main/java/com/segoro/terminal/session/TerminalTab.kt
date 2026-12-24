package com.segoro.terminal.session

import com.segoro.terminal.core.NativeBridge
import java.io.File

interface TabEventCallback {
    fun onTabBytes(tab: TerminalTab, utf8Chunk: String)
    fun onTabLocalCommandFinished(tab: TerminalTab)
    fun onTabSshStatusChanged(tab: TerminalTab, connectedSshLabel: String?, endMessage: String?)
    fun onTabConfirmHostKey(tab: TerminalTab, message: String): Boolean
    fun onTabPromptSecret(tab: TerminalTab, title: String, prompt: String): String?
    fun onTabPromptPassword(tab: TerminalTab, target: SshTarget): String?
}

class TypedPassword(val value: String, val save: Boolean)

/**
 * Owns one terminal tab: its Rust VT100 emulator handle, local/SSH session manager,
 * and pending local input buffer.
 */
class TerminalTab(
    appFilesDir: File,
    cols: Int,
    rows: Int,
    private val callback: TabEventCallback
) : SessionListener {
    @Volatile var rustHandle: Long = NativeBridge.create(cols, rows)
        private set

    val sessionManager = TerminalSessionManager(appFilesDir, this)
    val localLine = StringBuilder()
    var historyIndex = -1
    var sshLabel: String? = null

    /** Name the user gave this tab. Null while it is named automatically. */
    var customName: String? = null
    var savedHostLabel: String? = null

    /** Passwords typed for the current connection, until the server accepts or refuses them. */
    val typedPasswords = HashMap<SshTarget, TypedPassword>()
    var remoteTitle: String? = null
    var lastSshTarget: SshTarget? = null
    var lastKeyId: String? = null
    var lastJumpHostId: String? = null
    var lastLocalForwards: List<LocalForward> = emptyList()
    var lastAutoReconnect: Boolean = true
    var lastBellCount: Long = 0L
    var reconnectAttempts: Int = 0

    @Volatile var isClosed: Boolean = false
        private set

    val autoName: String
        get() {
            val target = lastSshTarget
            val running = sessionManager.runningCommand
            return when {
                target != null && sshLabel != null -> TabNames.ssh(savedHostLabel, target, remoteTitle)
                target != null && (running == null || sessionManager.isSshActive) ->
                    TabNames.ssh(savedHostLabel, target, null)
                running != null -> running
                else -> TabNames.directory(sessionManager.localDir.path, sessionManager.homeDir.path)
            }
        }

    val name: String get() = customName ?: autoName

    init {
        sessionManager.resizePty(cols, rows)
    }

    fun feed(text: String) {
        NativeBridge.feedText(rustHandle, text)
    }

    fun resize(cols: Int, rows: Int) {
        NativeBridge.resize(rustHandle, cols, rows)
        sessionManager.resizePty(cols, rows)
    }

    fun clear() {
        NativeBridge.clear(rustHandle)
    }

    fun renderFrame(scrollBack: Int): String = NativeBridge.renderFrame(rustHandle, scrollBack)

    fun visibleText(): String = NativeBridge.visibleText(rustHandle)

    fun autocompleteJson(line: String): String? = NativeBridge.autocompleteJson(rustHandle, line)

    fun takeClipboard(): String? = NativeBridge.takeClipboard(rustHandle)

    fun searchScrollbackJson(query: String): String? = NativeBridge.searchScrollbackJson(rustHandle, query)

    fun setProfile(index: Int): Boolean = NativeBridge.setProfile(rustHandle, index)

    fun formatPaste(text: String): String = NativeBridge.formatPaste(rustHandle, text)

    fun close() {
        isClosed = true
        sessionManager.shutdown()
        val handle = rustHandle
        rustHandle = 0L
        NativeBridge.destroy(handle)
    }

    override fun onTerminalBytes(utf8Chunk: String, isSshStream: Boolean) {
        callback.onTabBytes(this, utf8Chunk)
    }

    override fun onLocalCommandFinished() {
        callback.onTabLocalCommandFinished(this)
    }

    override fun onStatusChanged(connectedSshLabel: String?, endMessage: String?) {
        if (connectedSshLabel != null) {
            // Clear synchronously BEFORE the SSH read loop starts so MOTD/prompt is never wiped.
            clear()
            // Forget the title of whatever ran in this tab before.
            feed("\u001B]2;zsh\u0007")
        }
        callback.onTabSshStatusChanged(this, connectedSshLabel, endMessage)
    }

    override fun onConfirmHostKey(message: String): Boolean =
        callback.onTabConfirmHostKey(this, message)

    override fun onPromptSecret(title: String, prompt: String): String? =
        callback.onTabPromptSecret(this, title, prompt)

    override fun onPromptPassword(target: SshTarget): String? =
        callback.onTabPromptPassword(this, target)
}
