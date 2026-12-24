import Foundation

struct SavedSnippet: Codable, Identifiable, Equatable {
    let id: String
    let label: String
    let command: String
    let sendEnter: Bool
}

/// Persists reusable quick-command snippets in UserDefaults.
final class SnippetStore: ObservableObject {
    private static let storageKey = "segoro_snippets_v1"
    private static let seededKey = "segoro_snippets_seeded_v1"
    private static let maxSnippets = 100
    private static let maxLabelLen = 40
    private static let maxCmdLen = 2048

    @Published private(set) var snippets: [SavedSnippet] = []

    init() {
        if !UserDefaults.standard.bool(forKey: Self.seededKey) {
            let defaults = [
                SavedSnippet(id: UUID().uuidString, label: "tmux attach", command: "tmux attach || tmux", sendEnter: true),
                SavedSnippet(id: UUID().uuidString, label: "docker ps", command: "docker ps --format 'table {{.Names}}\\t{{.Status}}'", sendEnter: true),
                SavedSnippet(id: UUID().uuidString, label: "disk usage", command: "df -h", sendEnter: true),
                SavedSnippet(id: UUID().uuidString, label: "htop", command: "htop", sendEnter: true)
            ]
            save(defaults)
            UserDefaults.standard.set(true, forKey: Self.seededKey)
        } else {
            reload()
        }
    }

    func reload() {
        guard let data = UserDefaults.standard.data(forKey: Self.storageKey),
              let decoded = try? JSONDecoder().decode([SavedSnippet].self, from: data) else {
            snippets = []
            return
        }
        snippets = decoded
    }

    @discardableResult
    func upsert(label: String, command: String, sendEnter: Bool, existingId: String? = nil) -> Result<SavedSnippet, SshValidationError> {
        let cleanCmd = String(command.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Self.maxCmdLen))
        guard !cleanCmd.isEmpty else {
            return .failure(.invalid("Command cannot be empty"))
        }
        let rawLabel = label.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalLabel = String((rawLabel.isEmpty ? String(cleanCmd.prefix(24)) : rawLabel).prefix(Self.maxLabelLen))
        let id = existingId ?? UUID().uuidString
        let item = SavedSnippet(id: id, label: finalLabel, command: cleanCmd, sendEnter: sendEnter)
        var next = snippets
        if let idx = next.firstIndex(where: { $0.id == id }) {
            next[idx] = item
        } else {
            guard next.count < Self.maxSnippets else {
                return .failure(.invalid("Snippet limit (\(Self.maxSnippets)) reached"))
            }
            next.append(item)
        }
        save(next)
        return .success(item)
    }

    func delete(id: String) {
        save(snippets.filter { $0.id != id })
    }

    private func save(_ items: [SavedSnippet]) {
        snippets = items
        if let data = try? JSONEncoder().encode(items) {
            UserDefaults.standard.set(data, forKey: Self.storageKey)
        }
    }
}
