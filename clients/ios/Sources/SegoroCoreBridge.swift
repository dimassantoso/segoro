import Foundation
import SegoroCore

struct AutocompleteItem: Decodable, Identifiable {
    var id: String { "\(badge):\(label):\(replacement)" }
    let label: String
    let replacement: String
    let description: String
    let badge: String
    let erase_chars: Int
}

struct SafetyWarning: Decodable {
    let title: String
    let detail: String
}

struct AutocompleteResponse: Decodable {
    let ghost_suffix: String
    let safety_warning: SafetyWarning?
    let suggestions: [AutocompleteItem]
}

struct SearchHit: Decodable, Identifiable, Equatable {
    var id: String { "\(abs_line):\(col):\(len)" }
    let abs_line: Int
    let scroll_back: Int
    let row: Int
    let col: Int
    let len: Int
}

struct ParsedSshConfigForward: Decodable, Equatable {
    let local_port: Int
    let remote_host: String
    let remote_port: Int
}

struct ParsedSshConfigHost: Decodable, Equatable {
    let alias: String
    let hostname: String?
    let user: String?
    let port: Int
    let proxy_jump: String?
    let local_forwards: [ParsedSshConfigForward]
}

final class SegoroCoreBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handle: OpaquePointer?

    init(cols: Int = 52, rows: Int = 24) {
        self.handle = segoro_create(Int32(cols), Int32(rows))
    }

    deinit {
        lock.lock()
        defer { lock.unlock() }
        if let h = handle {
            segoro_destroy(h)
            handle = nil
        }
    }

    func feed(_ text: String) {
        guard !text.isEmpty else { return }
        feedBytes(Array(text.utf8))
    }

    func feedBytes(_ bytes: [UInt8]) {
        guard !bytes.isEmpty else { return }
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return }
        bytes.withUnsafeBufferPointer { buf in
            if let base = buf.baseAddress {
                segoro_feed_bytes(h, base, buf.count)
            }
        }
    }

    func resize(cols: Int, rows: Int) {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return }
        segoro_resize(h, Int32(cols), Int32(rows))
    }

    func clear() {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return }
        segoro_clear(h)
    }

    func renderFrame(scrollBack: Int = 0) -> String {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle, let ptr = segoro_render_frame(h, Int32(max(0, scrollBack))) else { return "" }
        defer { segoro_string_free(ptr) }
        return String(cString: ptr)
    }

    func visibleText() -> String {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle, let ptr = segoro_visible_text(h) else { return "" }
        defer { segoro_string_free(ptr) }
        return String(cString: ptr)
    }

    func takeClipboard() -> String? {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle, let ptr = segoro_take_clipboard(h) else { return nil }
        defer { segoro_string_free(ptr) }
        return String(cString: ptr)
    }

    func searchScrollback(query: String) -> [SearchHit] {
        guard !query.isEmpty else { return [] }
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return [] }
        return query.withCString { cstr in
            guard let ptr = segoro_search_scrollback_json(h, cstr) else { return [] }
            defer { segoro_string_free(ptr) }
            let jsonStr = String(cString: ptr)
            return (try? JSONDecoder().decode([SearchHit].self, from: Data(jsonStr.utf8))) ?? []
        }
    }

    @discardableResult
    func setProfile(index: Int) -> Bool {
        guard index >= 0 else { return false }
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return false }
        return segoro_set_profile(h, Int32(index)) == 1
    }

    static func profileNames() -> [String] {
        guard let ptr = segoro_profile_names_json() else { return ["True Black"] }
        defer { segoro_string_free(ptr) }
        let jsonStr = String(cString: ptr)
        let decoded = (try? JSONDecoder().decode([String].self, from: Data(jsonStr.utf8))) ?? []
        return decoded.isEmpty ? ["True Black"] : decoded
    }

    func autocomplete(for line: String) -> AutocompleteResponse? {
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return nil }
        return line.withCString { cstr in
            guard let ptr = segoro_autocomplete_json(h, cstr) else { return nil }
            defer { segoro_string_free(ptr) }
            let jsonStr = String(cString: ptr)
            return try? JSONDecoder().decode(AutocompleteResponse.self, from: Data(jsonStr.utf8))
        }
    }

    func formatPaste(_ text: String) -> String {
        guard !text.isEmpty else { return text }
        lock.lock()
        defer { lock.unlock() }
        guard let h = handle else { return text }
        return text.withCString { cstr in
            guard let ptr = segoro_format_paste(h, cstr) else { return text }
            defer { segoro_string_free(ptr) }
            return String(cString: ptr)
        }
    }

    static func parseSshConfig(_ configText: String) -> [ParsedSshConfigHost] {
        guard !configText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return [] }
        return configText.withCString { cstr in
            guard let ptr = segoro_parse_ssh_config_json(cstr) else { return [] }
            defer { segoro_string_free(ptr) }
            let jsonStr = String(cString: ptr)
            return (try? JSONDecoder().decode([ParsedSshConfigHost].self, from: Data(jsonStr.utf8))) ?? []
        }
    }
}
