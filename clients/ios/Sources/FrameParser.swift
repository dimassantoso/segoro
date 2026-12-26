import UIKit

struct RenderRun: Equatable {
    let text: String
    let fg: UInt32
    let bg: UInt32
    let flags: UInt8
}

struct ParsedFrame: Equatable {
    let cols: Int
    let rows: Int
    let cursorCol: Int
    let cursorRow: Int
    let cursorVisible: Bool
    let scrollbackLen: Int
    let altScreen: Bool
    let mouseMode: Int
    let defaultBgHex: UInt32
    let appCursorKeys: Bool
    let bracketedPaste: Bool
    let bellCount: UInt64
    let title: String
    let lines: [[RenderRun]]

    var defaultBgColor: UIColor {
        FrameParser.uiColor(fromRGB: defaultBgHex)
    }

    var plainText: String {
        lines.map { runs in
            let joined = runs.map(\.text).joined()
            return joined.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
        }.joined(separator: "\n")
    }
}

/// Decodes the compact ANSI frame wire format produced by `crates/segoro-core/src/ffi/frame.rs`.
enum FrameParser {
    private static let defaultFgRGB: UInt32 = 0xF2F2F2
    private static let defaultBgRGB: UInt32 = 0x000000
    private static let accentCursorColor = UIColor(red: 88/255, green: 166/255, blue: 255/255, alpha: 1)
    private static let hitHighlightColor = UIColor(red: 224/255, green: 176/255, blue: 80/255, alpha: 0.35)
    private static let activeHitHighlightColor = UIColor(red: 88/255, green: 166/255, blue: 255/255, alpha: 0.55)

    static func parse(_ encoded: String) -> ParsedFrame? {
        guard let firstNl = encoded.firstIndex(of: "\n") else { return nil }
        let headerParts = encoded[..<firstNl].split(separator: ",", omittingEmptySubsequences: false)
        guard headerParts.count >= 7,
              let cols = Int(headerParts[0]),
              let rows = Int(headerParts[1]) else {
            return nil
        }
        let cursorCol = Int(headerParts[2]) ?? 0
        let cursorRow = Int(headerParts[3]) ?? 0
        let cursorVisible = headerParts[4] == "1"
        let scrollbackLen = Int(headerParts[5]) ?? 0
        let altScreen = headerParts[6] == "1"
        let mouseMode = headerParts.count > 7 ? (Int(headerParts[7]) ?? 0) : 0
        let defaultBgHex = headerParts.count > 8
            ? (UInt32(headerParts[8], radix: 16) ?? defaultBgRGB)
            : defaultBgRGB
        let modeFlags = headerParts.count > 9 ? (UInt8(headerParts[9]) ?? 0) : 0
        let appCursorKeys = (modeFlags & 1) != 0
        let bracketedPaste = (modeFlags & 2) != 0
        let bellCount = headerParts.count > 10 ? (UInt64(headerParts[10]) ?? 0) : 0
        let title: String
        if headerParts.count > 11, !headerParts[11].isEmpty,
           let data = Data(base64Encoded: String(headerParts[11])),
           let decoded = String(data: data, encoding: .utf8) {
            title = decoded
        } else {
            title = ""
        }

        var lines: [[RenderRun]] = []
        lines.reserveCapacity(rows)
        var pos = encoded.index(after: firstNl)
        for _ in 0..<rows {
            if pos >= encoded.endIndex {
                lines.append([])
                continue
            }
            let nl = encoded[pos...].firstIndex(of: "\n") ?? encoded.endIndex
            let lineSlice = encoded[pos..<nl]
            lines.append(parseRuns(lineSlice, defaultBg: defaultBgHex))
            pos = nl < encoded.endIndex ? encoded.index(after: nl) : encoded.endIndex
        }

        return ParsedFrame(
            cols: cols,
            rows: rows,
            cursorCol: cursorCol,
            cursorRow: cursorRow,
            cursorVisible: cursorVisible,
            scrollbackLen: scrollbackLen,
            altScreen: altScreen,
            mouseMode: mouseMode,
            defaultBgHex: defaultBgHex,
            appCursorKeys: appCursorKeys,
            bracketedPaste: bracketedPaste,
            bellCount: bellCount,
            title: title,
            lines: lines
        )
    }

    private static func parseRuns(_ line: Substring, defaultBg: UInt32) -> [RenderRun] {
        guard !line.isEmpty else { return [] }
        var runs: [RenderRun] = []
        var fg = defaultFgRGB
        var bg = defaultBg
        var flags: UInt8 = 0
        var idx = line.startIndex

        while idx < line.endIndex {
            if line[idx] == "\u{01}" {
                let afterStart = line.index(after: idx)
                if let endStyle = line[afterStart...].firstIndex(of: "\u{02}") {
                    let spec = line[afterStart..<endStyle]
                    let parts = spec.split(separator: ",", omittingEmptySubsequences: false)
                    if parts.count == 3 {
                        fg = UInt32(parts[0], radix: 16) ?? fg
                        bg = UInt32(parts[1], radix: 16) ?? bg
                        flags = UInt8(parts[2]) ?? flags
                    }
                    idx = line.index(after: endStyle)
                    continue
                }
            }
            let nextStyle = line[idx...].firstIndex(of: "\u{01}") ?? line.endIndex
            if nextStyle > idx {
                runs.append(RenderRun(text: String(line[idx..<nextStyle]), fg: fg, bg: bg, flags: flags))
            }
            idx = nextStyle
        }
        return runs
    }

    static func uiColor(fromRGB rgb: UInt32, dim: Bool = false) -> UIColor {
        let factor: CGFloat = dim ? (2.0 / 3.0) : 1.0
        let r = CGFloat((rgb >> 16) & 0xFF) / 255.0 * factor
        let g = CGFloat((rgb >> 8) & 0xFF) / 255.0 * factor
        let b = CGFloat(rgb & 0xFF) / 255.0 * factor
        return UIColor(red: r, green: g, blue: b, alpha: 1.0)
    }

    /// Build a colored NSAttributedString from a parsed frame, with cursor block, search highlights, and links.
    static func attributedString(
        from frame: ParsedFrame,
        fontSize: CGFloat,
        scrollBack: Int,
        searchHits: [SearchHit],
        activeSearchIndex: Int
    ) -> (attributed: NSAttributedString, plain: String) {
        let regularFont = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let boldFont = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .bold)
        let defaultBg = frame.defaultBgColor

        let result = NSMutableAttributedString()
        var plainRows: [String] = []
        plainRows.reserveCapacity(frame.rows)

        // Track UTF-16 start offset of each rendered row for cursor / search / link overlays.
        var rowOffsets: [Int] = []
        var rowLengths: [Int] = []
        rowOffsets.reserveCapacity(frame.rows)
        rowLengths.reserveCapacity(frame.rows)

        let lastNonEmptyRow: Int = {
            var last = frame.cursorVisible ? frame.cursorRow : 0
            for r in (0..<frame.rows).reversed() {
                if let runs = frame.lines[safe: r], runs.contains(where: { $0.text.contains(where: { $0 != " " }) }) {
                    last = max(last, r)
                    break
                }
            }
            return min(last, max(0, frame.rows - 1))
        }()

        let rowCountToRender = frame.altScreen ? frame.rows : (lastNonEmptyRow + 1)
        let startAbsLine = frame.altScreen ? 0 : max(0, frame.scrollbackLen - scrollBack)

        for r in 0..<rowCountToRender {
            let rowStart = result.length
            let runs = frame.lines[safe: r] ?? []

            // Keep trailing spaces up to cursor column on the cursor row so the block cursor renders accurately.
            let fullRowStr = runs.map(\.text).joined()
            let trimmedRow = fullRowStr.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
            let neededCols: Int
            if frame.cursorVisible && r == frame.cursorRow {
                neededCols = max(trimmedRow.count, min(frame.cols, frame.cursorCol + 1))
            } else if frame.altScreen {
                neededCols = fullRowStr.count
            } else {
                neededCols = trimmedRow.count
            }

            var emittedCols = 0
            var rowPlain = ""
            for run in runs {
                guard emittedCols < neededCols else { break }
                let remaining = neededCols - emittedCols
                let slice = run.text.count <= remaining ? run.text : String(run.text.prefix(remaining))
                let isBold = (run.flags & 1) != 0
                let isDim = (run.flags & 2) != 0
                let isUnderline = (run.flags & 4) != 0

                var attrs: [NSAttributedString.Key: Any] = [
                    .font: isBold ? boldFont : regularFont,
                    .foregroundColor: uiColor(fromRGB: run.fg, dim: isDim)
                ]
                if run.bg != frame.defaultBgHex {
                    attrs[.backgroundColor] = uiColor(fromRGB: run.bg)
                }
                if isUnderline {
                    attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
                }
                let renderedSlice = sanitizeMonochromeGlyphs(slice)
                result.append(NSAttributedString(string: renderedSlice, attributes: attrs))
                rowPlain += slice
                emittedCols += slice.count
            }

            if emittedCols < neededCols {
                let pad = String(repeating: " ", count: neededCols - emittedCols)
                result.append(NSAttributedString(string: pad, attributes: [
                    .font: regularFont,
                    .foregroundColor: uiColor(fromRGB: defaultFgRGB)
                ]))
                rowPlain += pad
            }

            let rowLen = result.length - rowStart
            rowOffsets.append(rowStart)
            rowLengths.append(rowLen)
            plainRows.append(rowPlain)

            // Search highlight overlay for this row
            if !searchHits.isEmpty {
                let absLine = startAbsLine + r
                for (i, hit) in searchHits.enumerated() where hit.abs_line == absLine {
                    if hit.col < rowLen {
                        let safeLen = min(hit.len, rowLen - hit.col)
                        if safeLen > 0 {
                            let range = NSRange(location: rowStart + hit.col, length: safeLen)
                            let color = (i == activeSearchIndex) ? activeHitHighlightColor : hitHighlightColor
                            result.addAttribute(.backgroundColor, value: color, range: range)
                        }
                    }
                }
            }

            // Solid accent block cursor on the active cursor cell
            if frame.cursorVisible && r == frame.cursorRow && frame.cursorCol < rowLen {
                let cursorRange = NSRange(location: rowStart + frame.cursorCol, length: 1)
                result.addAttribute(.backgroundColor, value: accentCursorColor, range: cursorRange)
                result.addAttribute(.foregroundColor, value: defaultBg, range: cursorRange)
            }

            if r + 1 < rowCountToRender {
                result.append(NSAttributedString(string: "\n", attributes: [.font: regularFont]))
            }
        }

        let plain = plainRows.joined(separator: "\n")
        for link in TerminalText.links(in: plain, cols: frame.cols) {
            for range in link.ranges where range.location + range.length <= result.length {
                result.addAttribute(.link, value: link.url, range: range)
            }
        }

        return (result, plain)
    }

    /// Maps text-presentation media symbols (U+23F9/U+23FA) that iOS may render as Color Emoji
    /// into 1-to-1 UTF-16 monochrome geometric glyphs supported directly by SF Mono / Menlo.
    private static func sanitizeMonochromeGlyphs(_ text: String) -> String {
        guard text.unicodeScalars.contains(where: { $0.value == 0x23FA || $0.value == 0x23F9 }) else {
            return text
        }
        var out = String()
        out.reserveCapacity(text.count)
        for ch in text {
            switch ch {
            case "\u{23FA}": out.append("\u{25CF}")
            case "\u{23F9}": out.append("\u{25A0}")
            default: out.append(ch)
            }
        }
        return out
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
