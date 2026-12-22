import SwiftUI
import UIKit

/// Read-only terminal output with native text selection and tappable links.
struct TerminalTextView: UIViewRepresentable {
    static let cursor = "█"

    let text: String
    let cols: Int
    let textColor: UIColor
    let linkColor: UIColor
    /// Tap on plain text (not a link, no selection to dismiss).
    let onTap: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> SelectableTerminalView {
        let view = SelectableTerminalView()
        view.isEditable = false
        view.isSelectable = true
        view.backgroundColor = .clear
        view.alwaysBounceVertical = true
        view.textContainerInset = UIEdgeInsets(top: 10, left: 12, bottom: 10, right: 12)
        view.textContainer.lineFragmentPadding = 0
        view.linkTextAttributes = [
            .underlineStyle: NSUnderlineStyle.single.rawValue,
            .underlineColor: linkColor
        ]
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handleTap(_:)))
        tap.delegate = context.coordinator
        tap.cancelsTouchesInView = false
        view.addGestureRecognizer(tap)
        return view
    }

    func updateUIView(_ view: SelectableTerminalView, context: Context) {
        context.coordinator.onTap = onTap
        view.cols = cols
        guard view.screenText != text else { return }
        view.screenText = text

        let content = NSMutableAttributedString(string: text + Self.cursor, attributes: [
            .font: UIFont.monospacedSystemFont(ofSize: 13, weight: .regular),
            .foregroundColor: textColor
        ])
        for link in TerminalText.links(in: text, cols: cols) {
            for range in link.ranges {
                content.addAttribute(.link, value: link.url, range: range)
            }
        }
        view.attributedText = content
        view.scrollRangeToVisible(NSRange(location: content.length - 1, length: 1))
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var onTap: () -> Void = {}

        @objc func handleTap(_ gesture: UITapGestureRecognizer) {
            guard let view = gesture.view as? SelectableTerminalView else { return }
            if view.selectedRange.length > 0 {
                view.selectedRange = NSRange(location: 0, length: 0)
                return
            }
            if view.isLink(at: gesture.location(in: view)) { return }
            onTap()
        }

        func gestureRecognizer(
            _ gestureRecognizer: UIGestureRecognizer,
            shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
        ) -> Bool { true }
    }
}

final class SelectableTerminalView: UITextView {
    var screenText: String?
    var cols = 0

    /// Copy without the cursor block and without line breaks inside wrapped lines.
    override func copy(_ sender: Any?) {
        UIPasteboard.general.string = TerminalText.copyText(from: screenText ?? "", range: selectedRange, cols: cols)
    }

    func isLink(at point: CGPoint) -> Bool {
        guard let position = closestPosition(to: point),
              let range = tokenizer.rangeEnclosingPosition(position, with: .character, inDirection: .layout(.left))
        else { return false }
        let index = offset(from: beginningOfDocument, to: range.start)
        guard index < attributedText.length, firstRect(for: range).insetBy(dx: -4, dy: -4).contains(point) else { return false }
        return attributedText.attribute(.link, at: index, effectiveRange: nil) != nil
    }
}
