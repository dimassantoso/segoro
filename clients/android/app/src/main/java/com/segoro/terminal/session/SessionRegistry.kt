package com.segoro.terminal.session

import java.io.File

/**
 * Process-level owner of live [TerminalTab] instances so Android backgrounding or
 * Activity destruction does not tear down active SSH sockets or scrollback buffers.
 * [com.segoro.terminal.MainActivity] attaches on create and detaches on destroy.
 */
object SessionRegistry : TabEventCallback {
    val tabs = ArrayList<TerminalTab>()
    var activeTabIndex: Int = 0
    val commandHistory = ArrayList<String>()

    @Volatile private var uiCallback: TabEventCallback? = null

    fun attachUi(callback: TabEventCallback) {
        uiCallback = callback
    }

    fun detachUi(callback: TabEventCallback) {
        if (uiCallback === callback) {
            uiCallback = null
        }
    }

    fun createTab(appFilesDir: File, cols: Int, rows: Int, profileIndex: Int, after: TerminalTab? = null): TerminalTab {
        val tab = TerminalTab(appFilesDir, cols, rows, this)
        tab.setProfile(profileIndex)
        synchronized(tabs) {
            val at = if (after != null && after in tabs) tabs.indexOf(after) + 1 else tabs.size
            tabs.add(at, tab)
            activeTabIndex = at
        }
        return tab
    }

    fun closeTab(tab: TerminalTab) {
        synchronized(tabs) {
            val idx = tabs.indexOf(tab)
            if (idx < 0) return
            tabs.removeAt(idx)
            activeTabIndex = activeTabIndex.coerceIn(0, (tabs.size - 1).coerceAtLeast(0))
        }
        tab.close()
    }

    fun closeAllTabs() {
        val copy: List<TerminalTab>
        synchronized(tabs) {
            copy = ArrayList(tabs)
            tabs.clear()
            activeTabIndex = 0
        }
        copy.forEach { it.close() }
    }

    fun activeSshCount(): Int {
        synchronized(tabs) {
            return tabs.count { it.sessionManager.isSshActive }
        }
    }

    /** Tells every session whether the app is on screen, so hidden ones use the radio less. */
    fun setInBackground(background: Boolean) {
        synchronized(tabs) { ArrayList(tabs) }.forEach { it.sessionManager.setInBackground(background) }
    }

    fun pingAllSsh() {
        synchronized(tabs) { ArrayList(tabs) }.forEach { it.sessionManager.pingSsh() }
    }

    fun disconnectAllSsh() {
        val copy: List<TerminalTab>
        synchronized(tabs) {
            copy = ArrayList(tabs)
        }
        copy.forEach { it.sessionManager.disconnectSsh() }
    }

    override fun onTabBytes(tab: TerminalTab, utf8Chunk: String) {
        // Always feed the Rust emulator even while MainActivity is detached in the background.
        tab.feed(utf8Chunk)
        uiCallback?.onTabBytes(tab, utf8Chunk)
    }

    override fun onTabLocalCommandFinished(tab: TerminalTab) {
        if (!tab.sessionManager.isSshConnected) {
            tab.feed("\u001B[38;2;142;142;142msegoro ~ $\u001B[0m ")
        }
        uiCallback?.onTabLocalCommandFinished(tab)
    }

    override fun onTabSshStatusChanged(tab: TerminalTab, connectedSshLabel: String?, endMessage: String?) {
        tab.sshLabel = connectedSshLabel
        tab.localLine.setLength(0)
        if (connectedSshLabel == null) {
            tab.remoteTitle = null
            val reset = "\u0018\u001B[?1049l\u001B7\u001B[r\u001B8\u001B[0m\u001B[?25h\u001B[?1l\u001B[?1000l\u001B[?1006l\u001B[?2004l\r\n\u001B[J"
            val msg = if (endMessage != null) "$endMessage\r\n" else ""
            tab.feed(reset + msg + "\u001B[38;2;142;142;142msegoro ~ $\u001B[0m ")
        }
        uiCallback?.onTabSshStatusChanged(tab, connectedSshLabel, endMessage)
    }

    override fun onTabConfirmHostKey(tab: TerminalTab, message: String): Boolean {
        return uiCallback?.onTabConfirmHostKey(tab, message) ?: false
    }

    override fun onTabPromptSecret(tab: TerminalTab, title: String, prompt: String): String? {
        return uiCallback?.onTabPromptSecret(tab, title, prompt)
    }

    override fun onTabPromptPassword(tab: TerminalTab, target: SshTarget): String? {
        return uiCallback?.onTabPromptPassword(tab, target)
    }
}
