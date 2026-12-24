import Foundation

struct SshTarget: Equatable, Hashable {
    let user: String
    let host: String
    let port: Int

    var display: String {
        port == 22 ? "\(user)@\(host)" : "\(user)@\(host):\(port)"
    }

    private static let validHostChars = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._:-[]")
    private static let validUserChars = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-")

    static func validate(user: String, host: String, port: Int) -> Result<SshTarget, SshValidationError> {
        let cleanUser = user.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanUser.isEmpty, cleanUser.count <= 64,
              cleanUser.unicodeScalars.allSatisfy({ validUserChars.contains($0) }) else {
            return .failure(.invalid("Invalid username"))
        }
        guard !cleanHost.isEmpty, cleanHost.count <= 253, !cleanHost.hasPrefix("-"),
              cleanHost.unicodeScalars.allSatisfy({ validHostChars.contains($0) }) else {
            return .failure(.invalid("Invalid host or IP address"))
        }
        guard (1...65535).contains(port) else {
            return .failure(.invalid("Port must be 1 to 65535"))
        }
        return .success(SshTarget(user: cleanUser, host: cleanHost, port: port))
    }

    static func parseCommand(_ line: String) -> Result<SshTarget, SshValidationError>? {
        let tokens = line.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(whereSeparator: { $0.isWhitespace })
            .map(String.init)
        guard tokens.first == "ssh" else { return nil }

        var port = 22
        var explicitUser: String?
        var targetToken: String?
        var i = 1
        while i < tokens.count {
            let tok = tokens[i]
            if tok == "-p" {
                guard i + 1 < tokens.count, let parsed = Int(tokens[i + 1]), (1...65535).contains(parsed) else {
                    return .failure(.invalid("Invalid or missing port after -p"))
                }
                port = parsed
                i += 2
            } else if tok == "-l" {
                guard i + 1 < tokens.count else {
                    return .failure(.invalid("Missing username after -l"))
                }
                explicitUser = tokens[i + 1]
                i += 2
            } else if tok == "-i" || tok == "-o" || tok == "-F" || tok == "-J" {
                i += 2
            } else if tok.hasPrefix("-") {
                i += 1
            } else {
                targetToken = tok
                i += 1
            }
        }

        guard let dest = targetToken else {
            return .failure(.invalid("Usage: ssh [-p port] user@host"))
        }
        if let atIdx = dest.lastIndex(of: "@"), atIdx > dest.startIndex, atIdx < dest.index(before: dest.endIndex) {
            let u = String(dest[..<atIdx])
            let h = String(dest[dest.index(after: atIdx)...])
            return validate(user: u, host: h, port: port)
        }
        if let u = explicitUser, !u.isEmpty {
            return validate(user: u, host: dest, port: port)
        }
        return .failure(.invalid("Specify username: ssh user@\(dest)"))
    }
}

enum SshValidationError: LocalizedError {
    case invalid(String)
    var errorDescription: String? {
        switch self {
        case .invalid(let msg): return msg
        }
    }
}

struct SavedHost: Codable, Identifiable, Equatable {
    let id: String
    let label: String
    let user: String
    let host: String
    let port: Int
    let keyId: String?

    var target: SshTarget { SshTarget(user: user, host: host, port: port) }
    var subtitle: String { target.display }
}

/// Persists SSH host bookmarks in UserDefaults. Never stores passwords or private keys.
final class HostStore: ObservableObject {
    private static let storageKey = "segoro_saved_hosts_v1"
    private static let maxHosts = 200
    private static let maxLabelLen = 48

    @Published private(set) var hosts: [SavedHost] = []

    init() {
        reload()
    }

    func reload() {
        guard let data = UserDefaults.standard.data(forKey: Self.storageKey),
              let decoded = try? JSONDecoder().decode([SavedHost].self, from: data) else {
            hosts = []
            return
        }
        hosts = decoded.filter {
            if case .success = SshTarget.validate(user: $0.user, host: $0.host, port: $0.port) { return true }
            return false
        }
    }

    @discardableResult
    func upsert(label: String, user: String, host: String, port: Int, keyId: String?, existingId: String? = nil) -> Result<SavedHost, SshValidationError> {
        switch SshTarget.validate(user: user, host: host, port: port) {
        case .failure(let err):
            return .failure(err)
        case .success(let valid):
            let cleanLabel = String(label.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Self.maxLabelLen))
            let finalLabel = cleanLabel.isEmpty ? valid.display : cleanLabel
            let id = existingId ?? UUID().uuidString
            let entry = SavedHost(id: id, label: finalLabel, user: valid.user, host: valid.host, port: valid.port, keyId: keyId)
            var next = hosts
            if let idx = next.firstIndex(where: { $0.id == id }) {
                next[idx] = entry
            } else {
                guard next.count < Self.maxHosts else {
                    return .failure(.invalid("Host limit (\(Self.maxHosts)) reached"))
                }
                next.insert(entry, at: 0)
            }
            save(next)
            return .success(entry)
        }
    }

    func delete(id: String) {
        save(hosts.filter { $0.id != id })
    }

    func clearKeyReferences(keyId: String) {
        let updated = hosts.map {
            $0.keyId == keyId
                ? SavedHost(id: $0.id, label: $0.label, user: $0.user, host: $0.host, port: $0.port, keyId: nil)
                : $0
        }
        save(updated)
    }

    private func save(_ items: [SavedHost]) {
        hosts = items
        if let data = try? JSONEncoder().encode(items) {
            UserDefaults.standard.set(data, forKey: Self.storageKey)
        }
    }
}
