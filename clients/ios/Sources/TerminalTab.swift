import Crypto
import Foundation
import UIKit

/// One terminal tab: owns its Rust VT100 emulator, live Citadel SSH PTY session,
/// local command buffer, search results, and OSC 52 clipboard state.
@MainActor
final class TerminalTab: ObservableObject, Identifiable {
    private static let resetAfterSsh =
        "\u{18}\u{1B}[?1049l\u{1B}7\u{1B}[r\u{1B}8\u{1B}[0m\u{1B}[?25h\u{1B}[?1l\u{1B}[?1000l\u{1B}[?1006l\u{1B}[?2004l\r\n\u{1B}[J"

    let id = UUID()
    let bridge: SegoroCoreBridge
    let sshManager = SshSessionManager()

    @Published var frame: ParsedFrame?
    @Published var currentLine = ""
    @Published var historyIdx = -1
    @Published var suggestions: [AutocompleteItem] = []
    @Published var safetyWarning: SafetyWarning?

    @Published var sshLabel: String?
    @Published var remoteTitle: String?

    /// Name the user gave this tab. Nil while it is named automatically.
    @Published var customName: String?
    @Published var savedHostLabel: String?
    /// Connection a duplicated tab starts once it is on screen.
    var pendingConnect: SshConnectParams?
    /// The server refused the last login, so ask for the password instead of using a saved one.
    var loginRefused = false
    /// The user tapped Disconnect, so do not reconnect by ourselves.
    private(set) var endedByUser = false
    @Published var isConnecting = false
    @Published var lastSshTarget: SshTarget?
    @Published var lastKeyId: String?
    @Published var lastJumpHostId: String?
    @Published var lastLocalForwards: [LocalForward] = []
    @Published var lastAutoReconnect: Bool = true
    var reconnectAttempts: Int = 0
    private var lastBellCount: UInt64 = 0

    @Published var scrollBack: Int = 0
    @Published var searchHits: [SearchHit] = []
    @Published var activeSearchIndex: Int = -1

    @Published var pendingHostKeyPrompt: HostKeyPrompt?
    @Published var toastMessage: String?

    private(set) var cols: Int
    private(set) var rows: Int
    private var renderScheduled = false

    var isSshConnected: Bool { sshLabel != nil }

    var autoName: String {
        guard let target = lastSshTarget else { return "sh" }
        return TabNames.ssh(savedLabel: savedHostLabel, target: target, title: isSshConnected ? remoteTitle : nil)
    }

    var name: String { customName ?? autoName }

    init(cols: Int = 52, rows: Int = 24, profileIndex: Int = 0) {
        self.cols = cols
        self.rows = rows
        self.bridge = SegoroCoreBridge(cols: cols, rows: rows)
        self.bridge.setProfile(index: profileIndex)
        writeLocalPrompt(freshLine: false)
        syncView()
    }

    func setProfile(index: Int) {
        bridge.setProfile(index: index)
        syncView()
    }

    func resize(cols newCols: Int, rows newRows: Int) {
        guard newCols != cols || newRows != rows else { return }
        cols = newCols
        rows = newRows
        bridge.resize(cols: newCols, rows: newRows)
        Task {
            await sshManager.resize(cols: newCols, rows: newRows)
        }
        syncView()
    }

    func writeLocalPrompt(freshLine: Bool) {
        let prefix = freshLine ? "\r\n" : ""
        bridge.feed("\(prefix)\u{1B}[38;2;142;142;142msegoro ~ $\u{1B}[0m ")
    }

    func syncView() {
        if let oscText = bridge.takeClipboard() {
            UIPasteboard.general.string = oscText
            showToast("Copied from remote (OSC 52)")
        }
        let encoded = bridge.renderFrame(scrollBack: scrollBack)
        if let parsed = FrameParser.parse(encoded) {
            if parsed.bellCount > lastBellCount {
                lastBellCount = parsed.bellCount
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            }
            if sshLabel != nil && !parsed.title.isEmpty && parsed.title != "zsh" {
                remoteTitle = parsed.title
            }
            if scrollBack > parsed.scrollbackLen {
                scrollBack = parsed.scrollbackLen
            }
            frame = parsed
        }
    }

    func scheduleSyncView() {
        guard !renderScheduled else { return }
        renderScheduled = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.renderScheduled = false
            self.syncView()
        }
    }

    func showToast(_ message: String) {
        toastMessage = message
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if self?.toastMessage == message {
                self?.toastMessage = nil
            }
        }
    }

    func runSearch(query: String) {
        guard !query.isEmpty else {
            searchHits = []
            activeSearchIndex = -1
            return
        }
        let hits = bridge.searchScrollback(query: query)
        searchHits = hits
        activeSearchIndex = hits.isEmpty ? -1 : 0
        if let first = hits.first {
            scrollBack = first.scroll_back
            syncView()
        }
    }

    func stepSearch(delta: Int) {
        guard !searchHits.isEmpty else { return }
        let n = searchHits.count
        activeSearchIndex = ((activeSearchIndex + delta) % n + n) % n
        let hit = searchHits[activeSearchIndex]
        scrollBack = hit.scroll_back
        syncView()
    }

    func clearSearch() {
        searchHits = []
        activeSearchIndex = -1
    }

    func resetScroll() {
        if scrollBack != 0 {
            scrollBack = 0
            syncView()
        }
    }

    func connectSsh(
        target: SshTarget,
        password: String?,
        privateKey: Curve25519.Signing.PrivateKey?,
        keyId: String?,
        jumpHop: JumpHopConfig? = nil,
        jumpHostId: String? = nil,
        localForwards: [LocalForward] = [],
        autoReconnect: Bool = true,
        onSuccess: (() -> Void)? = nil
    ) {
        guard !isConnecting else { return }
        endedByUser = false
        loginRefused = false
        lastSshTarget = target
        lastKeyId = keyId
        lastJumpHostId = jumpHostId
        lastLocalForwards = localForwards
        lastAutoReconnect = autoReconnect
        isConnecting = true
        currentLine = ""
        suggestions = []
        safetyWarning = nil
        resetScroll()
        // Forget the title of whatever ran in this tab before.
        bridge.feed("\u{1B}]2;zsh\u{07}")
        bridge.feed("\r\n[ssh] Connecting to \(target.display)...\r\n")
        syncView()

        let currentCols = cols
        let currentRows = rows
        Task { [weak self] in
            guard let self else { return }
            await self.sshManager.start(
                target: target,
                password: password,
                privateKey: privateKey,
                jumpHop: jumpHop,
                localForwards: localForwards,
                cols: currentCols,
                rows: currentRows,
                onConfirmHostKey: { [weak self] title, message in
                    guard let self else { return false }
                    return await self.confirmHostKey(title: title, message: message)
                },
                onBytes: { [weak self] bytes in
                    guard let self else { return }
                    self.bridge.feedBytes(bytes)
                    Task { @MainActor [weak self] in
                        self?.scheduleSyncView()
                    }
                },
                onConnected: { [weak self] label in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        self.bridge.clear()
                        self.isConnecting = false
                        self.reconnectAttempts = 0
                        self.sshLabel = label
                        self.scrollBack = 0
                        self.syncView()
                        onSuccess?()
                    }
                },
                onLoginRefused: { [weak self] in
                    Task { @MainActor [weak self] in
                        self?.loginRefused = true
                    }
                },
                onDisconnected: { [weak self] reason in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        let wasConnected = self.sshLabel != nil
                        self.isConnecting = false
                        self.sshLabel = nil
                        self.remoteTitle = nil
                        if wasConnected {
                            self.bridge.feed(Self.resetAfterSsh)
                        }
                        self.bridge.feed("\(reason)\r\n")
                        self.writeLocalPrompt(freshLine: false)
                        self.syncView()
                    }
                }
            )
        }
    }

    func formatPaste(_ text: String) -> String {
        bridge.formatPaste(text)
    }

    func disconnectSsh() {
        endedByUser = true
        Task {
            await sshManager.disconnect()
        }
    }

    func sendRawToSsh(_ text: String) {
        guard isSshConnected, !text.isEmpty else { return }
        let bytes = Array(text.utf8)
        Task {
            await sshManager.sendBytes(bytes)
        }
    }

    func sendRawBytesToSsh(_ bytes: [UInt8]) {
        guard isSshConnected, !bytes.isEmpty else { return }
        Task {
            await sshManager.sendBytes(bytes)
        }
    }

    func close() {
        Task {
            await sshManager.disconnect(silent: true)
        }
    }

    private func confirmHostKey(title: String, message: String) async -> Bool {
        await withCheckedContinuation { continuation in
            pendingHostKeyPrompt = HostKeyPrompt(title: title, message: message) { trusted in
                self.pendingHostKeyPrompt = nil
                continuation.resume(returning: trusted)
            }
        }
    }
}
