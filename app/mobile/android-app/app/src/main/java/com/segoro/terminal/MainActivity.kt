package com.segoro.terminal

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import org.json.JSONObject
import java.nio.charset.StandardCharsets
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * True mobile terminal screen powered by Rust `segoro_core` VT100 emulator + autocomplete.
 * Full-screen #000000 canvas with direct keyboard input, minimal 40dp top bar, and a single
 * compact terminal keybar (ESC, TAB, CTRL, ^C, arrows).
 *
 * Each [TerminalTab] owns its own emulator, local shell and SSH connection; input and rendering
 * always go to [activeTab] while background tabs keep running.
 */
class MainActivity : Activity(), TerminalInputListener {
    companion object {
        init {
            System.loadLibrary("segoro_core")
        }

        private const val PREFS_NAME = "segoro_prefs"
        private const val KEY_LAST_TARGET = "last_ssh_target"
        private const val KEY_LAST_PORT = "last_ssh_port"
        private const val MAX_HISTORY = 100

        /**
         * Undo whatever a remote full-screen app left behind when SSH ends: abort a half-received
         * sequence, leave the alt screen, reset scroll region, style and modes (keeping the cursor),
         * then start a new line and erase everything below it.
         */
        private const val RESET_AFTER_SSH =
            "\u0018\u001B[?1049l\u001B7\u001B[r\u001B8\u001B[0m\u001B[?25h\u001B[?1l\u001B[?2004l\r\n\u001B[J"

        // True neutral darks (no navy, no slate), 4.5:1+ text contrast, one accent
        private val BG_GROUND = Color.BLACK
        private val BG_CHROME = Color.parseColor("#111111")
        private val BG_KEY = Color.parseColor("#1C1C1C")
        private val LINE_HAIR = Color.parseColor("#222222")
        private val LINE_CONTROL = Color.parseColor("#333333")
        private val TEXT_INK = Color.parseColor("#F2F2F2")
        private val TEXT_SECONDARY = Color.parseColor("#B4B4B4")
        private val TEXT_META = Color.parseColor("#8E8E8E")
        private val ACCENT = Color.parseColor("#58A6FF")
        private val STATUS_LIVE = Color.parseColor("#3FC07A")
        private val STATUS_IDLE = Color.parseColor("#6E6E6E")
        private val DANGER_INK = Color.parseColor("#E5566F")
        private val DANGER_BG = Color.parseColor("#241216")
        private val WARN_INK = Color.parseColor("#E0B050")
    }

    private external fun nativeCreate(cols: Int, rows: Int): Long
    private external fun nativeDestroy(handle: Long)
    private external fun nativeResize(handle: Long, cols: Int, rows: Int)
    private external fun nativeClear(handle: Long)
    private external fun nativeFeedText(handle: Long, text: String)
    private external fun nativeRenderFrame(handle: Long, scrollBack: Int): String
    private external fun nativeVisibleText(handle: Long): String
    private external fun nativeAutocompleteJson(handle: Long, line: String): String

    private val rustLock = Any()
    private val tabs = ArrayList<TerminalTab>()
    @Volatile private lateinit var activeTab: TerminalTab

    private val sessionManager: TerminalSessionManager get() = activeTab.sessionManager
    private val localLine: StringBuilder get() = activeTab.localLine
    private val commandHistory = ArrayList<String>() // shared by all tabs
    private var ctrlArmed = false

    private val renderPending = AtomicBoolean(false)

    private lateinit var statusDot: View
    private lateinit var sessionTitle: TextView
    private lateinit var sshBtn: TextView
    private lateinit var terminalView: TerminalCanvasView
    private lateinit var safetyBar: TextView
    private lateinit var tabScroll: HorizontalScrollView
    private lateinit var tabRow: LinearLayout
    private lateinit var suggestScroll: HorizontalScrollView
    private lateinit var suggestRow: LinearLayout
    private lateinit var ctrlKeyView: TextView

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private fun flatBox(fill: Int, radiusDp: Int, stroke: Int? = null): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(radiusDp).toFloat()
            setColor(fill)
            if (stroke != null) setStroke(dp(1), stroke)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        window.statusBarColor = BG_CHROME
        window.navigationBarColor = BG_CHROME

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(BG_GROUND)
            fitsSystemWindows = true
        }

        // --- Minimal 42dp Top Bar ---
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(BG_CHROME)
            setPadding(dp(12), dp(6), dp(12), dp(6))
        }

        statusDot = View(this).apply {
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(STATUS_IDLE)
            }
        }
        topBar.addView(statusDot, LinearLayout.LayoutParams(dp(7), dp(7)).apply {
            marginEnd = dp(8)
        })

        sessionTitle = TextView(this).apply {
            text = "segoro ~"
            setTextColor(TEXT_INK)
            typeface = Typeface.MONOSPACE
            textSize = 13f
            isSingleLine = true
        }
        topBar.addView(sessionTitle, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        val newTabBtn = TextView(this).apply {
            text = "+"
            contentDescription = "New tab"
            setTextColor(TEXT_INK)
            typeface = Typeface.MONOSPACE
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(BG_KEY, 4, LINE_CONTROL)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { openTab() }
        }
        topBar.addView(newTabBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(8)
            marginEnd = dp(8)
        })

        val pasteBtn = TextView(this).apply {
            text = "Paste"
            setTextColor(TEXT_SECONDARY)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(BG_KEY, 4, LINE_CONTROL)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            setOnClickListener { pasteFromClipboard() }
        }
        topBar.addView(pasteBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(8)
        })

        sshBtn = TextView(this).apply {
            text = "SSH"
            setTextColor(TEXT_INK)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(BG_KEY, 4, LINE_CONTROL)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener {
                if (sessionManager.isSshConnected) {
                    sessionManager.disconnectSsh()
                } else {
                    showSshDialog()
                }
            }
        }
        topBar.addView(sshBtn)
        root.addView(topBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        root.addView(View(this).apply { setBackgroundColor(LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))

        // --- Tab Strip (hidden while only one tab is open) ---
        tabRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        tabScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setBackgroundColor(BG_CHROME)
            addView(tabRow)
        }
        root.addView(tabScroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Full-Screen Terminal Canvas ---
        terminalView = TerminalCanvasView(this, this)
        root.addView(terminalView, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))

        // --- Conditional Safety Guard Strip (hidden unless triggered) ---
        safetyBar = TextView(this).apply {
            visibility = View.GONE
            setBackgroundColor(DANGER_BG)
            setTextColor(DANGER_INK)
            typeface = Typeface.MONOSPACE
            textSize = 12f
            setPadding(dp(12), dp(6), dp(12), dp(6))
        }
        root.addView(safetyBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Conditional Autocomplete Strip (hidden when idle or in SSH) ---
        suggestRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        suggestScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setBackgroundColor(BG_CHROME)
            addView(suggestRow)
        }
        root.addView(suggestScroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Single Compact Terminal Keybar (8 thumb-friendly keys) ---
        root.addView(View(this).apply { setBackgroundColor(LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
        val keyBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(BG_CHROME)
            setPadding(dp(6), dp(5), dp(6), dp(5))
        }

        val keys = listOf("ESC", "TAB", "CTRL", "^C", "←", "↓", "↑", "→")
        for (i in keys.indices) {
            val label = keys[i]
            val btn = TextView(this).apply {
                text = label
                textSize = 12f
                typeface = Typeface.MONOSPACE
                setTextColor(TEXT_INK)
                gravity = Gravity.CENTER
                background = flatBox(BG_KEY, 4, LINE_HAIR)
                setPadding(dp(2), dp(8), dp(2), dp(8))
                setOnClickListener { handleKeyBarTap(label) }
            }
            if (label == "CTRL") {
                ctrlKeyView = btn
            }
            val lp = LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply {
                if (i > 0) marginStart = dp(4)
            }
            keyBar.addView(btn, lp)
        }
        root.addView(keyBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        setContentView(root)

        // Start in local shell with a clean prompt right on the canvas
        openTab()
        terminalView.post { terminalView.focusAndShowKeyboard() }
    }

    // --- Tabs (main thread only) ---

    private fun openTab() {
        val cols = terminalView.currentCols()
        val rows = terminalView.currentRows()
        val tab = TerminalTab(nativeCreate(cols, rows))
        tab.sessionManager.resizePty(cols, rows)
        tabs.add(tab)
        writeLocalPrompt(freshLine = false, tab = tab)
        tab.sessionManager.startLocalShell()
        selectTab(tab)
    }

    private fun selectTab(tab: TerminalTab) {
        activeTab = tab
        setCtrlArmed(false)
        terminalView.resetScroll()
        refreshLocalSuggestions()
        refreshChrome()
        scheduleRender()
    }

    private fun closeTab(tab: TerminalTab) {
        val idx = tabs.indexOf(tab)
        if (idx < 0 || tabs.size <= 1) return
        tabs.removeAt(idx)
        tab.close()
        updateKeepAlive()
        if (tab === activeTab) {
            selectTab(tabs[idx.coerceAtMost(tabs.size - 1)])
        } else {
            refreshChrome()
        }
    }

    /** Sync the top bar and tab strip with the active tab. */
    private fun refreshChrome() {
        val label = activeTab.sshLabel
        (statusDot.background as? GradientDrawable)?.setColor(if (label != null) STATUS_LIVE else STATUS_IDLE)
        sessionTitle.text = label ?: "segoro ~"
        sshBtn.text = if (label != null) "Disconnect" else "SSH"
        sshBtn.setTextColor(if (label != null) DANGER_INK else TEXT_INK)

        tabRow.removeAllViews()
        tabScroll.visibility = if (tabs.size > 1) View.VISIBLE else View.GONE
        if (tabs.size <= 1) return
        tabs.forEachIndexed { i, tab ->
            val lp = LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
                if (i > 0) marginStart = dp(6)
            }
            tabRow.addView(buildTabChip(i + 1, tab), lp)
        }
        // Child positions are only known after layout
        tabScroll.post {
            val chip = tabRow.getChildAt(tabs.indexOf(activeTab)) ?: return@post
            if (chip.left < tabScroll.scrollX || chip.right > tabScroll.scrollX + tabScroll.width) {
                tabScroll.smoothScrollTo(chip.left - dp(8), 0)
            }
        }
    }

    private fun buildTabChip(number: Int, tab: TerminalTab): View {
        val active = tab === activeTab
        val name = tab.sshLabel ?: "sh"
        val chip = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = flatBox(BG_KEY, 4, if (active) ACCENT else LINE_HAIR)
        }
        chip.addView(TextView(this).apply {
            text = "$number $name"
            contentDescription = "Tab $number, $name"
            isSelected = active
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(
                when {
                    tab.sshLabel != null -> STATUS_LIVE
                    active -> TEXT_INK
                    else -> TEXT_SECONDARY
                }
            )
            setPadding(dp(12), dp(8), dp(if (active) 4 else 12), dp(8))
            setOnClickListener { if (tab !== activeTab) selectTab(tab) }
        })
        // Only the active tab can be closed, so switching never closes a session by mis-tap
        if (active) {
            chip.addView(TextView(this).apply {
                text = "×"
                contentDescription = "Close tab $number"
                textSize = 14f
                typeface = Typeface.MONOSPACE
                setTextColor(TEXT_SECONDARY)
                gravity = Gravity.CENTER
                setPadding(dp(12), 0, dp(12), 0)
                setOnClickListener { closeTab(tab) }
            }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        return chip
    }

    // --- Local Prompt Rendering directly into Rust VT100 Emulator ---

    private fun writeLocalPrompt(freshLine: Boolean, tab: TerminalTab = activeTab) {
        val prefix = if (freshLine) "\r\n" else ""
        feedEmulator("${prefix}\u001B[38;2;142;142;142msegoro ~ $\u001B[0m ", tab)
    }

    private fun redrawLocalLine() {
        feedEmulator("\r\u001B[2K\u001B[38;2;142;142;142msegoro ~ $\u001B[0m ${localLine}")
        refreshLocalSuggestions()
    }

    private fun feedEmulator(text: String, tab: TerminalTab = activeTab) {
        if (text.isEmpty()) return
        synchronized(rustLock) {
            if (tab.rustHandle != 0L) {
                nativeFeedText(tab.rustHandle, text)
            }
        }
        if (::activeTab.isInitialized && tab === activeTab) scheduleRender()
    }

    private fun scheduleRender() {
        if (!renderPending.compareAndSet(false, true)) return
        runOnUiThread {
            renderPending.set(false)
            val encoded = synchronized(rustLock) {
                val handle = activeTab.rustHandle
                if (handle == 0L) "" else nativeRenderFrame(handle, terminalView.currentScrollBack())
            }
            if (encoded.isNotEmpty()) {
                terminalView.updateFrame(encoded)
            }
        }
    }

    // --- Sticky CTRL modifier ---

    private fun setCtrlArmed(armed: Boolean) {
        ctrlArmed = armed
        runOnUiThread {
            if (armed) {
                ctrlKeyView.setTextColor(ACCENT)
                ctrlKeyView.background = flatBox(BG_KEY, 4, ACCENT)
            } else {
                ctrlKeyView.setTextColor(TEXT_INK)
                ctrlKeyView.background = flatBox(BG_KEY, 4, LINE_HAIR)
            }
        }
    }

    private fun handleKeyBarTap(label: String) {
        terminalView.resetScroll()
        when (label) {
            "ESC" -> onSpecialKey("\u001B")
            "TAB" -> onSpecialKey("\t")
            "CTRL" -> setCtrlArmed(!ctrlArmed)
            "^C" -> onControlKey(0x03)
            "←" -> onSpecialKey("\u001B[D")
            "↓" -> onSpecialKey("\u001B[B")
            "↑" -> onSpecialKey("\u001B[A")
            "→" -> onSpecialKey("\u001B[C")
        }
    }

    // --- TerminalInputListener (direct canvas typing) ---

    override fun onTextInput(text: String) {
        if (ctrlArmed && text.isNotEmpty()) {
            val ch = text[0]
            setCtrlArmed(false)
            val ctrl = ch.uppercaseChar().code and 0x1F
            if (ctrl in 1..31) {
                onControlKey(ctrl)
                return
            }
        }

        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(text.toByteArray(StandardCharsets.UTF_8))
            return
        }

        // Local mode: append directly to the prompt line
        for (ch in text) {
            if (ch == '\n' || ch == '\r') {
                onEnter()
            } else if (ch.code >= 0x20) {
                localLine.append(ch)
                feedEmulator(ch.toString())
            }
        }
        refreshLocalSuggestions()
    }

    override fun onBackspace() {
        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(byteArrayOf(0x7F))
            return
        }
        if (localLine.isNotEmpty()) {
            localLine.setLength(localLine.length - 1)
            feedEmulator("\b \b")
            refreshLocalSuggestions()
        }
    }

    override fun onEnter() {
        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(byteArrayOf('\r'.code.toByte()))
            return
        }

        val cmd = localLine.toString().trim()
        localLine.setLength(0)
        activeTab.historyIndex = -1
        hideLocalSuggestions()
        feedEmulator("\r\n")

        if (cmd.isEmpty()) {
            writeLocalPrompt(freshLine = false)
            return
        }

        if (commandHistory.lastOrNull() != cmd) {
            commandHistory.add(cmd)
            if (commandHistory.size > MAX_HISTORY) {
                commandHistory.removeAt(0)
            }
        }

        if (cmd == "clear") {
            clearScreen()
            writeLocalPrompt(freshLine = false)
            return
        }

        val parsedSsh = TerminalSessionManager.parseSshCommand(cmd)
        if (parsedSsh != null) {
            parsedSsh.onSuccess { target ->
                saveLastTarget(target)
                connectActiveTab(target)
            }.onFailure { err ->
                feedEmulator("${err.message}\r\n")
                writeLocalPrompt(freshLine = false)
            }
            return
        }

        sessionManager.executeLocalLine(cmd)
    }

    override fun onSpecialKey(seq: String) {
        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(seq.toByteArray(StandardCharsets.UTF_8))
            return
        }

        when (seq) {
            "\t" -> {
                if (suggestScroll.visibility == View.VISIBLE && suggestRow.childCount > 0) {
                    suggestRow.getChildAt(0).performClick()
                }
            }
            "\u001B" -> {
                if (localLine.isNotEmpty()) {
                    localLine.setLength(0)
                    redrawLocalLine()
                }
            }
            "\u001B[A" -> stepHistory(-1)
            "\u001B[B" -> stepHistory(1)
        }
    }

    override fun onControlKey(ctrlByte: Int) {
        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(byteArrayOf(ctrlByte.toByte()))
            return
        }
        when (ctrlByte) {
            0x03 -> { // Ctrl+C
                localLine.setLength(0)
                hideLocalSuggestions()
                feedEmulator("^C\r\n")
                sessionManager.interruptLocalShell()
                writeLocalPrompt(freshLine = false)
            }
            0x0C -> { // Ctrl+L
                clearScreen()
                writeLocalPrompt(freshLine = false)
                if (localLine.isNotEmpty()) {
                    feedEmulator(localLine.toString())
                }
            }
            0x15 -> { // Ctrl+U
                localLine.setLength(0)
                redrawLocalLine()
            }
        }
    }

    override fun onGridResize(cols: Int, rows: Int) {
        synchronized(rustLock) {
            for (tab in tabs) {
                if (tab.rustHandle != 0L) nativeResize(tab.rustHandle, cols, rows)
            }
        }
        for (tab in tabs) tab.sessionManager.resizePty(cols, rows)
        scheduleRender()
    }

    override fun onScrollChanged(scrollBack: Int) {
        scheduleRender()
    }

    override fun onLongPressMenu() {
        val items = arrayOf("Paste", "Copy visible text", "Larger text", "Smaller text", "Clear screen")
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setItems(items) { _, which ->
                when (which) {
                    0 -> pasteFromClipboard()
                    1 -> copyVisibleText()
                    2 -> terminalView.adjustFontSize(1.5f)
                    3 -> terminalView.adjustFontSize(-1.5f)
                    4 -> {
                        clearScreen()
                        if (!sessionManager.isSshConnected) {
                            writeLocalPrompt(freshLine = false)
                        }
                    }
                }
            }
            .show()
    }

    override fun onCopyText(text: String) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        cm.setPrimaryClip(ClipData.newPlainText("Segoro Terminal", text))
    }

    override fun onPasteRequest() = pasteFromClipboard()

    override fun onOpenLink(url: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, "No app can open this link", Toast.LENGTH_SHORT).show()
        }
    }

    private fun stepHistory(delta: Int) {
        if (commandHistory.isEmpty()) return
        val tab = activeTab
        tab.historyIndex = if (tab.historyIndex == -1) {
            if (delta < 0) commandHistory.size - 1 else -1
        } else {
            (tab.historyIndex + delta).coerceIn(0, commandHistory.size)
        }
        localLine.setLength(0)
        if (tab.historyIndex in commandHistory.indices) {
            localLine.append(commandHistory[tab.historyIndex])
        } else {
            tab.historyIndex = -1
        }
        redrawLocalLine()
    }

    private fun clearScreen() {
        synchronized(rustLock) {
            if (activeTab.rustHandle != 0L) {
                nativeClear(activeTab.rustHandle)
            }
        }
        terminalView.resetScroll()
        scheduleRender()
    }

    private fun pasteFromClipboard() {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        val text = cm.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString() ?: return
        if (text.isEmpty()) return
        terminalView.resetScroll()
        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(text.toByteArray(StandardCharsets.UTF_8))
        } else {
            onTextInput(text)
        }
    }

    private fun copyVisibleText() {
        val text = synchronized(rustLock) {
            if (activeTab.rustHandle == 0L) "" else nativeVisibleText(activeTab.rustHandle)
        }
        onCopyText(text)
    }

    // --- Quiet Local Autocomplete & Safety Guard ---

    private fun hideLocalSuggestions() {
        runOnUiThread {
            suggestRow.removeAllViews()
            suggestScroll.visibility = View.GONE
            safetyBar.visibility = View.GONE
        }
    }

    private fun refreshLocalSuggestions() {
        if (sessionManager.isSshConnected) {
            hideLocalSuggestions()
            return
        }
        val line = localLine.toString()
        if (line.isBlank()) {
            hideLocalSuggestions()
            return
        }
        val jsonStr = synchronized(rustLock) {
            if (activeTab.rustHandle == 0L) null else nativeAutocompleteJson(activeTab.rustHandle, line)
        } ?: return

        val json = runCatching { JSONObject(jsonStr) }.getOrNull() ?: return
        runOnUiThread {
            suggestRow.removeAllViews()

            val warn = json.optJSONObject("safety_warning")
            if (warn != null) {
                safetyBar.visibility = View.VISIBLE
                safetyBar.text = "SAFETY: ${warn.optString("title")}. ${warn.optString("detail")}"
            } else {
                safetyBar.visibility = View.GONE
            }

            val arr = json.optJSONArray("suggestions")
            if (arr == null || arr.length() == 0) {
                suggestScroll.visibility = View.GONE
                return@runOnUiThread
            }

            suggestScroll.visibility = View.VISIBLE
            for (i in 0 until minOf(arr.length(), 4)) {
                val item = arr.getJSONObject(i)
                val label = item.optString("label")
                val badge = item.optString("badge")
                val replacement = item.optString("replacement")
                val erase = item.optInt("erase_chars", 0)

                val chip = TextView(this).apply {
                    text = if (badge == "FIX") "fix: $label" else label
                    textSize = 12f
                    typeface = Typeface.MONOSPACE
                    setTextColor(if (badge == "FIX") WARN_INK else TEXT_SECONDARY)
                    background = flatBox(BG_KEY, 4, LINE_HAIR)
                    setPadding(dp(10), dp(5), dp(10), dp(5))
                    setOnClickListener {
                        val cur = localLine.toString()
                        val kept = cur.dropLast(erase.coerceAtMost(cur.length))
                        localLine.setLength(0)
                        localLine.append(kept).append(replacement).append(' ')
                        redrawLocalLine()
                    }
                }
                val lp = LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
                    if (i > 0) marginStart = dp(6)
                }
                suggestRow.addView(chip, lp)
            }
        }
    }

    // --- SSH Quick-Connect Dialog ---

    private fun saveLastTarget(target: SshTarget) {
        getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_TARGET, "${target.user}@${target.host}")
            .putInt(KEY_LAST_PORT, target.port)
            .apply()
    }

    private fun connectActiveTab(target: SshTarget, password: String? = null, privateKey: String? = null) {
        sessionManager.connectSsh(target, initialPassword = password, privateKeyPem = privateKey)
        // Start while still in the foreground: Android refuses once the app is in the background
        updateKeepAlive()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            // Only affects whether the notification is visible; sessions stay alive either way
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
    }

    private fun updateKeepAlive() {
        SshKeepAliveService.update(this, tabs.count { it.sessionManager.isSshActive })
    }

    private fun showSshDialog() {
        val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val lastTarget = prefs.getString(KEY_LAST_TARGET, "") ?: ""
        val lastPort = prefs.getInt(KEY_LAST_PORT, 22)

        val wrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(12), dp(20), dp(4))
        }

        fun fieldLabel(text: String): TextView = TextView(this).apply {
            this.text = text
            textSize = 12f
            setTextColor(TEXT_META)
            setPadding(0, dp(8), 0, dp(2))
        }

        val targetField = EditText(this).apply {
            hint = "user@host"
            setText(lastTarget)
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val portField = EditText(this).apply {
            hint = "22"
            setText(lastPort.toString())
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val passwordField = EditText(this).apply {
            hint = "Leave blank to prompt or use key"
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        val keyField = EditText(this).apply {
            hint = "Optional PEM / OpenSSH key"
            minLines = 2
            maxLines = 4
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }

        wrap.addView(fieldLabel("Target"))
        wrap.addView(targetField)
        wrap.addView(fieldLabel("Port"))
        wrap.addView(portField)
        wrap.addView(fieldLabel("Password"))
        wrap.addView(passwordField)
        wrap.addView(fieldLabel("Private key (optional)"))
        wrap.addView(keyField)

        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("SSH Connect")
            .setView(wrap)
            .setPositiveButton("Connect") { _, _ ->
                val rawTarget = targetField.text.toString().trim()
                val atIdx = rawTarget.lastIndexOf('@')
                val port = portField.text.toString().trim().toIntOrNull() ?: 22
                if (atIdx <= 0 || atIdx >= rawTarget.length - 1) {
                    feedEmulator("\r\n[ssh] Enter target as user@host\r\n")
                    writeLocalPrompt(freshLine = false)
                    return@setPositiveButton
                }
                val user = rawTarget.substring(0, atIdx)
                val host = rawTarget.substring(atIdx + 1)
                TerminalSessionManager.validateTarget(user, host, port)
                    .onSuccess { target ->
                        saveLastTarget(target)
                        val pw = passwordField.text.toString().takeIf { it.isNotEmpty() }
                        val key = keyField.text.toString().takeIf { it.isNotBlank() }
                        localLine.setLength(0)
                        hideLocalSuggestions()
                        connectActiveTab(target, pw, key)
                    }
                    .onFailure { err ->
                        feedEmulator("\r\n[ssh] ${err.message}\r\n")
                        writeLocalPrompt(freshLine = false)
                    }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    // --- One terminal tab: emulator + shell/SSH session + pending input line ---

    private inner class TerminalTab(var rustHandle: Long) : SessionListener {
        val sessionManager = TerminalSessionManager(filesDir, this)
        val localLine = StringBuilder()
        var historyIndex = -1
        var sshLabel: String? = null
        @Volatile private var closed = false

        fun close() {
            closed = true
            sessionManager.shutdown()
            synchronized(rustLock) {
                if (rustHandle != 0L) {
                    nativeDestroy(rustHandle)
                    rustHandle = 0L
                }
            }
        }

        override fun onTerminalBytes(utf8Chunk: String, isSshStream: Boolean) {
            feedEmulator(utf8Chunk, this)
        }

        override fun onLocalCommandFinished() {
            if (!sessionManager.isSshConnected) {
                writeLocalPrompt(freshLine = false, tab = this)
            }
            runOnUiThread { if (!closed) updateKeepAlive() }
        }

        override fun onStatusChanged(connectedSshLabel: String?, endMessage: String?) {
            if (connectedSshLabel != null) {
                // Clear synchronously BEFORE the SSH read loop starts so MOTD/prompt is never wiped
                synchronized(rustLock) {
                    if (rustHandle != 0L) nativeClear(rustHandle)
                }
            }
            runOnUiThread {
                if (closed) return@runOnUiThread
                sshLabel = connectedSshLabel
                localLine.setLength(0)
                if (connectedSshLabel == null) {
                    val message = if (endMessage != null) "$endMessage\r\n" else ""
                    feedEmulator(RESET_AFTER_SSH + message, this)
                    writeLocalPrompt(freshLine = false, tab = this)
                }
                refreshChrome()
                updateKeepAlive()
                if (connectedSshLabel != null && this === activeTab) {
                    hideLocalSuggestions()
                    terminalView.resetScroll()
                    scheduleRender()
                    terminalView.focusAndShowKeyboard()
                }
            }
        }

        override fun onConfirmHostKey(message: String): Boolean {
            val result = AtomicBoolean(false)
            val latch = CountDownLatch(1)
            runOnUiThread {
                if (closed || isFinishing || isDestroyed) {
                    latch.countDown()
                    return@runOnUiThread
                }
                AlertDialog.Builder(this@MainActivity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                    .setTitle("Verify SSH Host Key")
                    .setMessage(message)
                    .setCancelable(false)
                    .setPositiveButton("Trust") { _, _ ->
                        result.set(true)
                        latch.countDown()
                    }
                    .setNegativeButton("Cancel") { _, _ ->
                        result.set(false)
                        latch.countDown()
                    }
                    .show()
            }
            runCatching { latch.await() }
            return result.get()
        }

        override fun onPromptSecret(title: String, prompt: String): String? {
            val answer = AtomicReference<String?>(null)
            val latch = CountDownLatch(1)
            runOnUiThread {
                if (closed || isFinishing || isDestroyed) {
                    latch.countDown()
                    return@runOnUiThread
                }
                val field = EditText(this@MainActivity).apply {
                    isSingleLine = true
                    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                    hint = "Password"
                }
                val wrap = LinearLayout(this@MainActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(dp(20), dp(8), dp(20), dp(4))
                    addView(field)
                }
                AlertDialog.Builder(this@MainActivity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                    .setTitle(title)
                    .setMessage(prompt)
                    .setView(wrap)
                    .setCancelable(false)
                    .setPositiveButton("Connect") { _, _ ->
                        answer.set(field.text.toString())
                        latch.countDown()
                    }
                    .setNegativeButton("Cancel") { _, _ ->
                        answer.set(null)
                        latch.countDown()
                    }
                    .show()
            }
            runCatching { latch.await() }
            return answer.get()
        }
    }

    /** Back leaves the app like Home does; finishing would close every tab. */
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        tabs.forEach { it.close() }
        tabs.clear()
        updateKeepAlive()
        super.onDestroy()
    }
}
