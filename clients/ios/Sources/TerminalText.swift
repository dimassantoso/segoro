import Foundation

/// Pure text logic for links and copying over terminal rows (UIKit-free, UTF-16 offsets).
/// `text` is the screen: rows with trailing spaces trimmed, joined by "\n".
enum TerminalText {
    struct Link: Equatable {
        let url: URL
        /// One range per screen row the link covers.
        let ranges: [NSRange]
    }

    private static let urlRegex = try! NSRegularExpression(
        pattern: "(?:https?://|www\\.)[^\\s<>\"'`{}|\\\\^\\u2500-\\u259F]+",
        options: [.caseInsensitive]
    )

    private static func isBlockArt(_ scalar: Unicode.Scalar) -> Bool {
        (0x2500...0x259F).contains(scalar.value)
    }

    /// True when `row` fills the grid to the last column and its text carries on in `next`.
    private static func continues(_ row: String, _ next: String, cols: Int) -> Bool {
        guard row.unicodeScalars.count >= cols,
              let last = row.unicodeScalars.last, let first = next.unicodeScalars.first else { return false }
        return last != " " && first != " " && !isBlockArt(last) && !isBlockArt(first)
    }

    static func links(in text: String, cols: Int) -> [Link] {
        let rows = text.components(separatedBy: "\n")
        var result: [Link] = []
        var rowStart = 0 // offset of rows[index] in text
        var index = 0
        while index < rows.count {
            // Join soft-wrapped rows, remembering where each one sits in `line` and in `text`
            var line = ""
            var pieces: [(lineStart: Int, textStart: Int, length: Int)] = []
            while true {
                let length = rows[index].utf16.count
                pieces.append((line.utf16.count, rowStart, length))
                line += rows[index]
                rowStart += length + 1
                index += 1
                guard index < rows.count, continues(rows[index - 1], rows[index], cols: cols) else { break }
            }
            let full = NSRange(location: 0, length: line.utf16.count)
            for match in urlRegex.matches(in: line, range: full) {
                let raw = trimURL((line as NSString).substring(with: match.range))
                let lower = raw.lowercased()
                guard lower != "http://", lower != "https://", lower != "www",
                      let url = URL(string: lower.hasPrefix("www.") ? "https://" + raw : raw),
                      url.host != nil else { continue }
                let found = NSRange(location: match.range.location, length: raw.utf16.count)
                let ranges = pieces.compactMap { piece -> NSRange? in
                    let part = NSIntersectionRange(found, NSRange(location: piece.lineStart, length: piece.length))
                    guard part.length > 0 else { return nil }
                    return NSRange(location: piece.textStart + part.location - piece.lineStart, length: part.length)
                }
                result.append(Link(url: url, ranges: ranges))
            }
        }
        return result
    }

    /// Drop sentence punctuation and closing brackets that were not opened inside the URL.
    private static func trimURL(_ raw: String) -> String {
        var s = raw
        while let c = s.last {
            let drop: Bool
            switch c {
            case ")": drop = s.filter { $0 == ")" }.count > s.filter { $0 == "(" }.count
            case "]": drop = s.filter { $0 == "]" }.count > s.filter { $0 == "[" }.count
            default: drop = ".,;:!?*".contains(c)
            }
            if !drop { break }
            s.removeLast()
        }
        return s
    }

    /// Text to copy for a selection, with soft-wrapped rows joined back together.
    static func copyText(from text: String, range: NSRange, cols: Int) -> String {
        let rows = text.components(separatedBy: "\n")
        var out = ""
        var rowStart = 0
        for (i, row) in rows.enumerated() {
            let length = row.utf16.count
            let part = NSIntersectionRange(range, NSRange(location: rowStart, length: length))
            if part.length > 0 {
                out += (row as NSString).substring(with: NSRange(location: part.location - rowStart, length: part.length))
            }
            let newline = rowStart + length
            if NSLocationInRange(newline, range), i + 1 < rows.count, !continues(row, rows[i + 1], cols: cols) {
                out += "\n"
            }
            rowStart = newline + 1
        }
        return out
    }
}
