import Crypto
import Foundation
import LocalAuthentication
import Security

struct StoredKeyMeta: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let publicKeyOpenSsh: String
    let fingerprint: String
    let createdAtMs: Int64
    let requireBiometric: Bool

    enum CodingKeys: String, CodingKey {
        case id, name, publicKeyOpenSsh, fingerprint, createdAtMs, requireBiometric
    }

    init(
        id: String,
        name: String,
        publicKeyOpenSsh: String,
        fingerprint: String,
        createdAtMs: Int64,
        requireBiometric: Bool = false
    ) {
        self.id = id
        self.name = name
        self.publicKeyOpenSsh = publicKeyOpenSsh
        self.fingerprint = fingerprint
        self.createdAtMs = createdAtMs
        self.requireBiometric = requireBiometric
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        publicKeyOpenSsh = try c.decode(String.self, forKey: .publicKeyOpenSsh)
        fingerprint = try c.decode(String.self, forKey: .fingerprint)
        createdAtMs = try c.decode(Int64.self, forKey: .createdAtMs)
        requireBiometric = try c.decodeIfPresent(Bool.self, forKey: .requireBiometric) ?? false
    }
}

/// Generates and manages Ed25519 SSH keys stored securely in the iOS Keychain
/// (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`) with optional Face ID / Touch ID gating.
final class KeychainKeyManager: ObservableObject {
    private static let service = "com.segoro.terminal.sshkeys"
    private static let metaStorageKey = "segoro_key_meta_v1"
    private static let maxKeys = 50
    private static let maxNameLen = 40

    @Published private(set) var keys: [StoredKeyMeta] = []

    init() {
        reload()
    }

    func reload() {
        guard let data = UserDefaults.standard.data(forKey: Self.metaStorageKey),
              let decoded = try? JSONDecoder().decode([StoredKeyMeta].self, from: data) else {
            keys = []
            return
        }
        keys = decoded
    }

    func findMeta(id: String) -> StoredKeyMeta? {
        keys.first { $0.id == id }
    }

    func setRequireBiometric(id: String, required: Bool) {
        let updated = keys.map { k in
            k.id == id
                ? StoredKeyMeta(id: k.id, name: k.name, publicKeyOpenSsh: k.publicKeyOpenSsh, fingerprint: k.fingerprint, createdAtMs: k.createdAtMs, requireBiometric: required)
                : k
        }
        saveMeta(updated)
    }

    static func authenticateBiometric(reason: String) async -> Bool {
        let ctx = LAContext()
        var err: NSError?
        guard ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &err) else {
            return true
        }
        return await withCheckedContinuation { continuation in
            ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, _ in
                continuation.resume(returning: success)
            }
        }
    }

    func generateEd25519(name: String, requireBiometric: Bool = false) -> Result<StoredKeyMeta, Error> {
        if keys.count >= Self.maxKeys {
            return .failure(SshValidationError.invalid("Key limit (\(Self.maxKeys)) reached"))
        }
        let cleanName = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Self.maxNameLen))
        let finalName = cleanName.isEmpty ? "segoro-ed25519" : cleanName

        let privateKey = Curve25519.Signing.PrivateKey()
        var rawPriv = privateKey.rawRepresentation
        defer { rawPriv.resetBytes(in: 0..<rawPriv.count) }

        let id = UUID().uuidString
        let status = saveKeychainBytes(id: id, data: rawPriv)
        guard status == errSecSuccess else {
            return .failure(SshValidationError.invalid("Keychain save failed (status \(status))"))
        }

        let wirePub = Self.openSshEd25519WireBlob(rawPublicKey: privateKey.publicKey.rawRepresentation)
        let safeComment = finalName.replacingOccurrences(of: " ", with: "_")
        let pubLine = "ssh-ed25519 \(wirePub.base64EncodedString()) \(safeComment)"
        let fingerprint = Self.sha256Fingerprint(wireBlob: wirePub)

        let meta = StoredKeyMeta(
            id: id,
            name: finalName,
            publicKeyOpenSsh: pubLine,
            fingerprint: fingerprint,
            createdAtMs: Int64(Date().timeIntervalSince1970 * 1000),
            requireBiometric: requireBiometric
        )
        var next = keys
        next.insert(meta, at: 0)
        saveMeta(next)
        return .success(meta)
    }

    func loadPrivateKey(id: String) -> Curve25519.Signing.PrivateKey? {
        guard var raw = readKeychainBytes(id: id) else { return nil }
        defer { raw.resetBytes(in: 0..<raw.count) }
        return try? Curve25519.Signing.PrivateKey(rawRepresentation: raw)
    }

    func deleteKey(id: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: id
        ]
        SecItemDelete(query as CFDictionary)
        saveMeta(keys.filter { $0.id != id })
    }

    private func saveKeychainBytes(id: String, data: Data) -> OSStatus {
        let deleteQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: id
        ]
        SecItemDelete(deleteQuery as CFDictionary)

        let addQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: id,
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        ]
        return SecItemAdd(addQuery as CFDictionary, nil)
    }

    private func readKeychainBytes(id: String) -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: id,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else { return nil }
        return data
    }

    private func saveMeta(_ items: [StoredKeyMeta]) {
        keys = items
        if let data = try? JSONEncoder().encode(items) {
            UserDefaults.standard.set(data, forKey: Self.metaStorageKey)
        }
    }

    static func openSshEd25519WireBlob(rawPublicKey: Data) -> Data {
        var out = Data()
        let keyType = Data("ssh-ed25519".utf8)
        var typeLen = UInt32(keyType.count).bigEndian
        out.append(Data(bytes: &typeLen, count: 4))
        out.append(keyType)
        var keyLen = UInt32(rawPublicKey.count).bigEndian
        out.append(Data(bytes: &keyLen, count: 4))
        out.append(rawPublicKey)
        return out
    }

    static func sha256Fingerprint(wireBlob: Data) -> String {
        let digest = SHA256.hash(data: wireBlob)
        let b64 = Data(digest).base64EncodedString().replacingOccurrences(of: "=", with: "")
        return "SHA256:\(b64)"
    }
}
