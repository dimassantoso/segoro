import SwiftUI
import UIKit

/// Owns open tabs, shared command history, saved hosts, Keychain keys, snippets,
/// background grace task management, and network-recovery auto-reconnect.
struct TerminalScreenView: View {
    @Environment(\.scenePhase) private var scenePhase

    @AppStorage("segoro_font_size") private var fontSize: Double = 13.0
    @AppStorage("segoro_profile_index") private var profileIndex: Int = 0
    @AppStorage("segoro_last_target") private var lastTarget: String = ""
    @AppStorage("segoro_last_port") private var lastPort: Int = 22
    @AppStorage("segoro_welcome_seen") private var welcomeSeen: Bool = false
    @State private var openSshOnStart: Bool = false
    @State private var connectAfterWelcome: Bool = false
    @State private var showColdLaunch: Bool = false
    @State private var showWelcomeManual: Bool = false

    @StateObject private var hostStore = HostStore()
    @StateObject private var keyManager = KeychainKeyManager()
    @StateObject private var snippetStore = SnippetStore()
    @StateObject private var networkMonitor = NetworkMonitor()

    @State private var tabs: [TerminalTab] = []
    @State private var activeID: UUID = UUID()
    @State private var history: [String] = []
    @State private var profileNames: [String] = ["True Black"]
    @State private var bgTaskID: UIBackgroundTaskIdentifier = .invalid

    var body: some View {
        ZStack {
            if let tab = tabs.first(where: { $0.id == activeID }) {
                TerminalTabView(
                    tab: tab,
                    tabs: tabs,
                    hostStore: hostStore,
                    keyManager: keyManager,
                    snippetStore: snippetStore,
                    profileNames: profileNames,
                    profileIndex: $profileIndex,
                    fontSize: $fontSize,
                    lastTarget: $lastTarget,
                    lastPort: $lastPort,
                    history: $history,
                    showSshSheet: $openSshOnStart,
                    onNewTab: openTab,
                    onSelectTab: { activeID = $0 },
                    onCloseTab: closeTab,
                    onDuplicateTab: duplicateTab,
                    onApplyProfile: applyProfile,
                    onShowWelcome: { showWelcomeManual = true }
                )
            } else {
                Color.black.ignoresSafeArea()
            }

            if showColdLaunch {
                Color.black
                    .ignoresSafeArea()
                    .overlay(
                        Image("Logo")
                            .resizable()
                            .scaledToFit()
                            .frame(width: 200)
                            .accessibilityLabel("Segoro")
                    )
                    .contentShape(Rectangle())
                    .onTapGesture {
                        showColdLaunch = false
                    }
            }
        }
        .fullScreenCover(isPresented: Binding(get: { !welcomeSeen || showWelcomeManual }, set: { presented in
            if !presented {
                welcomeSeen = true
                showWelcomeManual = false
            }
        }), onDismiss: {
            if connectAfterWelcome {
                connectAfterWelcome = false
                openSshOnStart = true
            }
        }) {
            WelcomeView(
                onConnect: {
                    connectAfterWelcome = true
                    welcomeSeen = true
                    showWelcomeManual = false
                },
                onOpenTerminal: {
                    welcomeSeen = true
                    showWelcomeManual = false
                }
            )
            .preferredColorScheme(.dark)
        }
        .onAppear {
            profileNames = SegoroCoreBridge.profileNames()
            if profileIndex >= profileNames.count { profileIndex = 0 }
            let isColdStart = tabs.isEmpty
            if isColdStart {
                let first = TerminalTab(profileIndex: profileIndex)
                tabs = [first]
                activeID = first.id
                if welcomeSeen {
                    showColdLaunch = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.55) {
                        showColdLaunch = false
                    }
                }
            }
            networkMonitor.onNetworkRestored = {
                autoReconnectEligibleTabs()
            }
            networkMonitor.start()
        }
        .onDisappear {
            networkMonitor.stop()
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .background {
                beginSshBackgroundGraceIfNeeded()
            } else if phase == .active {
                endBackgroundGrace()
                autoReconnectEligibleTabs()
            }
        }
    }

    private func beginSshBackgroundGraceIfNeeded() {
        guard tabs.contains(where: { $0.isSshConnected || $0.isConnecting }) else { return }
        guard bgTaskID == .invalid else { return }
        bgTaskID = UIApplication.shared.beginBackgroundTask(withName: "segoro-ssh") {
            endBackgroundGrace()
        }
    }

    private func endBackgroundGrace() {
        if bgTaskID != .invalid {
            UIApplication.shared.endBackgroundTask(bgTaskID)
            bgTaskID = .invalid
        }
    }

    private func autoReconnectEligibleTabs() {
        for tab in tabs {
            guard !tab.isSshConnected && !tab.isConnecting,
                  tab.lastAutoReconnect,
                  !tab.endedByUser,
                  !tab.loginRefused,
                  tab.reconnectAttempts < 3,
                  let target = tab.lastSshTarget else {
                continue
            }
            if let keyId = tab.lastKeyId, keyManager.findMeta(id: keyId)?.requireBiometric != false { continue }
            let privKey = tab.lastKeyId.flatMap { keyManager.loadPrivateKey(id: $0) }
            let password = PasswordStore.load(target)
            guard privKey != nil || password != nil else { continue }
            var jumpHop: JumpHopConfig? = nil
            if let jId = tab.lastJumpHostId, let jHost = hostStore.findById(jId) {
                if let jKeyId = jHost.keyId, let jMeta = keyManager.findMeta(id: jKeyId), jMeta.requireBiometric {
                    continue
                }
                let jKey = jHost.keyId.flatMap { keyManager.loadPrivateKey(id: $0) }
                jumpHop = JumpHopConfig(target: jHost.target, password: PasswordStore.load(jHost.target), privateKey: jKey)
            }
            tab.reconnectAttempts += 1
            tab.connectSsh(
                target: target,
                password: password,
                privateKey: privKey,
                keyId: tab.lastKeyId,
                jumpHop: jumpHop,
                jumpHostId: tab.lastJumpHostId,
                localForwards: tab.lastLocalForwards,
                autoReconnect: true
            )
        }
    }

    private func openTab() {
        openTab(after: nil, connect: nil)
    }

    private func openTab(after source: TerminalTab?, connect: SshConnectParams?) {
        let cols = tabs.first?.cols ?? 52
        let rows = tabs.first?.rows ?? 24
        let tab = TerminalTab(cols: cols, rows: rows, profileIndex: profileIndex)
        tab.pendingConnect = connect
        let index = tabs.firstIndex { $0.id == source?.id }.map { $0 + 1 } ?? tabs.count
        tabs.insert(tab, at: index)
        activeID = tab.id
    }

    /// Opens the same host in a new tab next to `source`.
    private func duplicateTab(_ source: TerminalTab) {
        guard let target = source.lastSshTarget else {
            openTab(after: source, connect: nil)
            return
        }
        // A local port can only be bound once, so a live source tab keeps its forwards.
        let keepsForwards = (source.isSshConnected || source.isConnecting) && !source.lastLocalForwards.isEmpty
        openTab(after: source, connect: SshConnectParams(
            target: target,
            password: nil,
            keyId: source.lastKeyId,
            jumpHostId: source.lastJumpHostId,
            localForwards: keepsForwards ? [] : source.lastLocalForwards,
            autoReconnect: source.lastAutoReconnect
        ))
        if keepsForwards, let copy = tabs.first(where: { $0.id == activeID }) {
            copy.bridge.feed("\r\n[ssh] Port forwards stay with the original tab.\r\n")
            copy.syncView()
        }
    }

    private func closeTab(_ id: UUID) {
        guard tabs.count > 1, let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        tabs[index].close()
        if id == activeID {
            activeID = tabs[index + 1 < tabs.count ? index + 1 : index - 1].id
        }
        tabs.remove(at: index)
    }

    private func applyProfile(_ index: Int) {
        profileIndex = index
        for t in tabs {
            t.setProfile(index: index)
        }
    }
}

/// True-black mobile terminal view powered by Rust `segoro_core` + Citadel SSH.
struct TerminalTabView: View {
    private static let sshSentinel = "\u{200B}"
    private static let primaryKeys = ["ESC", "TAB", "CTRL", "^C", "←", "↓", "↑", "→", "..."]
    private static let extendedKeys = ["|", "~", "/", "-", "_", "ALT", "^D", "^L", "..."]

    @ObservedObject var tab: TerminalTab
    let tabs: [TerminalTab]
    @ObservedObject var hostStore: HostStore
    @ObservedObject var keyManager: KeychainKeyManager
    @ObservedObject var snippetStore: SnippetStore
    let profileNames: [String]
    @Binding var profileIndex: Int
    @Binding var fontSize: Double
    @Binding var lastTarget: String
    @Binding var lastPort: Int
    @Binding var history: [String]
    @Binding var showSshSheet: Bool

    let onNewTab: () -> Void
    let onSelectTab: (UUID) -> Void
    let onCloseTab: (UUID) -> Void
    let onDuplicateTab: (TerminalTab) -> Void
    let onApplyProfile: (Int) -> Void
    let onShowWelcome: () -> Void

    @State private var ctrlArmed: Bool = false
    @State private var altArmed: Bool = false
    @State private var extendedKeyPage: Bool = false
    @State private var sshInputBuffer: String = TerminalTabView.sshSentinel

    @State private var showKeySheet: Bool = false
    @State private var showThemeSheet: Bool = false
    @State private var showSnippetsSheet: Bool = false
    @State private var showSftpSheet: Bool = false
    @State private var showImportConfigSheet: Bool = false
    @State private var pendingPasswordParams: SshConnectParams?
    @State private var renamingTab: TerminalTab?
    @State private var renameText: String = ""

    @State private var showFindBar: Bool = false
    @State private var findQuery: String = ""

    @FocusState private var keyboardFocused: Bool

    private let bgGround = Color.black
    private let bgChrome = Color(red: 17/255, green: 17/255, blue: 17/255)
    private let bgKey = Color(red: 28/255, green: 28/255, blue: 28/255)
    private let bgKeyPressed = Color(red: 42/255, green: 42/255, blue: 42/255)
    private let accentSubtleBg = Color(red: 19/255, green: 34/255, blue: 54/255)
    private let accentSubtlePressed = Color(red: 27/255, green: 49/255, blue: 77/255)
    private let lineHair = Color(red: 34/255, green: 34/255, blue: 34/255)
    private let lineControl = Color(red: 51/255, green: 51/255, blue: 51/255)
    private let textInk = Color(red: 242/255, green: 242/255, blue: 242/255)
    private let textSecondary = Color(red: 180/255, green: 180/255, blue: 180/255)
    private let textMeta = Color(red: 142/255, green: 142/255, blue: 142/255)
    private let accent = Color(red: 88/255, green: 166/255, blue: 255/255)
    private let statusLive = Color(red: 63/255, green: 192/255, blue: 122/255)
    private let statusIdle = Color(red: 110/255, green: 110/255, blue: 110/255)
    private let dangerInk = Color(red: 229/255, green: 86/255, blue: 111/255)
    private let dangerBg = Color(red: 36/255, green: 18/255, blue: 22/255)
    private let dangerPressed = Color(red: 51/255, green: 24/255, blue: 32/255)
    private let dangerLine = Color(red: 90/255, green: 36/255, blue: 48/255)
    private let warnInk = Color(red: 224/255, green: 176/255, blue: 80/255)

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Rectangle().fill(lineHair).frame(height: 1)

            if tabs.count > 1 {
                tabStrip
                Rectangle().fill(lineHair).frame(height: 1)
            }

            if showFindBar {
                findBar
                Rectangle().fill(lineHair).frame(height: 1)
            }

            if tab.scrollBack > 0 {
                scrollbackBar
                Rectangle().fill(lineHair).frame(height: 1)
            }

            ZStack(alignment: .topTrailing) {
                Color(tab.frame?.defaultBgColor ?? .black)
                    .ignoresSafeArea(.container, edges: [])

                TerminalTextView(
                    frame: tab.frame,
                    fontSize: CGFloat(fontSize),
                    scrollBack: tab.scrollBack,
                    searchHits: tab.searchHits,
                    activeSearchIndex: tab.activeSearchIndex,
                    linkColor: UIColor(accent),
                    onTap: { keyboardFocused = true },
                    onMouseTap: { col1, row1, sgr in
                        sendMouseClick(col1: col1, row1: row1, sgr: sgr)
                    },
                    onAltScroll: { ticks, col1, row1 in
                        sendAltScroll(ticks: ticks, col1: col1, row1: row1)
                    },
                    onFontSizeChanged: { next in
                        fontSize = Double(next)
                    },
                    onGridResize: { cols, rows in
                        tab.resize(cols: cols, rows: rows)
                    }
                )

                // Direct hidden key capture tied to canvas tap (no chat box UI)
                if tab.isSshConnected {
                    TextField("", text: $sshInputBuffer)
                        .focused($keyboardFocused)
                        .autocorrectionDisabled(true)
                        .textInputAutocapitalization(.never)
                        .opacity(0.01)
                        .frame(width: 1, height: 1)
                        .onChange(of: sshInputBuffer) { _, newVal in
                            handleSshInputChange(newVal)
                        }
                        .onSubmit {
                            tab.resetScroll()
                            tab.sendRawToSsh("\r")
                            sshInputBuffer = Self.sshSentinel
                            keyboardFocused = true
                        }
                } else {
                    TextField("", text: $tab.currentLine)
                        .focused($keyboardFocused)
                        .autocorrectionDisabled(true)
                        .textInputAutocapitalization(.never)
                        .opacity(0.01)
                        .frame(width: 1, height: 1)
                        .onChange(of: tab.currentLine) { _, newVal in
                            if ctrlArmed, let last = newVal.last {
                                ctrlArmed = false
                                handleLocalCtrlChar(last)
                                tab.currentLine = ""
                                return
                            }
                            if altArmed, !newVal.isEmpty {
                                altArmed = false
                            }
                            redrawPromptLine()
                            refreshAutocomplete()
                        }
                        .onSubmit {
                            submitLocalLine()
                        }
                }

                if let toast = tab.toastMessage {
                    Text(toast)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundColor(textInk)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(bgKey)
                        .overlay(RoundedRectangle(cornerRadius: 5).stroke(lineControl, lineWidth: 1))
                        .cornerRadius(5)
                        .padding(10)
                }
            }

            if let warn = tab.safetyWarning, !tab.isSshConnected {
                Text("SAFETY: \(warn.title). \(warn.detail)")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundColor(dangerInk)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(dangerBg)
            }

            if !tab.suggestions.isEmpty && !tab.isSshConnected {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(tab.suggestions.prefix(4)) { item in
                            Button {
                                applySuggestion(item)
                            } label: {
                                Text(item.badge == "FIX" ? "fix: \(item.label)" : item.label)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundColor(item.badge == "FIX" ? warnInk : textSecondary)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(bgKey)
                                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineHair, lineWidth: 1))
                                    .cornerRadius(4)
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                }
                .background(bgChrome)
            }

            Rectangle().fill(lineHair).frame(height: 1)
            keyBar
        }
        .background(bgGround)
        .onAppear {
            keyboardFocused = true
        }
        .onChange(of: tab.id) { _, _ in
            ctrlArmed = false
            altArmed = false
            sshInputBuffer = Self.sshSentinel
            keyboardFocused = true
            if let params = tab.pendingConnect {
                tab.pendingConnect = nil
                startSshFlow(params: params)
            }
        }
        .onChange(of: tab.sshLabel) { _, newVal in
            sshInputBuffer = Self.sshSentinel
            if newVal != nil {
                keyboardFocused = true
            }
        }
        .sheet(isPresented: $showSshSheet) {
            SshConnectSheet(
                hostStore: hostStore,
                keyManager: keyManager,
                lastTarget: lastTarget,
                lastPort: lastPort,
                onConnect: { params in
                    startSshFlow(params: params)
                },
                onOpenKeyManager: {
                    showKeySheet = true
                },
                onImportConfig: {
                    showImportConfigSheet = true
                }
            )
        }
        .sheet(isPresented: $showKeySheet) {
            KeyManagerSheet(
                keyManager: keyManager,
                hostStore: hostStore,
                onCopiedPublicKey: { name in
                    tab.showToast("Copied public key (\(name))")
                }
            )
        }
        .sheet(isPresented: $showImportConfigSheet) {
            ImportSshConfigSheet(hostStore: hostStore) { count in
                tab.showToast(count == 1 ? "Imported 1 host" : "Imported \(count) hosts")
            }
        }
        .sheet(isPresented: $showSnippetsSheet) {
            SnippetsSheet(snippetStore: snippetStore) { snippet in
                runSnippet(snippet)
            }
        }
        .sheet(isPresented: $showSftpSheet) {
            SftpBrowserSheet(sshManager: tab.sshManager)
        }
        .sheet(isPresented: $showThemeSheet) {
            ThemePickerSheet(
                profileNames: profileNames,
                selectedIndex: profileIndex,
                onSelect: onApplyProfile
            )
        }
        .sheet(item: Binding(
            get: { pendingPasswordParams.map { IdentifiableTarget(target: $0.target) } },
            set: { if $0 == nil { pendingPasswordParams = nil } }
        )) { wrapped in
            PasswordPromptSheet(
                target: wrapped.target,
                wasRefused: tab.loginRefused,
                onSubmit: { pw, save in
                    guard let params = pendingPasswordParams else { return }
                    pendingPasswordParams = nil
                    startSshFlow(params: SshConnectParams(
                        target: params.target,
                        password: pw,
                        keyId: params.keyId,
                        jumpHostId: params.jumpHostId,
                        localForwards: params.localForwards,
                        autoReconnect: params.autoReconnect,
                        savePassword: save
                    ))
                },
                onCancel: {
                    pendingPasswordParams = nil
                }
            )
        }
        .modifier(RenameTabAlert(tab: $renamingTab, text: $renameText) { keyboardFocused = true })
        .alert(
            tab.pendingHostKeyPrompt?.title ?? "Verify SSH Host Key",
            isPresented: Binding(
                get: { tab.pendingHostKeyPrompt != nil },
                set: { if !$0 { tab.pendingHostKeyPrompt?.resolve(false) } }
            )
        ) {
            Button("Trust") {
                tab.pendingHostKeyPrompt?.resolve(true)
            }
            Button("Cancel", role: .cancel) {
                tab.pendingHostKeyPrompt?.resolve(false)
            }
        } message: {
            Text(tab.pendingHostKeyPrompt?.message ?? "")
        }
    }

    // --- Top Bar ---

    private var displayTitle: String {
        if let custom = tab.customName { return custom }
        if let label = tab.sshLabel {
            if let remote = tab.remoteTitle, !remote.isEmpty, remote != "zsh" {
                return remote
            }
            return label
        }
        return "segoro ~"
    }

    private var scrollbackBar: some View {
        HStack(spacing: 8) {
            Text("Scrollback -\(tab.scrollBack) \(tab.scrollBack == 1 ? "line" : "lines")")
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textSecondary)
            Spacer()
            Button("Jump to live") {
                tab.resetScroll()
            }
            .font(.system(size: 12))
            .foregroundColor(accent)
            .padding(.horizontal, 10)
            .frame(minHeight: 34)
            .buttonStyle(FlatControlStyle(fill: accentSubtleBg, pressedFill: accentSubtlePressed, stroke: accent))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .background(bgChrome)
    }

    private var topBar: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(tab.isSshConnected ? statusLive : statusIdle)
                .frame(width: 7, height: 7)

            Text(displayTitle)
                .font(.system(size: 13.5, design: .monospaced))
                .foregroundColor(textInk)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(minHeight: 36, alignment: .leading)
                .contextMenu { tabMenu(for: tab) }

            Spacer(minLength: 4)

            if !tab.isSshConnected && !tab.isConnecting, let last = tab.lastSshTarget {
                Button("Retry") {
                    startSshFlow(
                        params: SshConnectParams(
                            target: last,
                            password: nil,
                            keyId: tab.lastKeyId,
                            jumpHostId: tab.lastJumpHostId,
                            localForwards: tab.lastLocalForwards,
                            autoReconnect: tab.lastAutoReconnect
                        )
                    )
                }
                .font(.system(size: 12))
                .foregroundColor(accent)
                .padding(.horizontal, 10)
                .frame(minHeight: 36)
                .buttonStyle(FlatControlStyle(fill: accentSubtleBg, pressedFill: accentSubtlePressed, stroke: accent))
            }

            Button("+", action: onNewTab)
                .accessibilityLabel("New tab")
                .font(.system(size: 13, design: .monospaced))
                .foregroundColor(textInk)
                .frame(minWidth: 36, minHeight: 36)
                .buttonStyle(FlatControlStyle(fill: bgKey, pressedFill: bgKeyPressed, stroke: lineControl))

            Button("Paste") {
                pasteClipboard()
            }
            .font(.system(size: 12))
            .foregroundColor(textSecondary)
            .padding(.horizontal, 10)
            .frame(minHeight: 36)
            .buttonStyle(FlatControlStyle(fill: bgKey, pressedFill: bgKeyPressed, stroke: lineControl))

            Button(tab.isSshConnected ? "Disconnect" : "SSH") {
                if tab.isSshConnected {
                    tab.disconnectSsh()
                } else {
                    showSshSheet = true
                }
            }
            .font(.system(size: 12))
            .foregroundColor(tab.isSshConnected ? dangerInk : textInk)
            .padding(.horizontal, 10)
            .frame(minHeight: 36)
            .buttonStyle(FlatControlStyle(
                fill: tab.isSshConnected ? dangerBg : bgKey,
                pressedFill: tab.isSshConnected ? dangerPressed : bgKeyPressed,
                stroke: tab.isSshConnected ? dangerLine : lineControl
            ))
            .padding(.leading, 2)

            Menu {
                Group {
                    Button("Rename tab") { beginRename(tab) }
                    Button("Duplicate tab") { onDuplicateTab(tab) }
                    Button("Snippets") { showSnippetsSheet = true }
                }
                if tab.isSshConnected {
                    Button("SFTP Files") { showSftpSheet = true }
                }
                Button("Find in scrollback") { showFindBar.toggle() }
                Button("Theme: \(profileNames.indices.contains(profileIndex) ? profileNames[profileIndex] : "True Black")") {
                    showThemeSheet = true
                }
                Button("SSH Keys") { showKeySheet = true }
                Button("Import ~/.ssh/config") { showImportConfigSheet = true }
                Button("Copy visible text") {
                    UIPasteboard.general.string = tab.bridge.visibleText()
                    tab.showToast("Copied visible text")
                }
                Button("Larger text") { fontSize = min(18, fontSize + 1.5) }
                Button("Smaller text") { fontSize = max(10, fontSize - 1.5) }
                Button("Clear screen") { clearScreen() }
                Button("Welcome guide") { onShowWelcome() }
            } label: {
                Text("···")
                    .accessibilityLabel("Terminal menu")
                    .font(.system(size: 13, design: .monospaced))
                    .foregroundColor(textSecondary)
                    .frame(minWidth: 36, minHeight: 36)
                    .background(bgKey)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(lineControl, lineWidth: 1))
                    .cornerRadius(5)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .frame(minHeight: 44)
        .background(bgChrome)
    }

    // --- Find Bar ---

    private var findBar: some View {
        HStack(spacing: 6) {
            TextField("Find in scrollback", text: $findQuery)
                .font(.system(size: 12.5, design: .monospaced))
                .foregroundColor(textInk)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled(true)
                .padding(.horizontal, 10)
                .frame(minHeight: 38)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(lineControl, lineWidth: 1))
                .cornerRadius(5)
                .onChange(of: findQuery) { _, val in
                    tab.runSearch(query: val)
                }

            Text(tab.searchHits.isEmpty ? "0/0" : "\(tab.activeSearchIndex + 1)/\(tab.searchHits.count)")
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundColor(textMeta)

            Button("Prev") { tab.stepSearch(delta: 1) }
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 9)
                .frame(minHeight: 38)
                .buttonStyle(FlatControlStyle(fill: bgKey, pressedFill: bgKeyPressed, stroke: lineControl))

            Button("Next") { tab.stepSearch(delta: -1) }
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 9)
                .frame(minHeight: 38)
                .buttonStyle(FlatControlStyle(fill: bgKey, pressedFill: bgKeyPressed, stroke: lineControl))

            Button("×") {
                showFindBar = false
                findQuery = ""
                tab.clearSearch()
                keyboardFocused = true
            }
            .accessibilityLabel("Close find bar")
            .font(.system(size: 14, design: .monospaced))
            .foregroundColor(textSecondary)
            .frame(minWidth: 38, minHeight: 38)
            .buttonStyle(FlatControlStyle(fill: bgKey, pressedFill: bgKeyPressed, stroke: lineControl))
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(bgChrome)
    }

    // --- Tab Strip ---

    private var tabStrip: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(Array(tabs.enumerated()), id: \.element.id) { index, item in
                        TabChip(
                            item: item,
                            number: index + 1,
                            active: item.id == tab.id,
                            onSelect: { onSelectTab(item.id) },
                            onClose: { onCloseTab(item.id) }
                        )
                        .contextMenu { tabMenu(for: item) }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
            }
            .onAppear { proxy.scrollTo(tab.id) }
            .onChange(of: tab.id) { _, id in
                withAnimation { proxy.scrollTo(id) }
            }
        }
        .background(bgChrome)
    }

    @ViewBuilder
    private func tabMenu(for item: TerminalTab) -> some View {
        Button("Rename tab") { beginRename(item) }
        Button("Duplicate tab") { onDuplicateTab(item) }
        if tabs.count > 1 {
            Button("Close tab", role: .destructive) { onCloseTab(item.id) }
        }
    }

    private func beginRename(_ item: TerminalTab) {
        renameText = item.customName ?? ""
        renamingTab = item
    }

    // --- Single Compact Keybar (2-page toggle) ---

    private var keyBar: some View {
        let keys = extendedKeyPage ? Self.extendedKeys : Self.primaryKeys
        return HStack(spacing: 4) {
            ForEach(keys, id: \.self) { label in
                let isArmed = (label == "CTRL" && ctrlArmed) || (label == "ALT" && altArmed)
                Button {
                    handleKeyTap(label)
                } label: {
                    Text(label)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundColor(isArmed ? accent : textInk)
                        .frame(maxWidth: .infinity, minHeight: 40)
                }
                .buttonStyle(FlatControlStyle(
                    fill: isArmed ? accentSubtleBg : bgKey,
                    pressedFill: isArmed ? accentSubtlePressed : bgKeyPressed,
                    stroke: isArmed ? accent : lineHair
                ))
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 4)
        .background(bgChrome)
    }

    // --- Input & SSH Routing ---

    private func startSshFlow(params: SshConnectParams) {
        lastTarget = "\(params.target.user)@\(params.target.host)"
        lastPort = params.target.port
        tab.savedHostLabel = hostStore.findByTarget(params.target)?.label

        let keyMeta = params.keyId.flatMap { keyManager.findMeta(id: $0) }
        let jumpHost = params.jumpHostId.flatMap { hostStore.findById($0) }
        let jumpKeyMeta = jumpHost?.keyId.flatMap { keyManager.findMeta(id: $0) }
        let needsBio = (keyMeta?.requireBiometric == true) || (jumpKeyMeta?.requireBiometric == true)

        Task { @MainActor in
            if needsBio {
                let ok = await KeychainKeyManager.authenticateBiometric(reason: "Unlock SSH key for \(params.target.display)")
                guard ok else {
                    tab.bridge.feed("\r\n[ssh] Biometric authentication cancelled.\r\n")
                    tab.writeLocalPrompt(freshLine: false)
                    tab.syncView()
                    return
                }
            }

            let privKey = params.keyId.flatMap { keyManager.loadPrivateKey(id: $0) }
            let jumpHop = jumpHost.map { jh in
                JumpHopConfig(target: jh.target, password: PasswordStore.load(jh.target), privateKey: jh.keyId.flatMap { keyManager.loadPrivateKey(id: $0) })
            }

            // A refused login may mean the saved password is out of date, so ask again.
            let saved = tab.loginRefused ? nil : PasswordStore.load(params.target)
            let typed = params.password.flatMap { $0.isEmpty ? nil : $0 }
            let password = typed ?? saved
            if password != nil || (privKey != nil && !tab.loginRefused) {
                tab.connectSsh(
                    target: params.target,
                    password: password,
                    privateKey: typed == nil ? privKey : nil,
                    keyId: params.keyId,
                    jumpHop: jumpHop,
                    jumpHostId: params.jumpHostId,
                    localForwards: params.localForwards,
                    autoReconnect: params.autoReconnect,
                    onSuccess: {
                        if let typed { keepPassword(typed, params: params) }
                    }
                )
                return
            }
            pendingPasswordParams = params
        }
    }

    /// The server let us in, so apply the "Save password" choice.
    private func keepPassword(_ password: String, params: SshConnectParams) {
        guard params.savePassword else {
            PasswordStore.delete(params.target)
            return
        }
        // Passwords live with a saved host, which is where they can be seen and removed.
        if hostStore.findByTarget(params.target) == nil {
            hostStore.upsert(
                label: "",
                user: params.target.user,
                host: params.target.host,
                port: params.target.port,
                keyId: params.keyId,
                jumpHostId: params.jumpHostId,
                localForwards: params.localForwards,
                autoReconnect: params.autoReconnect
            )
        }
        if hostStore.findByTarget(params.target) == nil || !PasswordStore.save(password, for: params.target) {
            tab.showToast("Could not save the password")
        }
    }

    private func runSnippet(_ snippet: SavedSnippet) {
        tab.resetScroll()
        if tab.isSshConnected {
            let suffix = snippet.sendEnter ? "\r" : ""
            tab.sendRawToSsh(snippet.command + suffix)
        } else {
            tab.currentLine = snippet.command
            redrawPromptLine()
            if snippet.sendEnter { submitLocalLine() }
        }
    }

    private func handleSshInputChange(_ newVal: String) {
        if newVal == Self.sshSentinel { return }
        tab.resetScroll()
        if newVal.isEmpty {
            tab.sendRawBytesToSsh([0x7F])
        } else {
            let delta = newVal.replacingOccurrences(of: Self.sshSentinel, with: "")
            if !delta.isEmpty {
                if ctrlArmed, let first = delta.first, let ascii = first.uppercased().utf8.first {
                    ctrlArmed = false
                    let ctrl = ascii & 0x1F
                    if ctrl >= 1 && ctrl <= 31 {
                        tab.sendRawBytesToSsh([ctrl])
                    }
                } else if altArmed, let first = delta.first {
                    altArmed = false
                    tab.sendRawToSsh("\u{1B}\(first)")
                } else {
                    tab.sendRawToSsh(delta)
                }
            }
        }
        sshInputBuffer = Self.sshSentinel
    }

    private func arrowSeq(_ dir: Character) -> String {
        let decckm = tab.frame?.appCursorKeys == true
        return decckm ? "\u{1B}O\(dir)" : "\u{1B}[\(dir)"
    }

    private func sendMouseClick(col1: Int, row1: Int, sgr: Bool) {
        guard tab.isSshConnected else { return }
        if sgr {
            tab.sendRawToSsh("\u{1B}[<0;\(col1);\(row1)M\u{1B}[<0;\(col1);\(row1)m")
        } else if col1 <= 223 && row1 <= 223 {
            let x = UInt8(32 + col1)
            let y = UInt8(32 + row1)
            tab.sendRawBytesToSsh([0x1B, 0x5B, 0x4D, 32, x, y, 0x1B, 0x5B, 0x4D, 35, x, y])
        }
    }

    private func sendAltScroll(ticks: Int, col1: Int, row1: Int) {
        guard tab.isSshConnected, let f = tab.frame else { return }
        let scrollUp = ticks > 0
        let count = min(abs(ticks), 5)
        for _ in 0..<count {
            if f.mouseMode == 2 {
                let btn = scrollUp ? 64 : 65
                tab.sendRawToSsh("\u{1B}[<\(btn);\(col1);\(row1)M")
            } else {
                tab.sendRawToSsh(arrowSeq(scrollUp ? "A" : "B"))
            }
        }
    }

    private func pasteClipboard() {
        guard let str = UIPasteboard.general.string, !str.isEmpty else { return }
        tab.resetScroll()
        if tab.isSshConnected {
            tab.sendRawToSsh(tab.formatPaste(str))
        } else {
            tab.currentLine.append(str.replacingOccurrences(of: "\n", with: " "))
            redrawPromptLine()
            refreshAutocomplete()
        }
    }

    private func redrawPromptLine() {
        tab.bridge.feed("\r\u{1B}[2K\u{1B}[38;2;142;142;142msegoro ~ $\u{1B}[0m \(tab.currentLine)")
        tab.syncView()
    }

    private func clearScreen() {
        tab.bridge.clear()
        tab.resetScroll()
        if !tab.isSshConnected {
            tab.currentLine = ""
            tab.suggestions = []
            tab.safetyWarning = nil
            tab.writeLocalPrompt(freshLine: false)
        }
        tab.syncView()
    }

    private func refreshAutocomplete() {
        guard !tab.currentLine.trimmingCharacters(in: .whitespaces).isEmpty,
              let res = tab.bridge.autocomplete(for: tab.currentLine) else {
            tab.suggestions = []
            tab.safetyWarning = nil
            return
        }
        tab.suggestions = res.suggestions
        tab.safetyWarning = res.safety_warning
    }

    private func applySuggestion(_ item: AutocompleteItem) {
        let dropCount = min(item.erase_chars, tab.currentLine.count)
        let kept = String(tab.currentLine.dropLast(dropCount))
        tab.currentLine = "\(kept)\(item.replacement) "
        redrawPromptLine()
        refreshAutocomplete()
    }

    private func submitLocalLine() {
        let cmd = tab.currentLine.trimmingCharacters(in: .whitespacesAndNewlines)
        tab.currentLine = ""
        tab.historyIdx = -1
        tab.suggestions = []
        tab.safetyWarning = nil
        tab.bridge.feed("\r\n")

        if !cmd.isEmpty {
            if history.last != cmd {
                history.append(cmd)
                if history.count > 100 { history.removeFirst() }
            }
            if cmd == "clear" {
                clearScreen()
                return
            } else if cmd == "help" {
                tab.bridge.feed("Commands: ssh [-p port] user@host, clear, help. Tap SSH for saved hosts, jump hosts, tunnels, and Ed25519 keys.\r\n")
            } else if let parsedSsh = SshTarget.parseCommand(cmd) {
                switch parsedSsh {
                case .success(let target):
                    startSshFlow(
                        params: SshConnectParams(
                            target: target,
                            password: nil,
                            keyId: nil,
                            jumpHostId: nil,
                            localForwards: [],
                            autoReconnect: true
                        )
                    )
                    return
                case .failure(let err):
                    tab.bridge.feed("\(err.localizedDescription)\r\n")
                }
            } else {
                tab.bridge.feed("Use 'ssh user@host' or tap SSH to connect to a remote host.\r\n")
            }
        }
        tab.writeLocalPrompt(freshLine: false)
        tab.syncView()
        keyboardFocused = true
    }

    private func handleLocalCtrlChar(_ ch: Character) {
        switch ch.lowercased() {
        case "c":
            tab.bridge.feed("^C\r\n")
            tab.writeLocalPrompt(freshLine: false)
            tab.syncView()
        case "l":
            clearScreen()
        case "u":
            tab.currentLine = ""
            redrawPromptLine()
        default:
            break
        }
    }

    private func handleKeyTap(_ label: String) {
        tab.resetScroll()
        if label == "..." {
            extendedKeyPage.toggle()
            return
        }
        if label == "CTRL" {
            ctrlArmed.toggle()
            return
        }
        if label == "ALT" {
            altArmed.toggle()
            return
        }

        if tab.isSshConnected {
            switch label {
            case "ESC": tab.sendRawToSsh("\u{1B}")
            case "TAB": tab.sendRawToSsh("\t")
            case "^C": tab.sendRawBytesToSsh([0x03])
            case "^D": tab.sendRawBytesToSsh([0x04])
            case "^L": tab.sendRawBytesToSsh([0x0C])
            case "←": tab.sendRawToSsh(arrowSeq("D"))
            case "↓": tab.sendRawToSsh(arrowSeq("B"))
            case "↑": tab.sendRawToSsh(arrowSeq("A"))
            case "→": tab.sendRawToSsh(arrowSeq("C"))
            default: tab.sendRawToSsh(label)
            }
            return
        }

        switch label {
        case "ESC":
            tab.currentLine = ""
            redrawPromptLine()
        case "TAB":
            if let first = tab.suggestions.first {
                applySuggestion(first)
            }
        case "^C":
            tab.currentLine = ""
            tab.suggestions = []
            tab.safetyWarning = nil
            tab.bridge.feed("^C\r\n")
            tab.writeLocalPrompt(freshLine: false)
            tab.syncView()
        case "^L":
            clearScreen()
        case "↑":
            stepHistory(-1)
        case "↓":
            stepHistory(1)
        case "←", "→", "^D":
            break
        default:
            tab.currentLine.append(label)
            redrawPromptLine()
            refreshAutocomplete()
        }
    }

    private func stepHistory(_ delta: Int) {
        guard !history.isEmpty else { return }
        if tab.historyIdx == -1 {
            tab.historyIdx = delta < 0 ? history.count - 1 : -1
        } else {
            tab.historyIdx = max(0, min(history.count, tab.historyIdx + delta))
        }
        if tab.historyIdx >= 0 && tab.historyIdx < history.count {
            tab.currentLine = history[tab.historyIdx]
        } else {
            tab.historyIdx = -1
            tab.currentLine = ""
        }
        redrawPromptLine()
    }
}

private struct RenameTabAlert: ViewModifier {
    @Binding var tab: TerminalTab?
    @Binding var text: String
    let onDone: () -> Void

    func body(content: Content) -> some View {
        content.alert(
            "Rename tab",
            isPresented: Binding(
                get: { tab != nil },
                set: { if !$0 { tab = nil } }
            ),
            presenting: tab
        ) { item in
            TextField(item.autoName, text: $text)
                .autocorrectionDisabled(true)
            Button("Rename") {
                item.customName = TabNames.custom(text)
                onDone()
            }
            Button("Cancel", role: .cancel, action: onDone)
        } message: { _ in
            Text("Leave empty for an automatic name.")
        }
    }
}

/// One tab in the strip. It watches its own tab, so names stay current in the background.
private struct TabChip: View {
    @ObservedObject var item: TerminalTab
    let number: Int
    let active: Bool
    let onSelect: () -> Void
    let onClose: () -> Void

    private let bgChrome = Color(red: 17/255, green: 17/255, blue: 17/255)
    private let bgTabActive = Color(red: 25/255, green: 25/255, blue: 25/255)
    private let lineHair = Color(red: 34/255, green: 34/255, blue: 34/255)
    private let textInk = Color(red: 242/255, green: 242/255, blue: 242/255)
    private let textSecondary = Color(red: 180/255, green: 180/255, blue: 180/255)
    private let textMeta = Color(red: 142/255, green: 142/255, blue: 142/255)
    private let accent = Color(red: 88/255, green: 166/255, blue: 255/255)
    private let statusLive = Color(red: 63/255, green: 192/255, blue: 122/255)
    private let statusIdle = Color(red: 110/255, green: 110/255, blue: 110/255)

    var body: some View {
        HStack(spacing: 0) {
            Button(action: onSelect) {
                HStack(spacing: 6) {
                    Circle()
                        .fill(item.isSshConnected ? statusLive : statusIdle)
                        .frame(width: 6, height: 6)
                    Text("\(number) \(TabNames.chip(item.name))")
                        .foregroundColor(active ? textInk : textSecondary)
                }
                .padding(.leading, 10)
                .padding(.trailing, active ? 4 : 10)
                .frame(minHeight: 36)
            }
            .accessibilityLabel("Tab \(number), \(item.name)")
            .accessibilityAddTraits(active ? .isSelected : [])
            if active {
                Button(action: onClose) {
                    Text("×")
                        .foregroundColor(textMeta)
                        .frame(minWidth: 34, minHeight: 36)
                }
                .accessibilityLabel("Close tab \(number)")
            }
        }
        .font(.system(size: 12, design: .monospaced))
        .background(active ? bgTabActive : bgChrome)
        .overlay(
            Group {
                if active {
                    VStack(spacing: 0) {
                        Spacer()
                        Rectangle().fill(accent).frame(height: 2)
                    }
                } else {
                    RoundedRectangle(cornerRadius: 4).stroke(lineHair, lineWidth: 1)
                }
            }
        )
        .cornerRadius(4)
    }
}

private struct FlatControlStyle: ButtonStyle {
    let fill: Color
    let pressedFill: Color
    let stroke: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? pressedFill : fill)
            .overlay(RoundedRectangle(cornerRadius: 5).stroke(stroke, lineWidth: 1))
            .cornerRadius(5)
    }
}

private struct IdentifiableTarget: Identifiable {
    let target: SshTarget
    var id: String { target.display }
}
