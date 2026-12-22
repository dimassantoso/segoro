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

final class SegoroCoreBridge {
    private var handle: OpaquePointer?

    init(cols: Int = 52, rows: Int = 24) {
        self.handle = segoro_create(Int32(cols), Int32(rows))
    }

    deinit {
        if let h = handle {
            segoro_destroy(h)
            handle = nil
        }
    }

    func feed(_ text: String) {
        guard let h = handle, !text.isEmpty else { return }
        let bytes = Array(text.utf8)
        bytes.withUnsafeBufferPointer { buf in
            if let base = buf.baseAddress {
                segoro_feed_bytes(h, base, buf.count)
            }
        }
    }

    func resize(cols: Int, rows: Int) {
        guard let h = handle else { return }
        segoro_resize(h, Int32(cols), Int32(rows))
    }

    func clear() {
        guard let h = handle else { return }
        segoro_clear(h)
    }

    func visibleText() -> String {
        guard let h = handle, let ptr = segoro_visible_text(h) else { return "" }
        defer { segoro_string_free(ptr) }
        return String(cString: ptr)
    }

    func autocomplete(for line: String) -> AutocompleteResponse? {
        guard let h = handle else { return nil }
        return line.withCString { cstr in
            guard let ptr = segoro_autocomplete_json(h, cstr) else { return nil }
            defer { segoro_string_free(ptr) }
            let jsonStr = String(cString: ptr)
            return try? JSONDecoder().decode(AutocompleteResponse.self, from: Data(jsonStr.utf8))
        }
    }
}
