import Foundation
import Security

/// SSH passwords the user chose to save, kept in the iOS Keychain on this device only.
/// Each one belongs to an exact `user@host:port`, so it is never offered to another server.
enum PasswordStore {
    private static let service = "com.segoro.terminal.sshpasswords"

    static func has(_ target: SshTarget) -> Bool {
        SecItemCopyMatching(query(target) as CFDictionary, nil) == errSecSuccess
    }

    static func load(_ target: SshTarget) -> String? {
        var q = query(target)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data,
              let password = String(data: data, encoding: .utf8),
              !password.isEmpty else { return nil }
        return password
    }

    @discardableResult
    static func save(_ password: String, for target: SshTarget) -> Bool {
        delete(target)
        var q = query(target)
        q[kSecValueData as String] = Data(password.utf8)
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(q as CFDictionary, nil) == errSecSuccess
    }

    static func delete(_ target: SshTarget) {
        SecItemDelete(query(target) as CFDictionary)
    }

    /// Deletes every password whose host is no longer saved.
    static func retainOnly(_ targets: [SshTarget]) {
        let keep = Set(targets.map(account))
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecReturnAttributes as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll
        ]
        var found: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &found) == errSecSuccess,
              let items = found as? [[String: Any]] else { return }
        for item in items {
            guard let name = item[kSecAttrAccount as String] as? String, !keep.contains(name) else { continue }
            SecItemDelete([
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
                kSecAttrAccount as String: name
            ] as CFDictionary)
        }
    }

    private static func account(_ target: SshTarget) -> String {
        "\(target.user)@\(target.host):\(target.port)"
    }

    private static func query(_ target: SshTarget) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account(target)
        ]
    }
}
