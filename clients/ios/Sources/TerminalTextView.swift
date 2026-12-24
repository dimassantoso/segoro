import SwiftUI
import UIKit

/// Native terminal canvas rendering ANSI-colored `ParsedFrame` output with text selection,
/// tappable links, pinch-to-zoom font sizing, dynamic PTY grid sizing, and SGR mouse taps.
struct TerminalTextView: UIViewRepresentable {
    let frame: ParsedFrame?
    let fontSize: CGFloat
    let scrollBack: Int
    let searchHits: [SearchHit]
    let activeSearchIndex: Int
    let linkColor: UIColor
    let onTap: () -> Void
    let onMouseTap: (_ col1: Int, _ row1: Int, _ sgr: Bool) -> Void
    let onAltScroll: (_ ticks: Int, _ col1: Int, _ row1: Int) -> Void
    let onFontSizeChanged: (CGFloat) -> Void
    let onGridResize: (_ cols: Int, _ rows: Int) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> SelectableTerminalView {
        let view = SelectableTerminalView()
        view.isEditable = false
        view.isSelectable = true
        view.backgroundColor = .black
        view.alwaysBounceVertical = true
        view.textContainerInset = UIEdgeInsets(top: 10, left: 10, bottom: 10, right: 10)
        view.textContainer.lineFragmentPadding = 0
        view.linkTextAttributes = [
            .underlineStyle: NSUnderlineStyle.single.rawValue,
            .underlineColor: linkColor
        ]

        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handleTap(_:)))
        tap.delegate = context.coordinator
        tap.cancelsTouchesInView = false
        view.addGestureRecognizer(tap)

        let pinch = UIPinchGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handlePinch(_:)))
        view.addGestureRecognizer(pinch)

        let pan = UIPanGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handlePan(_:)))
        pan.delegate = context.coordinator
        view.addGestureRecognizer(pan)

        return view
    }

    func updateUIView(_ view: SelectableTerminalView, context: Context) {
        context.coordinator.onTap = onTap
        context.coordinator.onMouseTap = onMouseTap
        context.coordinator.onAltScroll = onAltScroll
        context.coordinator.onFontSizeChanged = onFontSizeChanged
        context.coordinator.baseFontSize = fontSize
        context.coordinator.currentFrame = frame
        context.coordinator.currentScrollBack = scrollBack

        view.onBoundsChanged = { size in
            recomputeGrid(size: size, fontSize: fontSize, view: view)
        }
        recomputeGrid(size: view.bounds.size, fontSize: fontSize, view: view)

        guard let frame else { return }
        view.backgroundColor = frame.defaultBgColor
        view.cols = frame.cols

        let renderKey = RenderKey(
            frame: frame,
            fontSize: fontSize,
            scrollBack: scrollBack,
            searchHits: searchHits,
            activeSearchIndex: activeSearchIndex
        )
        guard view.lastRenderKey != renderKey else { return }
        // Don't clobber active user text selection mid-stream
        if view.selectedRange.length > 0 { return }
        view.lastRenderKey = renderKey

        let built = FrameParser.attributedString(
            from: frame,
            fontSize: fontSize,
            scrollBack: scrollBack,
            searchHits: searchHits,
            activeSearchIndex: activeSearchIndex
        )
        view.screenText = built.plain
        view.attributedText = built.attributed
        if scrollBack == 0 && built.attributed.length > 0 {
            view.scrollRangeToVisible(NSRange(location: built.attributed.length - 1, length: 1))
        }
    }

    private func recomputeGrid(size: CGSize, fontSize: CGFloat, view: SelectableTerminalView) {
        guard size.width > 40, size.height > 40 else { return }
        let font = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let charW = max(1, ("M" as NSString).size(withAttributes: [.font: font]).width)
        let lineH = max(1, font.lineHeight * 1.05)
        let inset = view.textContainerInset
        let usableW = max(1, size.width - inset.left - inset.right)
        let usableH = max(1, size.height - inset.top - inset.bottom)
        let cols = max(20, min(200, Int(floor(usableW / charW))))
        let rows = max(8, min(120, Int(floor(usableH / lineH))))
        if cols != view.lastReportedCols || rows != view.lastReportedRows {
            view.lastReportedCols = cols
            view.lastReportedRows = rows
            DispatchQueue.main.async {
                onGridResize(cols, rows)
            }
        }
    }

    struct RenderKey: Equatable {
        let frame: ParsedFrame
        let fontSize: CGFloat
        let scrollBack: Int
        let searchHits: [SearchHit]
        let activeSearchIndex: Int
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var onTap: () -> Void = {}
        var onMouseTap: (_ col1: Int, _ row1: Int, _ sgr: Bool) -> Void = { _, _, _ in }
        var onAltScroll: (_ ticks: Int, _ col1: Int, _ row1: Int) -> Void = { _, _, _ in }
        var onFontSizeChanged: (CGFloat) -> Void = { _ in }
        var baseFontSize: CGFloat = 13
        var pinchStartFontSize: CGFloat = 13
        var panAccumY: CGFloat = 0
        var currentFrame: ParsedFrame?
        var currentScrollBack: Int = 0

        @objc func handleTap(_ gesture: UITapGestureRecognizer) {
            guard let view = gesture.view as? SelectableTerminalView else { return }
            if view.selectedRange.length > 0 {
                view.selectedRange = NSRange(location: 0, length: 0)
                return
            }
            let pt = gesture.location(in: view)
            if view.isLink(at: pt) { return }

            if let f = currentFrame, f.mouseMode > 0, currentScrollBack == 0 {
                let font = UIFont.monospacedSystemFont(ofSize: baseFontSize, weight: .regular)
                let charW = max(1, ("M" as NSString).size(withAttributes: [.font: font]).width)
                let lineH = max(1, font.lineHeight)
                let col1 = max(1, min(f.cols, Int(floor((pt.x - view.textContainerInset.left) / charW)) + 1))
                let row1 = max(1, min(f.rows, Int(floor((pt.y - view.textContainerInset.top) / lineH)) + 1))
                onMouseTap(col1, row1, f.mouseMode == 2)
                return
            }
            onTap()
        }

        @objc func handlePinch(_ gesture: UIPinchGestureRecognizer) {
            switch gesture.state {
            case .began:
                pinchStartFontSize = baseFontSize
            case .changed:
                let next = max(10, min(18, (pinchStartFontSize * gesture.scale * 2).rounded() / 2))
                if abs(next - baseFontSize) >= 0.5 {
                    baseFontSize = next
                    onFontSizeChanged(next)
                }
            default:
                break
            }
        }

        @objc func handlePan(_ gesture: UIPanGestureRecognizer) {
            guard let view = gesture.view as? SelectableTerminalView,
                  let f = currentFrame,
                  currentScrollBack == 0,
                  f.mouseMode > 0 || f.altScreen,
                  view.selectedRange.length == 0 else {
                panAccumY = 0
                return
            }
            if gesture.state == .began {
                panAccumY = 0
                return
            }
            guard gesture.state == .changed else {
                panAccumY = 0
                return
            }
            let dy = gesture.translation(in: view).y
            gesture.setTranslation(.zero, in: view)
            let font = UIFont.monospacedSystemFont(ofSize: baseFontSize, weight: .regular)
            let charW = max(1, ("M" as NSString).size(withAttributes: [.font: font]).width)
            let lineH = max(12, font.lineHeight)
            panAccumY += dy
            let ticks = Int(panAccumY / lineH)
            if ticks != 0 {
                panAccumY -= CGFloat(ticks) * lineH
                let pt = gesture.location(in: view)
                let col1 = max(1, min(f.cols, Int(floor((pt.x - view.textContainerInset.left) / charW)) + 1))
                let row1 = max(1, min(f.rows, Int(floor((pt.y - view.textContainerInset.top) / lineH)) + 1))
                onAltScroll(ticks, col1, row1)
            }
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
    var lastRenderKey: TerminalTextView.RenderKey?
    var lastReportedCols = 0
    var lastReportedRows = 0
    var onBoundsChanged: ((CGSize) -> Void)?

    override func layoutSubviews() {
        super.layoutSubviews()
        onBoundsChanged?(bounds.size)
    }

    /// Copy without line breaks inside soft-wrapped lines.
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
