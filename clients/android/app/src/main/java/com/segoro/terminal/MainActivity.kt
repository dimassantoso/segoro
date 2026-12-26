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
import android.os.PowerManager
import android.provider.OpenableColumns
import android.provider.Settings
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import com.segoro.terminal.core.FrameParser
import com.segoro.terminal.core.NativeBridge
import com.segoro.terminal.core.SearchHit
import com.segoro.terminal.session.HostStore
import com.segoro.terminal.session.JumpHopConfig
import com.segoro.terminal.session.KeyStoreManager
import com.segoro.terminal.session.LocalForward
import com.segoro.terminal.session.NetworkMonitor
import com.segoro.terminal.session.SavedSnippet
import com.segoro.terminal.session.SessionRegistry
import com.segoro.terminal.session.SftpClient
import com.segoro.terminal.session.SftpEntry
import com.segoro.terminal.session.SnippetStore
import com.segoro.terminal.session.SshTarget
import com.segoro.terminal.session.TabEventCallback
import com.segoro.terminal.session.TabNames
import com.segoro.terminal.session.TerminalSessionManager
import com.segoro.terminal.session.TerminalTab
import com.segoro.terminal.session.TypedPassword
import com.segoro.terminal.ui.SftpDialog
import com.segoro.terminal.ui.SshConnectRequest
import com.segoro.terminal.ui.SshDialogs
import com.segoro.terminal.ui.TabDialogs
import com.segoro.terminal.ui.TerminalCanvasView
import com.segoro.terminal.ui.TerminalInputListener
import com.segoro.terminal.ui.TerminalTheme
import com.segoro.terminal.ui.WelcomeView
import org.json.JSONObject
import java.nio.charset.StandardCharsets
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Slim Android Activity coordinator attached to the process-level [SessionRegistry] so
 * backgrounding or Activity recreation never drops live SSH sessions.
 * Preserves `com.segoro.terminal.MainActivity` component identity for clean APK upgrades.
 */
class MainActivity : Activity(), TerminalInputListener, TabEventCallback {
    companion object {
        private const val PREFS_NAME = "segoro_prefs"
        private const val KEY_LAST_TARGET = "last_ssh_target"
        private const val KEY_LAST_PORT = "last_ssh_port"
        private const val KEY_FONT_SIZE_SP = "font_size_sp"
        private const val KEY_PROFILE_INDEX = "profile_index"
        private const val KEY_WELCOME_SEEN = "welcome_seen"
        private const val MAX_HISTORY = 100
        private const val MAX_AUTO_RECONNECT_ATTEMPTS = 3
        private val RECONNECT_DELAYS_MS = listOf(2_000L, 10_000L, 30_000L)
        private const val TAB_NAME_DELAY_MS = 400L

        private const val REQ_SFTP_DOWNLOAD = 101
        private const val REQ_SFTP_UPLOAD = 102

        private val PRIMARY_KEYS = listOf("ESC", "TAB", "CTRL", "^C", "←", "↓", "↑", "→", "...")
        private val EXTENDED_KEYS = listOf("|", "~", "/", "-", "_", "ALT", "^D", "^L", "...")
    }

    private val tabs: ArrayList<TerminalTab> get() = SessionRegistry.tabs
    private val commandHistory: ArrayList<String> get() = SessionRegistry.commandHistory
    @Volatile private lateinit var activeTab: TerminalTab

    private lateinit var hostStore: HostStore
    private lateinit var keyStore: KeyStoreManager
    private lateinit var snippetStore: SnippetStore
    private lateinit var networkMonitor: NetworkMonitor
    private var profileNames: List<String> = listOf("True Black")
    private var activeProfileIndex: Int = 0

    private val sessionManager: TerminalSessionManager get() = activeTab.sessionManager
    private val localLine: StringBuilder get() = activeTab.localLine
    private var ctrlArmed = false
    private var altArmed = false
    private var extendedKeyPage = false
    private val renderPending = AtomicBoolean(false)
    private val titlesPending = AtomicBoolean(false)

    private var searchHits: List<SearchHit> = emptyList()
    private var searchIndex: Int = -1

    // Pending SAF SFTP transfer state
    private var pendingSftpClient: SftpClient? = null
    private var pendingSftpEntry: SftpEntry? = null
    private var pendingSftpDir: String = "/"

    private lateinit var statusDot: View
    private lateinit var sessionTitle: TextView
    private lateinit var reconnectBtn: TextView
    private lateinit var sshBtn: TextView
    private lateinit var terminalView: TerminalCanvasView
    private lateinit var scrollbackBar: LinearLayout
    private lateinit var scrollbackLabel: TextView
    private lateinit var findBar: LinearLayout
    private lateinit var findInput: EditText
    private lateinit var findCountText: TextView
    private lateinit var safetyBar: TextView
    private lateinit var tabScroll: HorizontalScrollView
    private lateinit var tabRow: LinearLayout
    private lateinit var tabDivider: View
    private lateinit var suggestScroll: HorizontalScrollView
    private lateinit var suggestRow: LinearLayout
    private lateinit var keyBar: LinearLayout
    private var welcomeView: WelcomeView? = null
    private var launchOverlay: View? = null
    @Volatile private var onScreen = false
    private var ctrlKeyView: TextView? = null
    private var altKeyView: TextView? = null

    private fun dp(value: Int): Int = TerminalTheme.dp(this, value)
    private fun flatBox(fill: Int, radiusDp: Int, stroke: Int? = null): GradientDrawable =
        TerminalTheme.flatBox(this, fill, radiusDp, stroke)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        hostStore = HostStore(this)
        keyStore = KeyStoreManager(this)
        snippetStore = SnippetStore(this)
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

        // --- Compact 44dp Top Bar ---
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(TerminalTheme.BG_CHROME)
            minimumHeight = dp(44)
            setPadding(dp(12), dp(4), dp(8), dp(4))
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
            textSize = 13.5f
            isSingleLine = true
            ellipsize = TextUtils.TruncateAt.END
            minHeight = dp(36)
            gravity = Gravity.CENTER_VERTICAL
            setOnLongClickListener { showTabMenu(activeTab); true }
        }
        topBar.addView(sessionTitle, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        fun topBarButton(
            label: String,
            textColor: Int = TerminalTheme.TEXT_INK,
            fill: Int = TerminalTheme.BG_KEY,
            pressedFill: Int = TerminalTheme.BG_KEY_PRESSED,
            stroke: Int = TerminalTheme.LINE_CONTROL,
            mono: Boolean = false,
            minW: Int = 36,
            padH: Int = 10,
            description: String? = null,
            action: () -> Unit
        ): TextView = TextView(this).apply {
            text = label
            if (description != null) contentDescription = description
            setTextColor(textColor)
            typeface = if (mono) Typeface.MONOSPACE else Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            minHeight = dp(36)
            minWidth = dp(minW)
            isFocusable = true
            isClickable = true
            background = TerminalTheme.pressableBox(this@MainActivity, fill, pressedFill, 5, stroke)
            setPadding(dp(padH), dp(6), dp(padH), dp(6))
            setOnClickListener { action() }
        }

        reconnectBtn = topBarButton(
            label = "Retry",
            textColor = TerminalTheme.ACCENT,
            fill = TerminalTheme.ACCENT_SUBTLE_BG,
            pressedFill = TerminalTheme.ACCENT_SUBTLE_PRESSED,
            stroke = TerminalTheme.ACCENT,
            padH = 10
        ) { reconnectActiveTab() }.apply {
            visibility = View.GONE
        }
        topBar.addView(reconnectBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
        })

        val newTabBtn = topBarButton(
            label = "+",
            mono = true,
            minW = 36,
            padH = 10,
            description = "New tab"
        ) { openTab() }
        topBar.addView(newTabBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
        })

        val pasteBtn = topBarButton(
            label = "Paste",
            textColor = TerminalTheme.TEXT_SECONDARY,
            minW = 44,
            padH = 10
        ) { pasteFromClipboard() }
        topBar.addView(pasteBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
        })

        sshBtn = topBarButton(
            label = "SSH",
            textColor = TerminalTheme.TEXT_INK,
            minW = 44,
            padH = 10
        ) {
            if (sessionManager.isSshConnected) {
                sessionManager.disconnectSsh()
            } else {
                showSshDialog()
            }
        }
        topBar.addView(sshBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(8)
        })

        val menuBtn = topBarButton(
            label = "···",
            textColor = TerminalTheme.TEXT_SECONDARY,
            mono = true,
            minW = 36,
            padH = 8,
            description = "Terminal menu"
        ) { onLongPressMenu() }
        topBar.addView(menuBtn, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = dp(6)
        })

        root.addView(topBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        root.addView(View(this).apply { setBackgroundColor(TerminalTheme.LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))

        // --- Tab Strip (shown only with 2+ tabs) ---
        tabRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(2), dp(8), 0)
        }
        tabScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
            addView(tabRow)
        }
        root.addView(tabScroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        tabDivider = View(this).apply {
            setBackgroundColor(TerminalTheme.LINE_HAIR)
            visibility = View.GONE
        }
        root.addView(tabDivider, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))

        // --- Collapsible Find Bar ---
        findBar = buildFindBar()
        root.addView(findBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // --- Inline Scrollback Strip (never covers terminal output) ---
        scrollbackBar = buildScrollbackBar()
        root.addView(scrollbackBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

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
            setPadding(dp(6), dp(4), dp(6), dp(4))
        }
        rebuildKeyBar()
        root.addView(keyBar, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        setContentView(root)

        val coldStart = tabs.isEmpty()
        SessionRegistry.attachUi(this)
        if (!coldStart) {
            val idx = SessionRegistry.activeTabIndex.coerceIn(0, tabs.lastIndex)
            selectTab(tabs[idx])
        } else {
            openTab()
        }

        networkMonitor = NetworkMonitor(this) { retryDroppedTabs() }
        networkMonitor.start()
        updateKeepAlive()

        if (!prefs.getBoolean(KEY_WELCOME_SEEN, false)) {
            showWelcome()
        } else if (coldStart) {
            showColdLaunchScreen()
        } else {
            terminalView.post { terminalView.focusAndShowKeyboard() }
        }
    }

    override fun onStart() {
        super.onStart()
        onScreen = true
        SessionRegistry.setInBackground(false)
        // Nothing is drawn while hidden, so catch up now.
        scheduleRender()
        scheduleTitleRefresh()
        retryDroppedTabs()
    }

    override fun onStop() {
        onScreen = false
        SessionRegistry.setInBackground(true)
        super.onStop()
    }

    // --- Cold-Start Launch Screen & First-Run Welcome ---

    private fun showColdLaunchScreen() {
        terminalView.isFocusable = false
        terminalView.isFocusableInTouchMode = false
        val overlay = FrameLayout(this).apply {
            setBackgroundColor(TerminalTheme.BG_GROUND)
            isClickable = true
            fitsSystemWindows = true
            addView(
                ImageView(this@MainActivity).apply {
                    setImageResource(R.drawable.logo)
                    contentDescription = "Segoro"
                    scaleType = ImageView.ScaleType.FIT_CENTER
                },
                FrameLayout.LayoutParams(dp(200), dp(47), Gravity.CENTER)
            )
            setOnClickListener { dismissColdLaunchScreen() }
        }
        launchOverlay = overlay
        addContentView(overlay, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        overlay.postDelayed({ dismissColdLaunchScreen() }, 550L)
    }

    private fun dismissColdLaunchScreen() {
        val overlay = launchOverlay ?: return
        launchOverlay = null
        (overlay.parent as? ViewGroup)?.removeView(overlay)
        terminalView.isFocusable = true
        terminalView.isFocusableInTouchMode = true
        if (welcomeView == null && !isFinishing && !isDestroyed) {
            terminalView.post { terminalView.focusAndShowKeyboard() }
        }
    }

    private fun showWelcome() {
        dismissColdLaunchScreen()
        terminalView.isFocusable = false
        terminalView.isFocusableInTouchMode = false
        val view = WelcomeView(
            context = this,
            onConnect = {
                closeWelcome()
                showSshDialog()
            },
            onOpenTerminal = { closeWelcome() }
        )
        welcomeView = view
        addContentView(view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun closeWelcome() {
        val view = welcomeView ?: return
        welcomeView = null
        (view.parent as? ViewGroup)?.removeView(view)
        getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit().putBoolean(KEY_WELCOME_SEEN, true).apply()
        terminalView.isFocusable = true
        terminalView.isFocusableInTouchMode = true
        terminalView.post { terminalView.focusAndShowKeyboard() }
    }

    // --- Inline Scrollback Strip ---

    private fun buildScrollbackBar(): LinearLayout {
        val wrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(4), dp(8), dp(4))
        }
        scrollbackLabel = TextView(this).apply {
            text = "Scrollback"
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        row.addView(scrollbackLabel, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        val jumpBtn = TextView(this).apply {
            text = "Jump to live"
            setTextColor(TerminalTheme.ACCENT)
            typeface = Typeface.SANS_SERIF
            textSize = 12f
            gravity = Gravity.CENTER
            minHeight = dp(34)
            isFocusable = true
            isClickable = true
            background = TerminalTheme.pressableBox(
                this@MainActivity,
                TerminalTheme.ACCENT_SUBTLE_BG,
                TerminalTheme.ACCENT_SUBTLE_PRESSED,
                4,
                TerminalTheme.ACCENT
            )
            setPadding(dp(10), dp(5), dp(10), dp(5))
            setOnClickListener { terminalView.resetScroll() }
        }
        row.addView(jumpBtn)
        wrap.addView(row, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        wrap.addView(View(this).apply { setBackgroundColor(TerminalTheme.LINE_HAIR) }, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))
        return wrap
    }

    private fun updateScrollbackBar(scrollBack: Int) {
        if (scrollBack > 0) {
            val noun = if (scrollBack == 1) "line" else "lines"
            scrollbackLabel.text = "Scrollback -$scrollBack $noun"
            scrollbackBar.visibility = View.VISIBLE
        } else {
            scrollbackBar.visibility = View.GONE
        }
    }

    // --- Find Bar ---

    private fun buildFindBar(): LinearLayout {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setBackgroundColor(TerminalTheme.BG_CHROME)
            setPadding(dp(10), dp(5), dp(10), dp(5))
        }

        findInput = TerminalTheme.styleInput(
            this,
            EditText(this).apply {
                hint = "Find in scrollback"
                isSingleLine = true
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                    override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                    override fun afterTextChanged(s: Editable?) {
                        runFindQuery(s?.toString().orEmpty())
                    }
                })
            }
        ).apply {
            textSize = 12.5f
            minHeight = dp(38)
            setPadding(dp(10), dp(6), dp(10), dp(6))
        }
        bar.addView(findInput, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        findCountText = TextView(this).apply {
            text = "0/0"
            setTextColor(TerminalTheme.TEXT_META)
            typeface = Typeface.MONOSPACE
            textSize = 11.5f
            setPadding(dp(8), 0, dp(8), 0)
        }
        bar.addView(findCountText)

        fun navBtn(label: String, description: String, action: () -> Unit): TextView = TextView(this).apply {
            text = label
            contentDescription = description
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(TerminalTheme.TEXT_INK)
            gravity = Gravity.CENTER
            minHeight = dp(38)
            minWidth = dp(38)
            isFocusable = true
            isClickable = true
            background = TerminalTheme.pressableBox(
                this@MainActivity,
                TerminalTheme.BG_KEY,
                TerminalTheme.BG_KEY_PRESSED,
                5,
                TerminalTheme.LINE_CONTROL
            )
            setPadding(dp(10), dp(6), dp(10), dp(6))
            setOnClickListener { action() }
        }

        bar.addView(navBtn("Prev", "Previous match") { stepSearchMatch(1) }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(5)
        })
        bar.addView(navBtn("Next", "Next match") { stepSearchMatch(-1) }, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginEnd = dp(5)
        })
        bar.addView(navBtn("×", "Close find bar") { closeFindBar() })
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

    private fun openTab(after: TerminalTab? = null) {
        val tab = SessionRegistry.createTab(
            filesDir, terminalView.currentCols(), terminalView.currentRows(), activeProfileIndex, after
        )
        if (after != null) tab.sessionManager.localDir = after.sessionManager.localDir
        writeLocalPrompt(freshLine = false, tab = tab)
        tab.sessionManager.startLocalShell()
        selectTab(tab)
    }

    /** Opens the same host, or the same local directory, in a new tab next to [source]. */
    private fun duplicateTab(source: TerminalTab) {
        if (source.isClosed) return
        openTab(after = source)
        val target = source.lastSshTarget ?: return
        // A local port can only be bound once, so a live source tab keeps its forwards.
        val keepsForwards = source.sessionManager.isSshActive && source.lastLocalForwards.isNotEmpty()
        if (keepsForwards) feedEmulator("\r\n[ssh] Port forwards stay with the original tab.\r\n")
        connectWithRequest(
            SshConnectRequest(
                target = target,
                password = null,
                keyId = source.lastKeyId,
                inlineKey = null,
                jumpHostId = source.lastJumpHostId,
                localForwards = if (keepsForwards) emptyList() else source.lastLocalForwards,
                autoReconnect = source.lastAutoReconnect
            )
        )
    }

    private fun renameTab(tab: TerminalTab) {
        TabDialogs.showRename(this, tab.customName, tab.autoName) { typed ->
            tab.customName = TabNames.custom(typed)
            refreshChrome()
        }
    }

    private fun showTabMenu(tab: TerminalTab) {
        TabDialogs.showMenu(
            activity = this,
            name = tab.name,
            canClose = tabs.size > 1,
            onRename = { renameTab(tab) },
            onDuplicate = { duplicateTab(tab) },
            onClose = { closeTab(tab) }
        )
    }

    /** Picks up titles set by programs in tabs that are not on screen. */
    private fun scheduleTitleRefresh() {
        if (!onScreen || !titlesPending.compareAndSet(false, true)) return
        terminalView.postDelayed({
            titlesPending.set(false)
            var changed = false
            for (tab in tabs) {
                if (tab === activeTab || tab.sshLabel == null) continue
                val title = FrameParser.parseTitle(tab.renderFrame(0))
                if (title != tab.remoteTitle) {
                    tab.remoteTitle = title
                    changed = true
                }
            }
            if (changed) refreshChrome()
        }, TAB_NAME_DELAY_MS)
    }

    private fun selectTab(tab: TerminalTab) {
        activeTab = tab
        SessionRegistry.activeTabIndex = tabs.indexOf(tab).coerceAtLeast(0)
        terminalView.syncBellBaseline(tab.lastBellCount)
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
        SessionRegistry.closeTab(tab)
        updateKeepAlive()
        if (tab === activeTab) {
            selectTab(tabs[idx.coerceAtMost(tabs.size - 1)])
        } else {
            refreshChrome()
        }
    }

    private fun refreshChrome() {
        val sshLabel = activeTab.sshLabel
        (statusDot.background as? GradientDrawable)?.setColor(
            if (sshLabel != null) TerminalTheme.STATUS_LIVE else TerminalTheme.STATUS_IDLE
        )
        val displayTitle = activeTab.customName ?: when {
            sshLabel != null && !activeTab.remoteTitle.isNullOrBlank() && activeTab.remoteTitle != "zsh" ->
                activeTab.remoteTitle!!
            sshLabel != null -> sshLabel
            else -> "segoro ~"
        }
        sessionTitle.text = displayTitle
        val connected = sshLabel != null
        sshBtn.text = if (connected) "Disconnect" else "SSH"
        sshBtn.setTextColor(if (connected) TerminalTheme.DANGER_INK else TerminalTheme.TEXT_INK)
        sshBtn.background = if (connected) {
            TerminalTheme.pressableBox(
                this,
                TerminalTheme.DANGER_BG,
                TerminalTheme.DANGER_PRESSED,
                5,
                TerminalTheme.DANGER_LINE
            )
        } else {
            TerminalTheme.pressableBox(
                this,
                TerminalTheme.BG_KEY,
                TerminalTheme.BG_KEY_PRESSED,
                5,
                TerminalTheme.LINE_CONTROL
            )
        }

        val canReconnect = sshLabel == null && !activeTab.sessionManager.isSshActive && activeTab.lastSshTarget != null
        reconnectBtn.visibility = if (canReconnect) View.VISIBLE else View.GONE

        tabRow.removeAllViews()
        val showTabs = tabs.size > 1
        tabScroll.visibility = if (showTabs) View.VISIBLE else View.GONE
        tabDivider.visibility = if (showTabs) View.VISIBLE else View.GONE
        if (!showTabs) return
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
        val name = tab.name
        val chip = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(36)
            background = TerminalTheme.tabBox(this@MainActivity, active)
        }

        val labelArea = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            isFocusable = true
            isClickable = true
            setPadding(dp(10), dp(7), dp(if (active) 4 else 10), dp(7))
            setOnClickListener { if (tab !== activeTab) selectTab(tab) }
            setOnLongClickListener { showTabMenu(tab); true }
        }

        val dot = View(this).apply {
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(if (tab.sshLabel != null) TerminalTheme.STATUS_LIVE else TerminalTheme.STATUS_IDLE)
            }
        }
        labelArea.addView(dot, LinearLayout.LayoutParams(dp(6), dp(6)).apply {
            marginEnd = dp(6)
        })

        labelArea.addView(TextView(this).apply {
            text = "$number ${TabNames.chip(name)}"
            contentDescription = "Tab $number, $name"
            isSelected = active
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(if (active) TerminalTheme.TEXT_INK else TerminalTheme.TEXT_SECONDARY)
        })
        chip.addView(labelArea)

        if (active) {
            chip.addView(TextView(this).apply {
                text = "×"
                contentDescription = "Close tab $number"
                textSize = 14f
                typeface = Typeface.MONOSPACE
                setTextColor(TerminalTheme.TEXT_META)
                gravity = Gravity.CENTER
                minWidth = dp(34)
                minHeight = dp(34)
                isFocusable = true
                isClickable = true
                setPadding(dp(8), 0, dp(10), 0)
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
        if (!onScreen || !renderPending.compareAndSet(false, true)) return
        // At most once per display frame, however fast output arrives.
        terminalView.postOnAnimation {
            renderPending.set(false)
            activeTab.takeClipboard()?.let { oscText ->
                onCopyText(oscText)
                Toast.makeText(this, "Copied from remote (OSC 52)", Toast.LENGTH_SHORT).show()
            }
            val encoded = activeTab.renderFrame(terminalView.currentScrollBack())
            if (encoded.isNotEmpty()) {
                terminalView.updateFrame(encoded)
                terminalView.currentFrame()?.let { f ->
                    activeTab.lastBellCount = f.bellCount
                    if (activeTab.sshLabel != null && f.title != activeTab.remoteTitle) {
                        activeTab.remoteTitle = f.title
                        refreshChrome()
                    }
                }
            }
        }
    }

    // --- Keybar & Sticky CTRL / ALT ---

    private fun keyBox(armed: Boolean) = if (armed) {
        TerminalTheme.pressableBox(
            this,
            TerminalTheme.ACCENT_SUBTLE_BG,
            TerminalTheme.ACCENT_SUBTLE_PRESSED,
            5,
            TerminalTheme.ACCENT
        )
    } else {
        TerminalTheme.pressableBox(
            this,
            TerminalTheme.BG_KEY,
            TerminalTheme.BG_KEY_PRESSED,
            5,
            TerminalTheme.LINE_HAIR
        )
    }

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
                minHeight = dp(40)
                isFocusable = true
                isClickable = true
                background = keyBox(isArmed)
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
                v.background = keyBox(armed)
            }
        }
    }

    private fun setAltArmed(armed: Boolean) {
        altArmed = armed
        runOnUiThread {
            altKeyView?.let { v ->
                v.setTextColor(if (armed) TerminalTheme.ACCENT else TerminalTheme.TEXT_INK)
                v.background = keyBox(armed)
            }
        }
    }

    private fun arrowSeq(dir: Char): String {
        val decckm = terminalView.currentFrame()?.appCursorKeys == true
        return if (decckm) "\u001BO$dir" else "\u001B[$dir"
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
            "←" -> onSpecialKey(arrowSeq('D'))
            "↓" -> onSpecialKey(arrowSeq('B'))
            "↑" -> onSpecialKey(arrowSeq('A'))
            "→" -> onSpecialKey(arrowSeq('C'))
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
                connectWithRequest(
                    SshConnectRequest(target, null, null, null, null, emptyList(), true)
                )
            }.onFailure { err ->
                feedEmulator("${err.message}\r\n")
                writeLocalPrompt(freshLine = false)
            }
            return
        }

        sessionManager.executeLocalLine(cmd)
        // Quick commands finish before this runs, so the tab name does not flicker.
        terminalView.postDelayed({ refreshChrome() }, TAB_NAME_DELAY_MS)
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
            "\u001B[A", "\u001BOA" -> stepHistory(-1)
            "\u001B[B", "\u001BOB" -> stepHistory(1)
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
                refreshChrome()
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
        updateScrollbackBar(scrollBack)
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
        val pm = getSystemService(PowerManager::class.java)
        val batteryUnrestricted = pm?.isIgnoringBatteryOptimizations(packageName) == true
        val items = ArrayList<String>().apply {
            add("Paste")
            add("Copy visible text")
            add("Rename tab")
            add("Duplicate tab")
            add("Snippets")
            if (sessionManager.isSshConnected) add("SFTP Files")
            add("Find in scrollback")
            add("Theme: $currentTheme")
            add("SSH Keys")
            add("Import ~/.ssh/config")
            add(if (batteryUnrestricted) "Background keep-alive: Unrestricted" else "Enable unrestricted background")
            add("Larger text")
            add("Smaller text")
            add("Clear screen")
            add("Welcome guide")
        }
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setItems(items.toTypedArray()) { _, which ->
                when (items[which]) {
                    "Paste" -> pasteFromClipboard()
                    "Copy visible text" -> onCopyText(activeTab.visibleText())
                    "Rename tab" -> renameTab(activeTab)
                    "Duplicate tab" -> duplicateTab(activeTab)
                    "Snippets" -> SshDialogs.showSnippetsDialog(
                        activity = this,
                        snippetStore = snippetStore,
                        onRunSnippet = { runSnippet(it) },
                        onToast = { Toast.makeText(this, it, Toast.LENGTH_SHORT).show() }
                    )
                    "SFTP Files" -> openSftpBrowser()
                    "Find in scrollback" -> openFindBar()
                    "Theme: $currentTheme" -> showThemePicker()
                    "SSH Keys" -> SshDialogs.showKeyManagerDialog(
                        activity = this,
                        keyStore = keyStore,
                        hostStore = hostStore,
                        onCopyPublicKey = { pub, name ->
                            onCopyText(pub)
                            Toast.makeText(this, "Copied public key ($name)", Toast.LENGTH_SHORT).show()
                        },
                        onToast = { msg -> Toast.makeText(this, msg, Toast.LENGTH_SHORT).show() }
                    )
                    "Import ~/.ssh/config" -> SshDialogs.showImportConfigDialog(
                        activity = this,
                        hostStore = hostStore,
                        onToast = { Toast.makeText(this, it, Toast.LENGTH_SHORT).show() }
                    )
                    "Background keep-alive: Unrestricted",
                    "Enable unrestricted background" -> openBatterySettings()
                    "Larger text" -> terminalView.adjustFontSize(1.5f)
                    "Smaller text" -> terminalView.adjustFontSize(-1.5f)
                    "Clear screen" -> {
                        clearScreen()
                        if (!sessionManager.isSshConnected) {
                            writeLocalPrompt(freshLine = false)
                        }
                    }
                    "Welcome guide" -> showWelcome()
                }
            }
            .show()
            .also { TerminalTheme.styleDialog(this, it) }
    }

    private fun openBatterySettings() {
        val intent = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
        runCatching { startActivity(intent) }.onFailure {
            Toast.makeText(this, "Open Settings > Apps > Segoro > Battery > Unrestricted", Toast.LENGTH_LONG).show()
        }
    }

    private fun runSnippet(snippet: SavedSnippet) {
        terminalView.resetScroll()
        if (sessionManager.isSshConnected) {
            val suffix = if (snippet.sendEnter) "\r" else ""
            sessionManager.sendRawToSsh((snippet.command + suffix).toByteArray(StandardCharsets.UTF_8))
        } else {
            localLine.setLength(0)
            localLine.append(snippet.command)
            redrawLocalLine()
            if (snippet.sendEnter) onEnter()
        }
    }

    private fun openSftpBrowser() {
        Thread {
            val ch = sessionManager.openSftpChannel()
            runOnUiThread {
                if (ch == null) {
                    Toast.makeText(this, "Could not open SFTP channel", Toast.LENGTH_SHORT).show()
                    return@runOnUiThread
                }
                val client = SftpClient(ch)
                SftpDialog.show(
                    activity = this,
                    client = client,
                    onRequestDownload = { entry, c, dir ->
                        pendingSftpClient = c
                        pendingSftpEntry = entry
                        pendingSftpDir = dir
                        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = "application/octet-stream"
                            putExtra(Intent.EXTRA_TITLE, entry.name)
                        }
                        @Suppress("DEPRECATION")
                        startActivityForResult(intent, REQ_SFTP_DOWNLOAD)
                    },
                    onRequestUpload = { dir, c ->
                        pendingSftpClient = c
                        pendingSftpDir = dir
                        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = "*/*"
                        }
                        @Suppress("DEPRECATION")
                        startActivityForResult(intent, REQ_SFTP_UPLOAD)
                    },
                    onToast = { Toast.makeText(this, it, Toast.LENGTH_SHORT).show() }
                )
            }
        }.start()
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri: Uri? = data?.data
        val client = pendingSftpClient
        val dir = pendingSftpDir

        if (requestCode == REQ_SFTP_DOWNLOAD && client != null) {
            val entry = pendingSftpEntry
            pendingSftpClient = null
            pendingSftpEntry = null
            if (resultCode == RESULT_OK && uri != null && entry != null) {
                val out = runCatching { contentResolver.openOutputStream(uri) }.getOrNull()
                if (out != null) {
                    client.downloadToStream(entry.fullPath, out) { res ->
                        runOnUiThread {
                            res.onSuccess {
                                Toast.makeText(this, "Downloaded ${entry.name}", Toast.LENGTH_SHORT).show()
                            }.onFailure { err ->
                                Toast.makeText(this, "Download failed: ${err.message}", Toast.LENGTH_SHORT).show()
                            }
                            reopenSftp(client, dir)
                        }
                    }
                    return
                }
            }
            reopenSftp(client, dir)
        } else if (requestCode == REQ_SFTP_UPLOAD && client != null) {
            pendingSftpClient = null
            if (resultCode == RESULT_OK && uri != null) {
                val name = resolveDisplayName(uri) ?: "upload.bin"
                val safeName = name.replace("/", "_").replace("..", "_")
                val remotePath = if (dir.endsWith("/")) "$dir$safeName" else "$dir/$safeName"
                val input = runCatching { contentResolver.openInputStream(uri) }.getOrNull()
                if (input != null) {
                    client.uploadFromStream(input, remotePath) { res ->
                        runOnUiThread {
                            res.onSuccess {
                                Toast.makeText(this, "Uploaded $safeName", Toast.LENGTH_SHORT).show()
                            }.onFailure { err ->
                                Toast.makeText(this, "Upload failed: ${err.message}", Toast.LENGTH_SHORT).show()
                            }
                            reopenSftp(client, dir)
                        }
                    }
                    return
                }
            }
            reopenSftp(client, dir)
        }
    }

    private fun reopenSftp(client: SftpClient, dir: String) {
        SftpDialog.show(
            activity = this,
            client = client,
            startPath = dir,
            onRequestDownload = { entry, c, cur ->
                pendingSftpClient = c
                pendingSftpEntry = entry
                pendingSftpDir = cur
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_TITLE, entry.name)
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_SFTP_DOWNLOAD)
            },
            onRequestUpload = { cur, c ->
                pendingSftpClient = c
                pendingSftpDir = cur
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_SFTP_UPLOAD)
            },
            onToast = { Toast.makeText(this, it, Toast.LENGTH_SHORT).show() }
        )
    }

    private fun resolveDisplayName(uri: Uri): String? {
        return runCatching {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull()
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
            .also { TerminalTheme.styleDialog(this, it) }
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
            val formatted = activeTab.formatPaste(text)
            sessionManager.sendRawToSsh(formatted.toByteArray(StandardCharsets.UTF_8))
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

    // --- SSH Quick Connect, Saved Hosts, Jump Host, Biometric Gate & Auto-Reconnect ---

    private fun saveLastTarget(target: SshTarget) {
        getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_TARGET, "${target.user}@${target.host}")
            .putInt(KEY_LAST_PORT, target.port)
            .apply()
    }

    private fun connectWithRequest(req: SshConnectRequest) {
        val keyMeta = req.keyId?.let { keyStore.findMeta(it) }
        val jumpHost = req.jumpHostId?.let { hostStore.findById(it) }
        val jumpKeyMeta = jumpHost?.keyId?.let { keyStore.findMeta(it) }

        val needsBio = (keyMeta?.requireBiometric == true) || (jumpKeyMeta?.requireBiometric == true)
        if (needsBio) {
            KeyStoreManager.authenticateBiometric(
                activity = this,
                title = "Unlock SSH Key",
                subtitle = "Authenticate to connect to ${req.target.display()}",
                onSuccess = { launchConnect(req, jumpHost) },
                onError = { msg ->
                    feedEmulator("\r\n[ssh] $msg\r\n")
                    writeLocalPrompt(freshLine = false)
                }
            )
        } else {
            launchConnect(req, jumpHost)
        }
    }

    private fun launchConnect(req: SshConnectRequest, jumpHost: com.segoro.terminal.session.SavedHost?) {
        activeTab.typedPasswords.clear()
        if (activeTab.lastSshTarget != req.target) activeTab.sessionManager.forgetDrop()
        if (req.password != null) {
            activeTab.typedPasswords[req.target] = TypedPassword(req.password, req.savePassword)
        }
        activeTab.lastSshTarget = req.target
        activeTab.savedHostLabel = hostStore.findByTarget(req.target)?.label
        activeTab.lastKeyId = req.keyId
        activeTab.lastJumpHostId = req.jumpHostId
        activeTab.lastLocalForwards = req.localForwards
        activeTab.lastAutoReconnect = req.autoReconnect

        val decryptedKey = req.keyId?.let { keyStore.decryptKeyBytes(it) }
        if (req.keyId != null && decryptedKey == null) {
            feedEmulator("\r\n[ssh] Stored key could not be decrypted; falling back to password.\r\n")
        }

        val jumpHop = jumpHost?.let { jh ->
            val jumpKey = jh.keyId?.let { keyStore.decryptKeyBytes(it) }
            JumpHopConfig(jh.toTarget(), privateKeyBytes = jumpKey, password = hostStore.passwords.load(jh.toTarget()))
        }

        sessionManager.connectSsh(
            target = req.target,
            initialPassword = req.password ?: hostStore.passwords.load(req.target),
            privateKeyPem = if (decryptedKey == null) req.inlineKey else null,
            privateKeyBytes = decryptedKey,
            jumpHop = jumpHop,
            localForwards = req.localForwards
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
        connectWithRequest(
            SshConnectRequest(
                target = target,
                password = null,
                keyId = activeTab.lastKeyId,
                inlineKey = null,
                jumpHostId = activeTab.lastJumpHostId,
                localForwards = activeTab.lastLocalForwards,
                autoReconnect = activeTab.lastAutoReconnect
            )
        )
    }

    /** The network or the screen came back, so earlier failed attempts no longer count. */
    private fun retryDroppedTabs() {
        for (tab in tabs) tab.reconnectAttempts = 0
        reconnectDroppedTabs()
    }

    /** Reconnects tabs whose connection broke, if that needs no answer from the user. */
    private fun reconnectDroppedTabs() {
        for (tab in ArrayList(tabs)) reconnectDropped(tab)
        updateKeepAlive()
    }

    private fun reconnectDropped(tab: TerminalTab) {
        if (tab.isClosed || tab.sessionManager.isSshActive || !tab.sessionManager.wasDropped) return
        if (!tab.lastAutoReconnect || tab.reconnectAttempts >= MAX_AUTO_RECONNECT_ATTEMPTS) return
        val target = tab.lastSshTarget ?: return
        val jumpHost = tab.lastJumpHostId?.let { hostStore.findById(it) }
        val keyIds = listOfNotNull(tab.lastKeyId, jumpHost?.keyId)
        if (keyIds.any { keyStore.findMeta(it)?.requireBiometric != false }) return
        val password = hostStore.passwords.load(target)
        val key = tab.lastKeyId?.let { keyStore.decryptKeyBytes(it) }
        if (key == null && password == null) return

        tab.reconnectAttempts += 1
        tab.sessionManager.connectSsh(
            target = target,
            initialPassword = password,
            privateKeyBytes = key,
            jumpHop = jumpHost?.let { jh ->
                JumpHopConfig(
                    jh.toTarget(),
                    privateKeyBytes = jh.keyId?.let { keyStore.decryptKeyBytes(it) },
                    password = hostStore.passwords.load(jh.toTarget())
                )
            },
            localForwards = tab.lastLocalForwards
        )
    }

    private fun scheduleReconnect(tab: TerminalTab) {
        if (!tab.sessionManager.wasDropped) return
        val delay = RECONNECT_DELAYS_MS.getOrNull(tab.reconnectAttempts) ?: return
        terminalView.postDelayed({
            reconnectDropped(tab)
            updateKeepAlive()
        }, delay)
    }

    private fun updateKeepAlive() {
        SshKeepAliveService.update(this, SessionRegistry.activeSshCount())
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
            onConnect = { req ->
                saveLastTarget(req.target)
                localLine.setLength(0)
                hideLocalSuggestions()
                connectWithRequest(req)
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

    // --- TabEventCallback (bytes already fed by SessionRegistry) ---

    override fun onTabBytes(tab: TerminalTab, utf8Chunk: String) {
        if (::activeTab.isInitialized && tab === activeTab) {
            scheduleRender()
        } else if (tab.sshLabel != null && utf8Chunk.contains("\u001B]")) {
            scheduleTitleRefresh()
        }
    }

    override fun onTabLocalCommandFinished(tab: TerminalTab) {
        runOnUiThread {
            tab.typedPasswords.clear()
            if (!tab.isClosed) {
                if (::activeTab.isInitialized && tab === activeTab) scheduleRender()
                refreshChrome()
                updateKeepAlive()
                scheduleReconnect(tab)
            }
        }
    }

    override fun onTabSshStatusChanged(tab: TerminalTab, connectedSshLabel: String?, endMessage: String?) {
        runOnUiThread {
            if (tab.isClosed) return@runOnUiThread
            if (connectedSshLabel != null) {
                tab.reconnectAttempts = 0
                keepAcceptedPasswords(tab)
            } else {
                scheduleReconnect(tab)
            }
            refreshChrome()
            updateKeepAlive()
            if (::activeTab.isInitialized && tab === activeTab) {
                if (connectedSshLabel != null) {
                    hideLocalSuggestions()
                    terminalView.resetScroll()
                    terminalView.focusAndShowKeyboard()
                }
                scheduleRender()
            }
        }
    }

    /** The server let us in, so apply the "Save password" choice for each password typed. */
    private fun keepAcceptedPasswords(tab: TerminalTab) {
        for ((target, typed) in tab.typedPasswords) {
            if (!typed.save) {
                hostStore.passwords.delete(target)
                continue
            }
            // Passwords live with a saved host, which is where they can be seen and removed.
            if (hostStore.findByTarget(target) == null) {
                hostStore.upsert(
                    label = "",
                    user = target.user,
                    host = target.host,
                    port = target.port,
                    keyId = tab.lastKeyId,
                    jumpHostId = tab.lastJumpHostId,
                    localForwards = tab.lastLocalForwards,
                    autoReconnect = tab.lastAutoReconnect
                )
            }
            if (hostStore.findByTarget(target) == null || !hostStore.passwords.save(target, typed.value)) {
                Toast.makeText(this, "Could not save the password", Toast.LENGTH_SHORT).show()
            }
        }
        tab.typedPasswords.clear()
    }

    override fun onTabPromptPassword(tab: TerminalTab, target: SshTarget): String? {
        val hadSaved = hostStore.passwords.has(target)
        val question = "Password for ${target.display()}"
        val message = if (hadSaved) "The saved password did not work.\n$question" else question
        val typed = SshDialogs.promptPasswordBlocking(
            this, { tab.isClosed || isFinishing || isDestroyed }, message, saveChecked = hadSaved
        ) ?: return null
        runOnUiThread { tab.typedPasswords[target] = typed }
        return typed.value
    }

    override fun onTabConfirmHostKey(tab: TerminalTab, message: String): Boolean =
        SshDialogs.confirmHostKeyBlocking(this, { tab.isClosed || isFinishing || isDestroyed }, message)

    override fun onTabPromptSecret(tab: TerminalTab, title: String, prompt: String): String? =
        SshDialogs.promptSecretBlocking(this, { tab.isClosed || isFinishing || isDestroyed }, title, prompt)

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (welcomeView != null) {
            closeWelcome()
            return
        }
        if (findBar.visibility == View.VISIBLE) {
            closeFindBar()
            return
        }
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        networkMonitor.stop()
        SessionRegistry.detachUi(this)
        // Keep live SSH sessions & scrollback alive in SessionRegistry when backgrounded or recreated.
        if (isFinishing && SessionRegistry.activeSshCount() == 0) {
            SessionRegistry.closeAllTabs()
            updateKeepAlive()
        }
        super.onDestroy()
    }
}
