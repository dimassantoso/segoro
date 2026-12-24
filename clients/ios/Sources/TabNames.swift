import Foundation

/// Works out what a tab is called when the user has not named it.
enum TabNames {
    private static let maxCustomLength = 40
    private static let maxChipLength = 20

    /// Title the emulator starts with, before any program has set one.
    private static let unsetTitle = "zsh"

    /// Cleans a name the user typed. Nil means "go back to the automatic name".
    static func custom(_ raw: String) -> String? {
        let name = String(clean(raw).prefix(maxCustomLength)).trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? nil : name
    }

    static func ssh(savedLabel: String?, target: SshTarget, title: String?) -> String {
        let saved = savedLabel.flatMap {
            $0.trimmingCharacters(in: .whitespaces).isEmpty || $0 == target.display ? nil : $0
        }
        let cleaned = clean(title ?? "")
        if cleaned.isEmpty || cleaned == unsetTitle { return saved ?? target.display }
        guard let dir = promptDirectory(cleaned) else { return cleaned }
        return "\(saved ?? target.host):\(lastPart(dir))"
    }

    static func chip(_ name: String) -> String {
        guard name.count > maxChipLength else { return name }
        return name.prefix(maxChipLength - 1).trimmingCharacters(in: .whitespaces) + "…"
    }

    /// Directory part of the `user@host: dir` title most Linux shells set.
    private static func promptDirectory(_ title: String) -> String? {
        guard let range = title.range(of: #"^[^\s@:]+@[^\s:]+:\s*(?=\S)"#, options: .regularExpression) else {
            return nil
        }
        return String(title[range.upperBound...])
    }

    private static func lastPart(_ path: String) -> String {
        path.split(separator: "/").last.map(String.init) ?? "/"
    }

    private static func clean(_ raw: String) -> String {
        String(String.UnicodeScalarView(raw.unicodeScalars.filter { $0.properties.generalCategory != .control }))
            .trimmingCharacters(in: .whitespaces)
    }
}
