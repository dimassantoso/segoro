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

struct LocalForward: Codable, Equatable, Hashable, Identifiable {
    var id: String { "\(localPort):\(remoteHost):\(remotePort)" }
    let localPort: Int
    let remoteHost: String
    let remotePort: Int

    var specString: String { "\(localPort):\(remoteHost):\(remotePort)" }

    static func parseInput(_ raw: String) -> Result<[LocalForward], SshValidationError> {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return .success([]) }
        let items = trimmed.split(whereSeparator: { $0 == "," || $0 == ";" || $0.isWhitespace })
        if items.count > 16 {
            return .failure(.invalid("Max 16 port forwards allowed"))
        }
        var out: [LocalForward] = []
        for item in items {
            let parts = item.split(separator: ":")
            guard parts.count == 3,
                  let lp = Int(parts[0]), (1024...65535).contains(lp),
                  let rp = Int(parts[2]), (1...65535).contains(rp) else {
                return .failure(.invalid("Invalid forward '\(item)' (use local:host:remote, local >= 1024)"))
            }
            let host = String(parts[1]).trimmingCharacters(in: .whitespacesAndNewlines)
            if case .failure = SshTarget.validate(user: "u", host: host, port: rp) {
                return .failure(.invalid("Invalid forward host: \(host)"))
            }
            out.append(LocalForward(localPort: lp, remoteHost: host, remotePort: rp))
        }
        return .success(out)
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
    let jumpHostId: String?
    let localForwards: [LocalForward]
    let autoReconnect: Bool

    enum CodingKeys: String, CodingKey {
        case id, label, user, host, port, keyId, jumpHostId, localForwards, autoReconnect
    }

    init(
        id: String,
        label: String,
        user: String,
        host: String,
        port: Int,
        keyId: String? = nil,
        jumpHostId: String? = nil,
        localForwards: [LocalForward] = [],
        autoReconnect: Bool = true
    ) {
        self.id = id
        self.label = label
        self.user = user
        self.host = host
        self.port = port
        self.keyId = keyId
        self.jumpHostId = jumpHostId
        self.localForwards = localForwards
        self.autoReconnect = autoReconnect
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decode(String.self, forKey: .label)
        user = try c.decode(String.self, forKey: .user)
        host = try c.decode(String.self, forKey: .host)
        port = try c.decode(Int.self, forKey: .port)
        keyId = try c.decodeIfPresent(String.self, forKey: .keyId)
        jumpHostId = try c.decodeIfPresent(String.self, forKey: .jumpHostId)
        localForwards = try c.decodeIfPresent([LocalForward].self, forKey: .localForwards) ?? []
        autoReconnect = try c.decodeIfPresent(Bool.self, forKey: .autoReconnect) ?? true
    }

    var target: SshTarget { SshTarget(user: user, host: host, port: port) }
    var subtitle: String { target.display }
}

/// Persists SSH host bookmarks in UserDefaults. Passwords the user chose to save are kept
/// apart, in the Keychain, by `PasswordStore`.
final class HostStore: ObservableObject {
    private static let storageKey = "segoro_saved_hosts_v1"
    private static let maxHosts = 200
    private static let maxLabelLen = 48

    @Published private(set) var hosts: [SavedHost] = []

    init() {
        reload()
    }

    func reload() {
        guard let data = UserDefaults.standard.data(forKey: Self.storageKey) else {
            hosts = []
            // The Keychain outlives an uninstall, so clear what an earlier install left behind.
            PasswordStore.retainOnly([])
            return
        }
        guard let decoded = try? JSONDecoder().decode([SavedHost].self, from: data) else {
            hosts = []
            return
        }
        hosts = decoded.filter {
            if case .success = SshTarget.validate(user: $0.user, host: $0.host, port: $0.port) { return true }
            return false
        }
    }

    func findByTarget(_ target: SshTarget) -> SavedHost? {
        hosts.first { $0.target == target }
    }

    func findById(_ id: String) -> SavedHost? {
        hosts.first { $0.id == id }
    }

    @discardableResult
    func upsert(
        label: String,
        user: String,
        host: String,
        port: Int,
        keyId: String?,
        jumpHostId: String? = nil,
        localForwards: [LocalForward] = [],
        autoReconnect: Bool = true,
        existingId: String? = nil
    ) -> Result<SavedHost, SshValidationError> {
        switch SshTarget.validate(user: user, host: host, port: port) {
        case .failure(let err):
            return .failure(err)
        case .success(let valid):
            let cleanLabel = String(label.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Self.maxLabelLen))
            let finalLabel = cleanLabel.isEmpty ? valid.display : cleanLabel
            let id = existingId ?? UUID().uuidString
            let safeJump = (jumpHostId == id) ? nil : jumpHostId
            let entry = SavedHost(
                id: id,
                label: finalLabel,
                user: valid.user,
                host: valid.host,
                port: valid.port,
                keyId: keyId,
                jumpHostId: safeJump,
                localForwards: Array(localForwards.prefix(16)),
                autoReconnect: autoReconnect
            )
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

    func importFromSshConfig(_ configText: String) -> Int {
        let parsed = SegoroCoreBridge.parseSshConfig(configText)
        guard !parsed.isEmpty else { return 0 }
        var next = hosts
        var existingKeys = Set(next.map { "\($0.user)@\($0.host):\($0.port)" })
        var aliasToId: [String: String] = [:]
        for h in next { aliasToId[h.label] = h.id }
        var pendingJumpAliases: [String: String] = [:]
        var imported = 0

        for item in parsed {
            guard next.count < Self.maxHosts else { break }
            let hostname = item.hostname ?? item.alias
            let user = item.user ?? "root"
            guard case .success(let valid) = SshTarget.validate(user: user, host: hostname, port: item.port) else {
                continue
            }
            let dedupKey = "\(valid.user)@\(valid.host):\(valid.port)"
            guard existingKeys.insert(dedupKey).inserted else { continue }

            let forwards = item.local_forwards.compactMap { fwd -> LocalForward? in
                guard (1024...65535).contains(fwd.local_port), (1...65535).contains(fwd.remote_port) else { return nil }
                return LocalForward(localPort: fwd.local_port, remoteHost: fwd.remote_host, remotePort: fwd.remote_port)
            }
            let id = UUID().uuidString
            let label = String(item.alias.prefix(Self.maxLabelLen))
            let entry = SavedHost(id: id, label: label, user: valid.user, host: valid.host, port: valid.port, localForwards: forwards)
            next.append(entry)
            aliasToId[item.alias] = id
            if let jump = item.proxy_jump, !jump.isEmpty {
                pendingJumpAliases[id] = jump
            }
            imported += 1
        }

        if !pendingJumpAliases.isEmpty {
            for idx in next.indices {
                let h = next[idx]
                if let alias = pendingJumpAliases[h.id], let jumpId = aliasToId[alias], jumpId != h.id {
                    next[idx] = SavedHost(
                        id: h.id,
                        label: h.label,
                        user: h.user,
                        host: h.host,
                        port: h.port,
                        keyId: h.keyId,
                        jumpHostId: jumpId,
                        localForwards: h.localForwards,
                        autoReconnect: h.autoReconnect
                    )
                }
            }
        }

        if imported > 0 {
            save(next)
        }
        return imported
    }

    func delete(id: String) {
        let updated = hosts.filter { $0.id != id }.map { h in
            h.jumpHostId == id
                ? SavedHost(id: h.id, label: h.label, user: h.user, host: h.host, port: h.port, keyId: h.keyId, jumpHostId: nil, localForwards: h.localForwards, autoReconnect: h.autoReconnect)
                : h
        }
        save(updated)
    }

    func clearKeyReferences(keyId: String) {
        let updated = hosts.map {
            $0.keyId == keyId
                ? SavedHost(id: $0.id, label: $0.label, user: $0.user, host: $0.host, port: $0.port, keyId: nil, jumpHostId: $0.jumpHostId, localForwards: $0.localForwards, autoReconnect: $0.autoReconnect)
                : $0
        }
        save(updated)
    }

    private func save(_ items: [SavedHost]) {
        hosts = items
        if let data = try? JSONEncoder().encode(items) {
            UserDefaults.standard.set(data, forKey: Self.storageKey)
        }
        PasswordStore.retainOnly(items.map(\.target))
    }
}
