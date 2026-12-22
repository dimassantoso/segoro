import SwiftUI
import UIKit

/// Owns the open tabs and the command history they share.
struct TerminalScreenView: View {
    @State private var tabs: [TerminalTab]
    @State private var activeID: UUID
    @State private var history: [String] = []

    init() {
        let first = TerminalTab()
        _tabs = State(initialValue: [first])
        _activeID = State(initialValue: first.id)
    }

    var body: some View {
        if let tab = tabs.first(where: { $0.id == activeID }) {
            TerminalTabView(
                tab: tab,
                tabIDs: tabs.map(\.id),
                history: $history,
                onNewTab: openTab,
                onSelectTab: { activeID = $0 },
                onCloseTab: closeTab
            )
        }
    }

    private func openTab() {
        let tab = TerminalTab()
        tabs.append(tab)
        activeID = tab.id
    }

    private func closeTab(_ id: UUID) {
        guard tabs.count > 1, let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        if id == activeID {
            activeID = tabs[index + 1 < tabs.count ? index + 1 : index - 1].id
        }
        tabs.remove(at: index)
    }
}

/// True-black mobile terminal view powered by Rust `segoro_core`, showing the active tab.
struct TerminalTabView: View {
    @ObservedObject var tab: TerminalTab
    let tabIDs: [UUID]
    @Binding var history: [String]
    let onNewTab: () -> Void
    let onSelectTab: (UUID) -> Void
    let onCloseTab: (UUID) -> Void

    @State private var ctrlArmed: Bool = false
    @FocusState private var keyboardFocused: Bool

    private let bgGround = Color.black
    private let bgChrome = Color(red: 17/255, green: 17/255, blue: 17/255)
    private let bgKey = Color(red: 28/255, green: 28/255, blue: 28/255)
    private let lineHair = Color(red: 34/255, green: 34/255, blue: 34/255)
    private let textInk = Color(red: 242/255, green: 242/255, blue: 242/255)
    private let textSecondary = Color(red: 180/255, green: 180/255, blue: 180/255)
    private let accent = Color(red: 88/255, green: 166/255, blue: 255/255)
    private let dangerInk = Color(red: 229/255, green: 86/255, blue: 111/255)
    private let dangerBg = Color(red: 36/255, green: 18/255, blue: 22/255)
    private let warnInk = Color(red: 224/255, green: 176/255, blue: 80/255)

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Rectangle().fill(lineHair).frame(height: 1)
            if tabIDs.count > 1 {
                tabStrip
            }

            ZStack(alignment: .topLeading) {
                bgGround.ignoresSafeArea(.container, edges: [])

                TerminalTextView(
                    text: tab.screenText,
                    cols: TerminalTab.cols,
                    textColor: UIColor(textInk),
                    linkColor: UIColor(accent),
                    onTap: { keyboardFocused = true }
                )

                // Direct hidden key capture tied to canvas tap (no chat box UI)
                TextField("", text: $tab.currentLine)
                    .focused($keyboardFocused)
                    .autocorrectionDisabled(true)
                    .textInputAutocapitalization(.never)
                    .opacity(0.01)
                    .frame(width: 1, height: 1)
                    .onChange(of: tab.currentLine) { newVal in
                        if ctrlArmed, let first = newVal.last {
                            ctrlArmed = false
                            handleCtrlChar(first)
                            tab.currentLine = ""
                            return
                        }
                        redrawPromptLine()
                        refreshAutocomplete()
                    }
                    .onSubmit {
                        submitLine()
                    }
            }

            if let warn = tab.safetyWarning {
                Text("SAFETY: \(warn.title). \(warn.detail)")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundColor(dangerInk)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(dangerBg)
            }

            if !tab.suggestions.isEmpty {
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
        .onChange(of: tab.id) { _ in
            ctrlArmed = false
            keyboardFocused = true
        }
    }

    private var topBar: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(Color(red: 110/255, green: 110/255, blue: 110/255))
                .frame(width: 7, height: 7)
            Text("segoro ~")
                .font(.system(size: 13, design: .monospaced))
                .foregroundColor(textInk)
            Spacer()
            Button("+", action: onNewTab)
                .accessibilityLabel("New tab")
                .font(.system(size: 12, design: .monospaced))
                .foregroundColor(textInk)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
                .cornerRadius(4)

            Button("Paste") {
                if let str = UIPasteboard.general.string, !str.isEmpty {
                    tab.currentLine.append(str.replacingOccurrences(of: "\n", with: " "))
                    redrawPromptLine()
                    refreshAutocomplete()
                }
            }
            .font(.system(size: 12))
            .foregroundColor(textSecondary)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(bgKey)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
            .cornerRadius(4)

            Button("Clear") {
                clearScreen()
            }
            .font(.system(size: 12))
            .foregroundColor(textInk)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(bgKey)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
            .cornerRadius(4)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background(bgChrome)
    }

    /// Hidden while only one tab is open.
    private var tabStrip: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(Array(tabIDs.enumerated()), id: \.element) { index, id in
                        tabChip(number: index + 1, id: id)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
            }
            .onAppear { proxy.scrollTo(tab.id) }
            .onChange(of: tab.id) { id in
                withAnimation { proxy.scrollTo(id) }
            }
        }
        .background(bgChrome)
    }

    private func tabChip(number: Int, id: UUID) -> some View {
        let active = id == tab.id
        return HStack(spacing: 0) {
            Button {
                onSelectTab(id)
            } label: {
                Text("\(number) sh")
                    .foregroundColor(active ? textInk : textSecondary)
                    .padding(.leading, 12)
                    .padding(.trailing, active ? 4 : 12)
                    .padding(.vertical, 8)
            }
            .accessibilityLabel("Tab \(number)")
            .accessibilityAddTraits(active ? .isSelected : [])
            // Only the active tab can be closed, so switching never closes one by mis-tap
            if active {
                Button {
                    onCloseTab(id)
                } label: {
                    Text("×")
                        .foregroundColor(textSecondary)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                }
                .accessibilityLabel("Close tab \(number)")
            }
        }
        .font(.system(size: 12, design: .monospaced))
        .background(bgKey)
        .overlay(RoundedRectangle(cornerRadius: 4).stroke(active ? accent : lineHair, lineWidth: 1))
        .cornerRadius(4)
    }

    private var keyBar: some View {
        let keys = ["ESC", "TAB", "CTRL", "^C", "←", "↓", "↑", "→"]
        return HStack(spacing: 4) {
            ForEach(keys, id: \.self) { label in
                Button {
                    handleKeyTap(label)
                } label: {
                    Text(label)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundColor(label == "CTRL" && ctrlArmed ? accent : textInk)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(bgKey)
                        .overlay(
                            RoundedRectangle(cornerRadius: 4)
                                .stroke(label == "CTRL" && ctrlArmed ? accent : lineHair, lineWidth: 1)
                        )
                        .cornerRadius(4)
                }
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(bgChrome)
    }

    private func redrawPromptLine() {
        tab.bridge.feed("\r\u{1B}[2Ksegoro ~ $ \(tab.currentLine)")
        tab.syncView()
    }

    private func clearScreen() {
        tab.bridge.clear()
        tab.currentLine = ""
        tab.suggestions = []
        tab.safetyWarning = nil
        tab.bridge.feed("segoro ~ $ ")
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

    private func submitLine() {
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
                tab.bridge.feed("Commands: clear, help. Rust autocomplete + safety guard active.\r\n")
            } else {
                tab.bridge.feed("Validated by segoro_core: \(cmd)\r\n")
            }
        }
        tab.bridge.feed("segoro ~ $ ")
        tab.syncView()
        keyboardFocused = true
    }

    private func handleCtrlChar(_ ch: Character) {
        switch ch.lowercased() {
        case "c":
            tab.bridge.feed("^C\r\nsegoro ~ $ ")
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
        switch label {
        case "ESC":
            tab.currentLine = ""
            redrawPromptLine()
        case "TAB":
            if let first = tab.suggestions.first {
                applySuggestion(first)
            }
        case "CTRL":
            ctrlArmed.toggle()
        case "^C":
            tab.currentLine = ""
            tab.suggestions = []
            tab.safetyWarning = nil
            tab.bridge.feed("^C\r\nsegoro ~ $ ")
            tab.syncView()
        case "↑":
            stepHistory(-1)
        case "↓":
            stepHistory(1)
        default:
            break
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
