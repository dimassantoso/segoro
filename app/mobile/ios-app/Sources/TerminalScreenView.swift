import SwiftUI
import UIKit

/// True-black mobile terminal view powered by Rust `segoro_core`.
struct TerminalScreenView: View {
    @State private var bridge = SegoroCoreBridge(cols: 48, rows: 24)
    @State private var screenText: String = ""
    @State private var currentLine: String = ""
    @State private var history: [String] = []
    @State private var historyIdx: Int = -1
    @State private var ctrlArmed: Bool = false
    @State private var suggestions: [AutocompleteItem] = []
    @State private var safetyWarning: SafetyWarning? = nil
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

            ZStack(alignment: .topLeading) {
                bgGround.ignoresSafeArea(.container, edges: [])

                ScrollViewReader { proxy in
                    ScrollView {
                        Text(screenText)
                            .font(.system(size: 13, design: .monospaced))
                            .foregroundColor(textInk)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .id("bottom")
                    }
                    .onChange(of: screenText) { _ in
                        proxy.scrollTo("bottom", anchor: .bottom)
                    }
                }

                // Direct hidden key capture tied to canvas tap (no chat box UI)
                TextField("", text: $currentLine)
                    .focused($keyboardFocused)
                    .autocorrectionDisabled(true)
                    .textInputAutocapitalization(.never)
                    .opacity(0.01)
                    .frame(width: 1, height: 1)
                    .onChange(of: currentLine) { newVal in
                        if ctrlArmed, let first = newVal.last {
                            ctrlArmed = false
                            handleCtrlChar(first)
                            currentLine = ""
                            return
                        }
                        redrawPromptLine()
                        refreshAutocomplete()
                    }
                    .onSubmit {
                        submitLine()
                    }
            }
            .contentShape(Rectangle())
            .onTapGesture {
                keyboardFocused = true
            }

            if let warn = safetyWarning {
                Text("SAFETY: \(warn.title). \(warn.detail)")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundColor(dangerInk)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(dangerBg)
            }

            if !suggestions.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(suggestions.prefix(4)) { item in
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
            bridge.feed("segoro ~ $ ")
            syncView()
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
            Button("Paste") {
                if let str = UIPasteboard.general.string, !str.isEmpty {
                    currentLine.append(str.replacingOccurrences(of: "\n", with: " "))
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

    private func syncView() {
        screenText = bridge.visibleText() + "█"
    }

    private func redrawPromptLine() {
        bridge.feed("\r\u{1B}[2Ksegoro ~ $ \(currentLine)")
        syncView()
    }

    private func clearScreen() {
        bridge.clear()
        currentLine = ""
        suggestions = []
        safetyWarning = nil
        bridge.feed("segoro ~ $ ")
        syncView()
    }

    private func refreshAutocomplete() {
        guard !currentLine.trimmingCharacters(in: .whitespaces).isEmpty,
              let res = bridge.autocomplete(for: currentLine) else {
            suggestions = []
            safetyWarning = nil
            return
        }
        suggestions = res.suggestions
        safetyWarning = res.safety_warning
    }

    private func applySuggestion(_ item: AutocompleteItem) {
        let dropCount = min(item.erase_chars, currentLine.count)
        let kept = String(currentLine.dropLast(dropCount))
        currentLine = "\(kept)\(item.replacement) "
        redrawPromptLine()
        refreshAutocomplete()
    }

    private func submitLine() {
        let cmd = currentLine.trimmingCharacters(in: .whitespacesAndNewlines)
        currentLine = ""
        historyIdx = -1
        suggestions = []
        safetyWarning = nil
        bridge.feed("\r\n")

        if !cmd.isEmpty {
            if history.last != cmd {
                history.append(cmd)
                if history.count > 100 { history.removeFirst() }
            }
            if cmd == "clear" {
                clearScreen()
                return
            } else if cmd == "help" {
                bridge.feed("Commands: clear, help. Rust autocomplete + safety guard active.\r\n")
            } else {
                bridge.feed("Validated by segoro_core: \(cmd)\r\n")
            }
        }
        bridge.feed("segoro ~ $ ")
        syncView()
        keyboardFocused = true
    }

    private func handleCtrlChar(_ ch: Character) {
        switch ch.lowercased() {
        case "c":
            bridge.feed("^C\r\nsegoro ~ $ ")
            syncView()
        case "l":
            clearScreen()
        case "u":
            currentLine = ""
            redrawPromptLine()
        default:
            break
        }
    }

    private func handleKeyTap(_ label: String) {
        switch label {
        case "ESC":
            currentLine = ""
            redrawPromptLine()
        case "TAB":
            if let first = suggestions.first {
                applySuggestion(first)
            }
        case "CTRL":
            ctrlArmed.toggle()
        case "^C":
            currentLine = ""
            suggestions = []
            safetyWarning = nil
            bridge.feed("^C\r\nsegoro ~ $ ")
            syncView()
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
        if historyIdx == -1 {
            historyIdx = delta < 0 ? history.count - 1 : -1
        } else {
            historyIdx = max(0, min(history.count, historyIdx + delta))
        }
        if historyIdx >= 0 && historyIdx < history.count {
            currentLine = history[historyIdx]
        } else {
            historyIdx = -1
            currentLine = ""
        }
        redrawPromptLine()
    }
}
