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
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import com.segoro.terminal.core.FrameParser
import com.segoro.terminal.core.NativeBridge
import com.segoro.terminal.core.SearchHit
import com.segoro.terminal.session.HostStore
import com.segoro.terminal.session.KeyStoreManager
import com.segoro.terminal.session.SshTarget
import com.segoro.terminal.session.TabEventCallback
import com.segoro.terminal.session.TerminalSessionManager
import com.segoro.terminal.session.TerminalTab
import com.segoro.terminal.ui.SshDialogs
import com.segoro.terminal.ui.TerminalCanvasView
import com.segoro.terminal.ui.TerminalInputListener
import com.segoro.terminal.ui.TerminalTheme
import org.json.JSONObject
import java.nio.charset.StandardCharsets
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Slim Android Activity coordinator for the Segoro mobile terminal.
 * Preserves `com.segoro.terminal.MainActivity` component identity for clean APK upgrades.
 */
class MainActivity : Activity(), TerminalInputListener, TabEventCallback {
    companion object {
        private const val PREFS_NAME = "segoro_prefs"
        private const val KEY_LAST_TARGET = "last_ssh_target"
        private const val KEY_LAST_PORT = "last_ssh_port"
        private const val KEY_FONT_SIZE_SP = "font_size_sp"
        private const val KEY_PROFILE_INDEX = "profile_index"
        private const val MAX_HISTORY = 100

        private const val RESET_AFTER_SSH =
            "\u0018\u001B[?1049l\u001B7\u001B[r\u001B8\u001B[0m\u001B[?25h\u001B[?1l\u001B[?1000l\u001B[?1006l\u001B[?2004l\r\n\u001B[J"

        private val PRIMARY_KEYS = listOf("ESC", "TAB", "CTRL", "^C", "←", "↓", "↑", "→", "...")
        private val EXTENDED_KEYS = listOf("|", "~", "/", "-", "_", "ALT", "^D", "^L", "...")
    }

    private val tabs = ArrayList<TerminalTab>()
    @Volatile private lateinit var activeTab: TerminalTab

    private lateinit var hostStore: HostStore
    private lateinit var keyStore: KeyStoreManager
    private var profileNames: List<String> = listOf("True Black")
    private var activeProfileIndex: Int = 0

    private val sessionManager: TerminalSessionManager get() = activeTab.sessionManager
    private val localLine: StringBuilder get() = activeTab.localLine
    private val commandHistory = ArrayList<String>()
    private var ctrlArmed = false
    private var altArmed = false
    private var extendedKeyPage = false
    private val renderPending = AtomicBoolean(false)

    private var searchHits: List<SearchHit> = emptyList()
    private var searchIndex: Int = -1

    private lateinit var statusDot: View
    private lateinit var sessionTitle: TextView
    private lateinit var reconnectBtn: TextView
    private lateinit var sshBtn: TextView
    private lateinit var terminalView: TerminalCanvasView
    private lateinit var findBar: LinearLayout
    private lateinit var findInput: EditText
    private lateinit var findCountText: TextView
    private lateinit var safetyBar: TextView
    private lateinit var tabScroll: HorizontalScrollView
    private lateinit var tabRow: LinearLayout
    private lateinit var suggestScroll: HorizontalScrollView
    private lateinit var suggestRow: LinearLayout
    private lateinit var keyBar: LinearLayout
    private var ctrlKeyView: TextView? = null
    private var altKeyView: TextView? = null

    private fun dp(value: Int): Int = TerminalTheme.dp(this, value)
    private fun flatBox(fill: Int, radiusDp: Int, stroke: Int? = null): GradientDrawable =
        TerminalTheme.flatBox(this, fill, radiusDp, stroke)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        hostStore = HostStore(this)
        keyStore = KeyStoreManager(this)
        profileNames = FrameParser.parseProfileNames(NativeBridge.profileNamesJson())

        val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        activeProfileIndex = prefs.getInt(KEY_PROFILE_INDEX, 0).coerceIn(0, (profileNames.size - 1).coerceAtLeast(0))
        val savedFontSizeSp = prefs.getFloat(KEY_FONT_SIZE_SP, 13f)

        window.statusBarColor = TerminalTheme.BG_CHROME
        window.navigationBarColor = TerminalTheme.BG_CHROME

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(TerminalTheme.BG_GROUND)
            fitsSystemWindows = true
        }

        // --- Minimal 42dp Top Bar ---
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(TerminalTheme.BG_CHROME)
            setPadding(dp(10), dp(6), dp(10), dp(6))
        }

        statusDot = View(this).apply {
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(TerminalTheme.STATUS_IDLE)
            }
        }
        topBar.addView(statusDot, LinearLayout.LayoutParams(dp(7), dp(7)).apply {
            marginEnd = dp(8)
        })

        sessionTitle = TextView(this).apply {
            text = "segoro ~"
            setTextColor(TerminalTheme.TEXT_INK)
            typeface = Typeface.MONOSPACE
            textSize = 13f
            isSingleLine = true
            ellipsize = TextUtils.TruncateAt.END
        }
        topBar.addView(sessionTitle, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        reconnectBtn = TextView(this).apply {
            text = "Retry"
            visibility = View.GONE
            setTextColor(TerminalTheme.ACCENT)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.ACCENT)
            setPadding(dp(9), dp(6), dp(9), dp(6))
            setOnClickListener { reconnectActiveTab() }
        }
        topBar.addView(reconnectBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
        })

        val newTabBtn = TextView(this).apply {
            text = "+"
            contentDescription = "New tab"
            setTextColor(TerminalTheme.TEXT_INK)
            typeface = Typeface.MONOSPACE
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_CONTROL)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            setOnClickListener { openTab() }
        }
        topBar.addView(newTabBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
            marginEnd = dp(6)
        })

        val pasteBtn = TextView(this).apply {
            text = "Paste"
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_CONTROL)
            setPadding(dp(9), dp(6), dp(9), dp(6))
            setOnClickListener { pasteFromClipboard() }
        }
        topBar.addView(pasteBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(6)
        })

        sshBtn = TextView(this).apply {
            text = "SSH"
            setTextColor(TerminalTheme.TEXT_INK)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_CONTROL)
            setPadding(dp(10), dp(6), dp(10), dp(6))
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
        root.addView(View(this).apply { setBackgroundColor(TerminalTheme.LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))

        // --- Tab Strip ---
        tabRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        tabScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
            addView(tabRow)
        }
        root.addView(tabScroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Collapsible Find Bar ---
        findBar = buildFindBar()
        root.addView(findBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Full-Screen Terminal Canvas ---
        terminalView = TerminalCanvasView(this, this).apply {
            setFontSizeSp(savedFontSizeSp, notify = false)
        }
        root.addView(terminalView, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))

        // --- Conditional Safety Guard Strip ---
        safetyBar = TextView(this).apply {
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.DANGER_BG)
            setTextColor(TerminalTheme.DANGER_INK)
            typeface = Typeface.MONOSPACE
            textSize = 12f
            setPadding(dp(12), dp(6), dp(12), dp(6))
        }
        root.addView(safetyBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Conditional Autocomplete Strip ---
        suggestRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        suggestScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
            addView(suggestRow)
        }
        root.addView(suggestScroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Single Compact Terminal Keybar (2-page toggle) ---
        root.addView(View(this).apply { setBackgroundColor(TerminalTheme.LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
        keyBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(TerminalTheme.BG_CHROME)
            setPadding(dp(6), dp(5), dp(6), dp(5))
        }
        rebuildKeyBar()
        root.addView(keyBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        setContentView(root)
        openTab()
        terminalView.post { terminalView.focusAndShowKeyboard() }
    }

    // --- Find Bar ---

    private fun buildFindBar(): LinearLayout {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
            setPadding(dp(10), dp(4), dp(10), dp(4))
        }

        findInput = EditText(this).apply {
            hint = "Find in scrollback"
            setHintTextColor(TerminalTheme.TEXT_META)
            setTextColor(TerminalTheme.TEXT_INK)
            typeface = Typeface.MONOSPACE
            textSize = 12f
            isSingleLine = true
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_CONTROL)
            setPadding(dp(8), dp(5), dp(8), dp(5))
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    runFindQuery(s?.toString().orEmpty())
                }
            })
        }
        bar.addView(findInput, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        findCountText = TextView(this).apply {
            text = "0/0"
            setTextColor(TerminalTheme.TEXT_META)
            typeface = Typeface.MONOSPACE
            textSize = 11f
            setPadding(dp(8), 0, dp(8), 0)
        }
        bar.addView(findCountText)

        fun navBtn(label: String, action: () -> Unit): TextView = TextView(this).apply {
            text = label
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(TerminalTheme.TEXT_INK)
            gravity = Gravity.CENTER
            background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_CONTROL)
            setPadding(dp(9), dp(5), dp(9), dp(5))
            setOnClickListener { action() }
        }

        bar.addView(navBtn("Prev") { stepSearchMatch(1) }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(4)
        })
        bar.addView(navBtn("Next") { stepSearchMatch(-1) }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(4)
        })
        bar.addView(navBtn("×") { closeFindBar() })
        return bar
    }

    private fun openFindBar() {
        findBar.visibility = View.VISIBLE
        findInput.requestFocus()
        runFindQuery(findInput.text.toString())
    }

    private fun closeFindBar() {
        findBar.visibility = View.GONE
        searchHits = emptyList()
        searchIndex = -1
        terminalView.setSearchHighlights(emptyList(), -1)
        terminalView.focusAndShowKeyboard()
    }

    private fun runFindQuery(query: String) {
        if (query.isEmpty()) {
            searchHits = emptyList()
            searchIndex = -1
            findCountText.text = "0/0"
            terminalView.setSearchHighlights(emptyList(), -1)
            return
        }
        val hits = FrameParser.parseSearchHits(activeTab.searchScrollbackJson(query))
        searchHits = hits
        searchIndex = if (hits.isNotEmpty()) 0 else -1
        applyActiveSearchHit()
    }

    private fun stepSearchMatch(delta: Int) {
        if (searchHits.isEmpty()) return
        val n = searchHits.size
        searchIndex = ((searchIndex + delta) % n + n) % n
        applyActiveSearchHit()
    }

    private fun applyActiveSearchHit() {
        if (searchHits.isEmpty() || searchIndex !in searchHits.indices) {
            findCountText.text = "0/0"
            terminalView.setSearchHighlights(emptyList(), -1)
            return
        }
        findCountText.text = "${searchIndex + 1}/${searchHits.size}"
        val hit = searchHits[searchIndex]
        terminalView.setSearchHighlights(searchHits, searchIndex)
        terminalView.scrollToBack(hit.scrollBack)
    }

    // --- Tabs ---

    private fun openTab() {
        val tab = TerminalTab(filesDir, terminalView.currentCols(), terminalView.currentRows(), this)
        tab.setProfile(activeProfileIndex)
        tabs.add(tab)
        writeLocalPrompt(freshLine = false, tab = tab)
        tab.sessionManager.startLocalShell()
        selectTab(tab)
    }

    private fun selectTab(tab: TerminalTab) {
        activeTab = tab
        setCtrlArmed(false)
        setAltArmed(false)
        terminalView.resetScroll()
        if (findBar.visibility == View.VISIBLE) {
            runFindQuery(findInput.text.toString())
        }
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

    private fun refreshChrome() {
        val label = activeTab.sshLabel
        (statusDot.background as? GradientDrawable)?.setColor(
            if (label != null) TerminalTheme.STATUS_LIVE else TerminalTheme.STATUS_IDLE
        )
        sessionTitle.text = label ?: "segoro ~"
        sshBtn.text = if (label != null) "Disconnect" else "SSH"
        sshBtn.setTextColor(if (label != null) TerminalTheme.DANGER_INK else TerminalTheme.TEXT_INK)

        val canReconnect = label == null && !activeTab.sessionManager.isSshActive && activeTab.lastSshTarget != null
        reconnectBtn.visibility = if (canReconnect) View.VISIBLE else View.GONE

        tabRow.removeAllViews()
        tabScroll.visibility = if (tabs.size > 1) View.VISIBLE else View.GONE
        if (tabs.size <= 1) return
        tabs.forEachIndexed { i, tab ->
            val lp = LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
                if (i > 0) marginStart = dp(6)
            }
            tabRow.addView(buildTabChip(i + 1, tab), lp)
        }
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
            background = flatBox(TerminalTheme.BG_KEY, 4, if (active) TerminalTheme.ACCENT else TerminalTheme.LINE_HAIR)
        }
        chip.addView(TextView(this).apply {
            text = "$number $name"
            contentDescription = "Tab $number, $name"
            isSelected = active
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(
                when {
                    tab.sshLabel != null -> TerminalTheme.STATUS_LIVE
                    active -> TerminalTheme.TEXT_INK
                    else -> TerminalTheme.TEXT_SECONDARY
                }
            )
            setPadding(dp(12), dp(8), dp(if (active) 4 else 12), dp(8))
            setOnClickListener { if (tab !== activeTab) selectTab(tab) }
        })
        if (active) {
            chip.addView(TextView(this).apply {
                text = "×"
                contentDescription = "Close tab $number"
                textSize = 14f
                typeface = Typeface.MONOSPACE
                setTextColor(TerminalTheme.TEXT_SECONDARY)
                gravity = Gravity.CENTER
                setPadding(dp(12), 0, dp(12), 0)
                setOnClickListener { closeTab(tab) }
            }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        return chip
    }

    // --- Emulator Rendering & OSC 52 ---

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
        tab.feed(text)
        if (::activeTab.isInitialized && tab === activeTab) scheduleRender()
    }

    private fun scheduleRender() {
        if (!renderPending.compareAndSet(false, true)) return
        runOnUiThread {
            renderPending.set(false)
            activeTab.takeClipboard()?.let { oscText ->
                onCopyText(oscText)
                Toast.makeText(this, "Copied from remote (OSC 52)", Toast.LENGTH_SHORT).show()
            }
            val encoded = activeTab.renderFrame(terminalView.currentScrollBack())
            if (encoded.isNotEmpty()) {
                terminalView.updateFrame(encoded)
            }
        }
    }

    // --- Keybar & Sticky CTRL / ALT ---

    private fun rebuildKeyBar() {
        keyBar.removeAllViews()
        ctrlKeyView = null
        altKeyView = null
        val keys = if (extendedKeyPage) EXTENDED_KEYS else PRIMARY_KEYS
        for (i in keys.indices) {
            val label = keys[i]
            val isArmed = (label == "CTRL" && ctrlArmed) || (label == "ALT" && altArmed)
            val btn = TextView(this).apply {
                text = label
                textSize = 12f
                typeface = Typeface.MONOSPACE
                setTextColor(if (isArmed) TerminalTheme.ACCENT else TerminalTheme.TEXT_INK)
                gravity = Gravity.CENTER
                background = flatBox(TerminalTheme.BG_KEY, 4, if (isArmed) TerminalTheme.ACCENT else TerminalTheme.LINE_HAIR)
                setPadding(dp(2), dp(8), dp(2), dp(8))
                setOnClickListener { handleKeyBarTap(label) }
            }
            if (label == "CTRL") ctrlKeyView = btn
            if (label == "ALT") altKeyView = btn
            val lp = LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply {
                if (i > 0) marginStart = dp(4)
            }
            keyBar.addView(btn, lp)
        }
    }

    private fun setCtrlArmed(armed: Boolean) {
        ctrlArmed = armed
        runOnUiThread {
            ctrlKeyView?.let { v ->
                v.setTextColor(if (armed) TerminalTheme.ACCENT else TerminalTheme.TEXT_INK)
                v.background = flatBox(TerminalTheme.BG_KEY, 4, if (armed) TerminalTheme.ACCENT else TerminalTheme.LINE_HAIR)
            }
        }
    }

    private fun setAltArmed(armed: Boolean) {
        altArmed = armed
        runOnUiThread {
            altKeyView?.let { v ->
                v.setTextColor(if (armed) TerminalTheme.ACCENT else TerminalTheme.TEXT_INK)
                v.background = flatBox(TerminalTheme.BG_KEY, 4, if (armed) TerminalTheme.ACCENT else TerminalTheme.LINE_HAIR)
            }
        }
    }

    private fun handleKeyBarTap(label: String) {
        terminalView.resetScroll()
        when (label) {
            "ESC" -> onSpecialKey("\u001B")
            "TAB" -> onSpecialKey("\t")
            "CTRL" -> setCtrlArmed(!ctrlArmed)
            "ALT" -> setAltArmed(!altArmed)
            "^C" -> onControlKey(0x03)
            "^D" -> onControlKey(0x04)
            "^L" -> onControlKey(0x0C)
            "←" -> onSpecialKey("\u001B[D")
            "↓" -> onSpecialKey("\u001B[B")
            "↑" -> onSpecialKey("\u001B[A")
            "→" -> onSpecialKey("\u001B[C")
            "..." -> {
                extendedKeyPage = !extendedKeyPage
                rebuildKeyBar()
            }
            else -> onTextInput(label)
        }
    }

    // --- TerminalInputListener ---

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
        if (altArmed && text.isNotEmpty()) {
            val ch = text[0]
            setAltArmed(false)
            onSpecialKey("\u001B$ch")
            return
        }

        if (sessionManager.isSshConnected) {
            sessionManager.sendRawToSsh(text.toByteArray(StandardCharsets.UTF_8))
            return
        }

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
            0x03 -> {
                localLine.setLength(0)
                hideLocalSuggestions()
                feedEmulator("^C\r\n")
                sessionManager.interruptLocalShell()
                writeLocalPrompt(freshLine = false)
            }
            0x0C -> {
                clearScreen()
                writeLocalPrompt(freshLine = false)
                if (localLine.isNotEmpty()) {
                    feedEmulator(localLine.toString())
                }
            }
            0x15 -> {
                localLine.setLength(0)
                redrawLocalLine()
            }
        }
    }

    override fun onGridResize(cols: Int, rows: Int) {
        for (tab in tabs) tab.resize(cols, rows)
        scheduleRender()
    }

    override fun onScrollChanged(scrollBack: Int) {
        scheduleRender()
    }

    override fun onFontSizeChanged(sp: Float) {
        getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putFloat(KEY_FONT_SIZE_SP, sp)
            .apply()
    }

    override fun onLongPressMenu() {
        val currentTheme = profileNames.getOrElse(activeProfileIndex) { "True Black" }
        val items = arrayOf(
            "Paste",
            "Copy visible text",
            "Find in scrollback",
            "Theme: $currentTheme",
            "SSH Keys",
            "Larger text",
            "Smaller text",
            "Clear screen"
        )
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setItems(items) { _, which ->
                when (which) {
                    0 -> pasteFromClipboard()
                    1 -> onCopyText(activeTab.visibleText())
                    2 -> openFindBar()
                    3 -> showThemePicker()
                    4 -> SshDialogs.showKeyManagerDialog(
                        activity = this,
                        keyStore = keyStore,
                        hostStore = hostStore,
                        onCopyPublicKey = { pub, name ->
                            onCopyText(pub)
                            Toast.makeText(this, "Copied public key ($name)", Toast.LENGTH_SHORT).show()
                        },
                        onToast = { msg -> Toast.makeText(this, msg, Toast.LENGTH_SHORT).show() }
                    )
                    5 -> terminalView.adjustFontSize(1.5f)
                    6 -> terminalView.adjustFontSize(-1.5f)
                    7 -> {
                        clearScreen()
                        if (!sessionManager.isSshConnected) {
                            writeLocalPrompt(freshLine = false)
                        }
                    }
                }
            }
            .show()
    }

    private fun showThemePicker() {
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Terminal Theme")
            .setSingleChoiceItems(profileNames.toTypedArray(), activeProfileIndex) { dialog, which ->
                activeProfileIndex = which
                getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                    .edit()
                    .putInt(KEY_PROFILE_INDEX, which)
                    .apply()
                for (tab in tabs) tab.setProfile(which)
                scheduleRender()
                dialog.dismiss()
            }
            .setNegativeButton("Cancel", null)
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
        activeTab.clear()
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

    // --- Local Autocomplete & Safety Guard ---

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
        val jsonStr = activeTab.autocompleteJson(line) ?: return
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
                    setTextColor(if (badge == "FIX") TerminalTheme.WARN_INK else TerminalTheme.TEXT_SECONDARY)
                    background = flatBox(TerminalTheme.BG_KEY, 4, TerminalTheme.LINE_HAIR)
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

    // --- SSH Quick Connect, Saved Hosts, Reconnect & Keep-Alive ---

    private fun saveLastTarget(target: SshTarget) {
        getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_TARGET, "${target.user}@${target.host}")
            .putInt(KEY_LAST_PORT, target.port)
            .apply()
    }

    private fun connectActiveTab(
        target: SshTarget,
        password: String? = null,
        keyId: String? = null,
        inlineKey: String? = null
    ) {
        activeTab.lastSshTarget = target
        activeTab.lastKeyId = keyId
        val decryptedKey = keyId?.let { keyStore.decryptKeyBytes(it) }
        if (keyId != null && decryptedKey == null) {
            feedEmulator("\r\n[ssh] Stored key could not be decrypted; falling back to password.\r\n")
        }
        sessionManager.connectSsh(
            target = target,
            initialPassword = password,
            privateKeyPem = if (decryptedKey == null) inlineKey else null,
            privateKeyBytes = decryptedKey
        )
        refreshChrome()
        updateKeepAlive()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
    }

    private fun reconnectActiveTab() {
        val target = activeTab.lastSshTarget ?: return
        connectActiveTab(target = target, keyId = activeTab.lastKeyId)
    }

    private fun updateKeepAlive() {
        SshKeepAliveService.update(this, tabs.count { it.sessionManager.isSshActive })
    }

    private fun showSshDialog() {
        val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val lastTarget = prefs.getString(KEY_LAST_TARGET, "") ?: ""
        val lastPort = prefs.getInt(KEY_LAST_PORT, 22)

        SshDialogs.showSshHubDialog(
            activity = this,
            hostStore = hostStore,
            keyStore = keyStore,
            lastTarget = lastTarget,
            lastPort = lastPort,
            onConnect = { target, pw, keyId, inlineKey ->
                saveLastTarget(target)
                localLine.setLength(0)
                hideLocalSuggestions()
                connectActiveTab(target, pw, keyId, inlineKey)
            },
            onCopyPublicKey = { pub, name ->
                onCopyText(pub)
                Toast.makeText(this, "Copied public key ($name)", Toast.LENGTH_SHORT).show()
            },
            onToast = { msg -> Toast.makeText(this, msg, Toast.LENGTH_SHORT).show() },
            onError = { msg ->
                feedEmulator("\r\n[ssh] $msg\r\n")
                writeLocalPrompt(freshLine = false)
            }
        )
    }

    // --- TabEventCallback ---

    override fun onTabBytes(tab: TerminalTab, utf8Chunk: String) {
        feedEmulator(utf8Chunk, tab)
    }

    override fun onTabLocalCommandFinished(tab: TerminalTab) {
        if (!tab.sessionManager.isSshConnected) {
            writeLocalPrompt(freshLine = false, tab = tab)
        }
        runOnUiThread { if (!tab.isClosed) updateKeepAlive() }
    }

    override fun onTabSshStatusChanged(tab: TerminalTab, connectedSshLabel: String?, endMessage: String?) {
        runOnUiThread {
            if (tab.isClosed) return@runOnUiThread
            tab.sshLabel = connectedSshLabel
            tab.localLine.setLength(0)
            if (connectedSshLabel == null) {
                val message = if (endMessage != null) "$endMessage\r\n" else ""
                feedEmulator(RESET_AFTER_SSH + message, tab)
                writeLocalPrompt(freshLine = false, tab = tab)
            }
            refreshChrome()
            updateKeepAlive()
            if (connectedSshLabel != null && tab === activeTab) {
                hideLocalSuggestions()
                terminalView.resetScroll()
                scheduleRender()
                terminalView.focusAndShowKeyboard()
            }
        }
    }

    override fun onTabConfirmHostKey(tab: TerminalTab, message: String): Boolean =
        SshDialogs.confirmHostKeyBlocking(this, { tab.isClosed }, message)

    override fun onTabPromptSecret(tab: TerminalTab, title: String, prompt: String): String? =
        SshDialogs.promptSecretBlocking(this, { tab.isClosed }, title, prompt)

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (findBar.visibility == View.VISIBLE) {
            closeFindBar()
            return
        }
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        tabs.forEach { it.close() }
        tabs.clear()
        updateKeepAlive()
        super.onDestroy()
    }
}
