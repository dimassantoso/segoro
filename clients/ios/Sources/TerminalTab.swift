import Foundation

/// One terminal tab: its own Rust emulator, input line and suggestions.
final class TerminalTab: ObservableObject, Identifiable {
    static let cols = 48
    static let rows = 24

    let id = UUID()
    let bridge = SegoroCoreBridge(cols: TerminalTab.cols, rows: TerminalTab.rows)
    @Published var screenText = ""
    @Published var currentLine = ""
    @Published var historyIdx = -1
    @Published var suggestions: [AutocompleteItem] = []
    @Published var safetyWarning: SafetyWarning?

    init() {
        bridge.feed("segoro ~ $ ")
        syncView()
    }

    func syncView() {
        screenText = bridge.visibleText()
    }
}
