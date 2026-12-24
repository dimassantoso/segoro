import SwiftUI
import UIKit

/// Owns open tabs, shared command history, saved hosts, Keychain keys, and persisted UI settings.
struct TerminalScreenView: View {
    @AppStorage("segoro_font_size") private var fontSize: Double = 13.0
    @AppStorage("segoro_profile_index") private var profileIndex: Int = 0
    @AppStorage("segoro_last_target") private var lastTarget: String = ""
    @AppStorage("segoro_last_port") private var lastPort: Int = 22

    @StateObject private var hostStore = HostStore()
    @StateObject private var keyManager = KeychainKeyManager()

    @State private var tabs: [TerminalTab] = []
    @State private var activeID: UUID = UUID()
    @State private var history: [String] = []
    @State private var profileNames: [String] = ["True Black"]

    var body: some View {
        Group {
            if let tab = tabs.first(where: { $0.id == activeID }) {
                TerminalTabView(
                    tab: tab,
                    tabs: tabs,
                    hostStore: hostStore,
                    keyManager: keyManager,
                    profileNames: profileNames,
                    profileIndex: $profileIndex,
                    fontSize: $fontSize,
                    lastTarget: $lastTarget,
                    lastPort: $lastPort,
                    history: $history,
                    onNewTab: openTab,
                    onSelectTab: { activeID = $0 },
                    onCloseTab: closeTab,
                    onApplyProfile: applyProfile
                )
            } else {
                Color.black.ignoresSafeArea()
            }
        }
        .onAppear {
            profileNames = SegoroCoreBridge.profileNames()
            if profileIndex >= profileNames.count { profileIndex = 0 }
            if tabs.isEmpty {
                let first = TerminalTab(profileIndex: profileIndex)
                tabs = [first]
                activeID = first.id
            }
        }
    }

    private func openTab() {
        let cols = tabs.first?.cols ?? 52
        let rows = tabs.first?.rows ?? 24
        let tab = TerminalTab(cols: cols, rows: rows, profileIndex: profileIndex)
        tabs.append(tab)
        activeID = tab.id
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
    let profileNames: [String]
    @Binding var profileIndex: Int
    @Binding var fontSize: Double
    @Binding var lastTarget: String
    @Binding var lastPort: Int
    @Binding var history: [String]

    let onNewTab: () -> Void
    let onSelectTab: (UUID) -> Void
    let onCloseTab: (UUID) -> Void
    let onApplyProfile: (Int) -> Void

    @State private var ctrlArmed: Bool = false
    @State private var altArmed: Bool = false
    @State private var extendedKeyPage: Bool = false
    @State private var sshInputBuffer: String = TerminalTabView.sshSentinel

    @State private var showSshSheet: Bool = false
    @State private var showKeySheet: Bool = false
    @State private var showThemeSheet: Bool = false
    @State private var pendingPasswordTarget: SshTarget?

    @State private var showFindBar: Bool = false
    @State private var findQuery: String = ""

    @FocusState private var keyboardFocused: Bool

    private let bgGround = Color.black
    private let bgChrome = Color(red: 17/255, green: 17/255, blue: 17/255)
    private let bgKey = Color(red: 28/255, green: 28/255, blue: 28/255)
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
    private let warnInk = Color(red: 224/255, green: 176/255, blue: 80/255)

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Rectangle().fill(lineHair).frame(height: 1)

            if tabs.count > 1 {
                tabStrip
            }

            if showFindBar {
                findBar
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

                if tab.scrollBack > 0 {
                    Button("History -\(tab.scrollBack) (live)") {
                        tab.resetScroll()
                    }
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundColor(textSecondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(bgKey)
                    .cornerRadius(4)
                    .padding(10)
                }

                if let toast = tab.toastMessage {
                    Text(toast)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundColor(textInk)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(bgKey)
                        .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
                        .cornerRadius(4)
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
                onConnect: { target, pw, keyId in
                    startSshFlow(target: target, password: pw, keyId: keyId)
                },
                onOpenKeyManager: {
                    showKeySheet = true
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
        .sheet(isPresented: $showThemeSheet) {
            ThemePickerSheet(
                profileNames: profileNames,
                selectedIndex: profileIndex,
                onSelect: onApplyProfile
            )
        }
        .sheet(item: Binding(
            get: { pendingPasswordTarget.map { IdentifiableTarget(target: $0) } },
            set: { if $0 == nil { pendingPasswordTarget = nil } }
        )) { wrapped in
            PasswordPromptSheet(
                target: wrapped.target,
                onSubmit: { pw in
                    pendingPasswordTarget = nil
                    tab.connectSsh(target: wrapped.target, password: pw, privateKey: nil, keyId: nil)
                },
                onCancel: {
                    pendingPasswordTarget = nil
                }
            )
        }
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

    private var topBar: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(tab.isSshConnected ? statusLive : statusIdle)
                .frame(width: 7, height: 7)

            Text(tab.sshLabel ?? "segoro ~")
                .font(.system(size: 13, design: .monospaced))
                .foregroundColor(textInk)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 4)

            if !tab.isSshConnected && !tab.isConnecting, let last = tab.lastSshTarget {
                Button("Retry") {
                    startSshFlow(target: last, password: nil, keyId: tab.lastKeyId)
                }
                .font(.system(size: 12))
                .foregroundColor(accent)
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(accent, lineWidth: 1))
                .cornerRadius(4)
            }

            Button("+", action: onNewTab)
                .accessibilityLabel("New tab")
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
                .cornerRadius(4)

            Button("Paste") {
                pasteClipboard()
            }
            .font(.system(size: 12))
            .foregroundColor(textSecondary)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(bgKey)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
            .cornerRadius(4)

            Button(tab.isSshConnected ? "Disconnect" : "SSH") {
                if tab.isSshConnected {
                    tab.disconnectSsh()
                } else {
                    showSshSheet = true
                }
            }
            .font(.system(size: 12))
            .foregroundColor(tab.isSshConnected ? dangerInk : textInk)
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(bgKey)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
            .cornerRadius(4)

            Menu {
                Button("Find in scrollback") { showFindBar.toggle() }
                Button("Theme: \(profileNames.indices.contains(profileIndex) ? profileNames[profileIndex] : "True Black")") {
                    showThemeSheet = true
                }
                Button("SSH Keys") { showKeySheet = true }
                Button("Copy visible text") {
                    UIPasteboard.general.string = tab.bridge.visibleText()
                    tab.showToast("Copied visible text")
                }
                Button("Larger text") { fontSize = min(18, fontSize + 1.5) }
                Button("Smaller text") { fontSize = max(10, fontSize - 1.5) }
                Button("Clear screen") { clearScreen() }
            } label: {
                Text("...")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundColor(textSecondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(bgKey)
                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
                    .cornerRadius(4)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(bgChrome)
    }

    // --- Find Bar ---

    private var findBar: some View {
        HStack(spacing: 6) {
            TextField("Find in scrollback", text: $findQuery)
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled(true)
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(lineControl, lineWidth: 1))
                .cornerRadius(4)
                .onChange(of: findQuery) { _, val in
                    tab.runSearch(query: val)
                }

            Text(tab.searchHits.isEmpty ? "0/0" : "\(tab.activeSearchIndex + 1)/\(tab.searchHits.count)")
                .font(.system(size: 11, design: .monospaced))
                .foregroundColor(textMeta)

            Button("Prev") { tab.stepSearch(delta: 1) }
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 7)
                .padding(.vertical, 5)
                .background(bgKey)
                .cornerRadius(4)

            Button("Next") { tab.stepSearch(delta: -1) }
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 7)
                .padding(.vertical, 5)
                .background(bgKey)
                .cornerRadius(4)

            Button("×") {
                showFindBar = false
                findQuery = ""
                tab.clearSearch()
                keyboardFocused = true
            }
            .font(.system(size: 13, design: .monospaced))
            .foregroundColor(textSecondary)
            .padding(.horizontal, 7)
            .padding(.vertical, 5)
            .background(bgKey)
            .cornerRadius(4)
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
                        tabChip(number: index + 1, item: item)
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

    private func tabChip(number: Int, item: TerminalTab) -> some View {
        let active = item.id == tab.id
        let name = item.sshLabel ?? "sh"
        return HStack(spacing: 0) {
            Button {
                onSelectTab(item.id)
            } label: {
                Text("\(number) \(name)")
                    .foregroundColor(item.sshLabel != nil ? statusLive : (active ? textInk : textSecondary))
                    .padding(.leading, 12)
                    .padding(.trailing, active ? 4 : 12)
                    .padding(.vertical, 7)
            }
            .accessibilityLabel("Tab \(number), \(name)")
            .accessibilityAddTraits(active ? .isSelected : [])
            if active {
                Button {
                    onCloseTab(item.id)
                } label: {
                    Text("×")
                        .foregroundColor(textSecondary)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                }
                .accessibilityLabel("Close tab \(number)")
            }
        }
        .font(.system(size: 12, design: .monospaced))
        .background(bgKey)
        .overlay(RoundedRectangle(cornerRadius: 4).stroke(active ? accent : lineHair, lineWidth: 1))
        .cornerRadius(4)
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
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(bgKey)
                        .overlay(
                            RoundedRectangle(cornerRadius: 4)
                                .stroke(isArmed ? accent : lineHair, lineWidth: 1)
                        )
                        .cornerRadius(4)
                }
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(bgChrome)
    }

    // --- Input & SSH Routing ---

    private func startSshFlow(target: SshTarget, password: String?, keyId: String?) {
        lastTarget = "\(target.user)@\(target.host)"
        lastPort = target.port
        if let keyId, let privKey = keyManager.loadPrivateKey(id: keyId) {
            tab.connectSsh(target: target, password: nil, privateKey: privKey, keyId: keyId)
            return
        }
        if let pw = password, !pw.isEmpty {
            tab.connectSsh(target: target, password: pw, privateKey: nil, keyId: nil)
            return
        }
        pendingPasswordTarget = target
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

    private func pasteClipboard() {
        guard let str = UIPasteboard.general.string, !str.isEmpty else { return }
        tab.resetScroll()
        if tab.isSshConnected {
            tab.sendRawToSsh(str)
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
                tab.bridge.feed("Commands: ssh [-p port] user@host, clear, help. Tap SSH for saved hosts and Ed25519 keys.\r\n")
            } else if let parsedSsh = SshTarget.parseCommand(cmd) {
                switch parsedSsh {
                case .success(let target):
                    startSshFlow(target: target, password: nil, keyId: nil)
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
            case "←": tab.sendRawToSsh("\u{1B}[D")
            case "↓": tab.sendRawToSsh("\u{1B}[B")
            case "↑": tab.sendRawToSsh("\u{1B}[A")
            case "→": tab.sendRawToSsh("\u{1B}[C")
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

private struct IdentifiableTarget: Identifiable {
    let target: SshTarget
    var id: String { target.display }
}
