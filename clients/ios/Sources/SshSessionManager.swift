import Citadel
import Crypto
import Foundation
import NIO
import NIOSSH

enum HostKeyRejectedError: LocalizedError {
    case rejected
    var errorDescription: String? { "SSH host key was not trusted." }
}

struct JumpHopConfig: Sendable {
    let target: SshTarget
    let password: String?
    let privateKey: Curve25519.Signing.PrivateKey?
}

struct HostKeyPrompt: Identifiable {
    let id = UUID()
    let title: String
    let message: String
    let resolve: (Bool) -> Void
}

/// App-private TOFU known_hosts storage backed by Application Support JSON.
final class KnownHostsStore: @unchecked Sendable {
    static let shared = KnownHostsStore()
    private let lock = NSLock()
    private let fileURL: URL

    private init() {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let dir = base.appendingPathComponent("Segoro", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        self.fileURL = dir.appendingPathComponent("known_hosts.json")
    }

    func lookup(host: String, port: Int) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return loadMap()["\(host):\(port)"]
    }

    func save(host: String, port: Int, openSSHKey: String) {
        lock.lock()
        defer { lock.unlock() }
        var map = loadMap()
        map["\(host):\(port)"] = openSSHKey
        if let data = try? JSONEncoder().encode(map) {
            try? data.write(to: fileURL, options: [.atomic, .completeFileProtection])
        }
    }

    private func loadMap() -> [String: String] {
        guard let data = try? Data(contentsOf: fileURL),
              let map = try? JSONDecoder().decode([String: String].self, from: data) else {
            return [:]
        }
        return map
    }
}

/// TOFU SSH host-key validator delegate for SwiftNIO SSH / Citadel.
final class TofuHostKeyDelegate: NIOSSHClientServerAuthenticationDelegate, @unchecked Sendable {
    private let host: String
    private let port: Int
    private let confirm: @Sendable (_ title: String, _ message: String) async -> Bool

    init(
        host: String,
        port: Int,
        confirm: @escaping @Sendable (_ title: String, _ message: String) async -> Bool
    ) {
        self.host = host
        self.port = port
        self.confirm = confirm
    }

    func validateHostKey(hostKey: NIOSSHPublicKey, validationCompletePromise: EventLoopPromise<Void>) {
        let presented = String(openSSHPublicKey: hostKey)
        let fingerprint = Self.fingerprint(forOpenSSHKey: presented)
        let existing = KnownHostsStore.shared.lookup(host: host, port: port)

        if existing == presented {
            validationCompletePromise.succeed(())
            return
        }

        let title: String
        let message: String
        if existing != nil {
            title = "Host Key Changed"
            message = "WARNING: The SSH host key for \(host):\(port) has changed.\n\nNew fingerprint:\n\(fingerprint)\n\nOnly trust this if the server was intentionally rebuilt."
        } else {
            title = "Verify SSH Host Key"
            message = "Authenticity of \(host):\(port) cannot be verified.\n\nFingerprint:\n\(fingerprint)\n\nTrust and save this host key?"
        }

        let host = self.host
        let port = self.port
        let confirm = self.confirm
        Task {
            let trusted = await confirm(title, message)
            if trusted {
                KnownHostsStore.shared.save(host: host, port: port, openSSHKey: presented)
                validationCompletePromise.succeed(())
            } else {
                validationCompletePromise.fail(HostKeyRejectedError.rejected)
            }
        }
    }

    private static func fingerprint(forOpenSSHKey openSSHKey: String) -> String {
        let parts = openSSHKey.split(separator: " ")
        if parts.count >= 2, let raw = Data(base64Encoded: String(parts[1])) {
            return KeychainKeyManager.sha256Fingerprint(wireBlob: raw)
        }
        let digest = SHA256.hash(data: Data(openSSHKey.utf8))
        let b64 = Data(digest).base64EncodedString().replacingOccurrences(of: "=", with: "")
        return "SHA256:\(b64)"
    }
}

/// Manages one live interactive SSH PTY session via Citadel, with optional ProxyJump,
/// loopback `-L` local port forwarding, and SFTP channel access.
actor SshSessionManager {
    private var jumpClient: SSHClient?
    private var client: SSHClient?
    private var writer: TTYStdinWriter?
    private var forwarders: [LocalPortForwarder] = []
    private var sessionTask: Task<Void, Never>?
    private var sessionGeneration: UInt64 = 0
    private var ptyCols: Int = 52
    private var ptyRows: Int = 24
    private var connected: Bool = false

    func isConnected() -> Bool {
        connected
    }

    func openSftp() async throws -> SFTPClient? {
        guard let client, connected else { return nil }
        return try await client.openSFTP()
    }

    func start(
        target: SshTarget,
        password: String?,
        privateKey: Curve25519.Signing.PrivateKey?,
        jumpHop: JumpHopConfig? = nil,
        localForwards: [LocalForward] = [],
        cols: Int,
        rows: Int,
        onConfirmHostKey: @escaping @Sendable (_ title: String, _ message: String) async -> Bool,
        onBytes: @escaping @Sendable ([UInt8]) -> Void,
        onConnected: @escaping @Sendable (String) -> Void,
        onLoginRefused: @escaping @Sendable () -> Void,
        onDisconnected: @escaping @Sendable (String) -> Void
    ) async {
        await disconnect(silent: true)
        sessionGeneration &+= 1
        let gen = sessionGeneration
        ptyCols = max(20, min(200, cols))
        ptyRows = max(6, min(120, rows))

        sessionTask = Task { [weak self] in
            guard let self else { return }
            var established = false
            var endMessage = "[ssh] Disconnected from \(target.display)."

            do {
                let authMethod: @Sendable () -> SSHAuthenticationMethod
                if let key = privateKey {
                    authMethod = { .ed25519(username: target.user, privateKey: key) }
                } else {
                    let pw = password ?? ""
                    authMethod = { .passwordBased(username: target.user, password: pw) }
                }

                let targetDelegate = TofuHostKeyDelegate(host: target.host, port: target.port, confirm: onConfirmHostKey)
                var targetSettings = SSHClientSettings(
                    host: target.host,
                    port: target.port,
                    authenticationMethod: authMethod,
                    hostKeyValidator: .custom(targetDelegate)
                )
                targetSettings.algorithms = .all
                targetSettings.connectTimeout = .seconds(15)

                let sshClient: SSHClient
                if let jump = jumpHop {
                    let jumpBytes = Array("[ssh] Opening jump host \(jump.target.display)...\r\n".utf8)
                    onBytes(jumpBytes)
                    let jumpAuth: @Sendable () -> SSHAuthenticationMethod
                    if let jKey = jump.privateKey {
                        jumpAuth = { .ed25519(username: jump.target.user, privateKey: jKey) }
                    } else {
                        let jPw = jump.password ?? ""
                        jumpAuth = { .passwordBased(username: jump.target.user, password: jPw) }
                    }
                    let jumpDelegate = TofuHostKeyDelegate(host: jump.target.host, port: jump.target.port, confirm: onConfirmHostKey)
                    var jumpSettings = SSHClientSettings(
                        host: jump.target.host,
                        port: jump.target.port,
                        authenticationMethod: jumpAuth,
                        hostKeyValidator: .custom(jumpDelegate)
                    )
                    jumpSettings.algorithms = .all
                    jumpSettings.connectTimeout = .seconds(15)

                    let outer = try await SSHClient.connect(to: jumpSettings)
                    guard await self.isCurrent(gen) else {
                        try? await outer.close()
                        return
                    }
                    await self.setJumpClient(outer, generation: gen)
                    sshClient = try await outer.jump(to: targetSettings)
                } else {
                    sshClient = try await SSHClient.connect(to: targetSettings)
                }

                guard await self.isCurrent(gen) else {
                    try? await sshClient.close()
                    return
                }
                await self.setClient(sshClient, generation: gen)

                // Start loopback-only -L port forwarders
                for rule in localForwards {
                    let fwd = LocalPortForwarder(rule: rule)
                    do {
                        try await fwd.start(using: sshClient)
                        await self.addForwarder(fwd, generation: gen)
                        onBytes(Array("[ssh] Forwarding 127.0.0.1:\(rule.localPort) -> \(rule.remoteHost):\(rule.remotePort)\r\n".utf8))
                    } catch {
                        onBytes(Array("[ssh] Forward failed (\(rule.specString)): \(error.localizedDescription)\r\n".utf8))
                    }
                }

                let initialSize = await self.currentSize()
                let ptyReq = SSHChannelRequestEvent.PseudoTerminalRequest(
                    wantReply: true,
                    term: "xterm-256color",
                    terminalCharacterWidth: initialSize.cols,
                    terminalRowHeight: initialSize.rows,
                    terminalPixelWidth: 0,
                    terminalPixelHeight: 0,
                    terminalModes: SSHTerminalModes([:])
                )

                try await sshClient.withPTY(ptyReq) { inbound, outbound in
                    guard await self.isCurrent(gen) else { return }
                    await self.setWriter(outbound, generation: gen)
                    established = true
                    onConnected(target.display)

                    for try await chunk in inbound {
                        guard await self.isCurrent(gen) else { break }
                        switch chunk {
                        case .stdout(let buf):
                            if buf.readableBytes > 0 {
                                onBytes(Array(buf.readableBytesView))
                            }
                        case .stderr(let buf):
                            if buf.readableBytes > 0 {
                                onBytes(Array(buf.readableBytesView))
                            }
                        }
                    }
                }
            } catch is CancellationError {
                endMessage = "[ssh] Disconnected from \(target.display)."
            } catch {
                if established {
                    endMessage = "[ssh] Connection to \(target.display) lost: \(error.localizedDescription)"
                } else {
                    endMessage = "[ssh] Connection failed: \(error.localizedDescription)"
                    // Citadel reports a refused login as `allAuthenticationOptionsFailed`.
                    if String(describing: error).contains("uthentication"), await self.isCurrent(gen) {
                        endMessage = "[ssh] Login refused. Tap Retry to enter the password again."
                        onLoginRefused()
                    }
                }
            }

            if await self.isCurrent(gen) {
                await self.clearSession()
                onDisconnected(endMessage)
            }
        }
    }

    func sendBytes(_ bytes: [UInt8]) async {
        guard let writer, !bytes.isEmpty else { return }
        var buf = ByteBufferAllocator().buffer(capacity: bytes.count)
        buf.writeBytes(bytes)
        try? await writer.write(buf)
    }

    func resize(cols: Int, rows: Int) async {
        ptyCols = max(20, min(200, cols))
        ptyRows = max(6, min(120, rows))
        guard let writer else { return }
        try? await writer.changeSize(cols: ptyCols, rows: ptyRows, pixelWidth: 0, pixelHeight: 0)
    }

    func disconnect(silent: Bool = false) async {
        if silent {
            sessionGeneration &+= 1
        }
        sessionTask?.cancel()
        sessionTask = nil
        let existingForwarders = forwarders
        let existingClient = client
        let existingJump = jumpClient
        forwarders = []
        writer = nil
        client = nil
        jumpClient = nil
        connected = false

        for fwd in existingForwarders {
            await fwd.stop()
        }
        if let existingClient {
            try? await existingClient.close()
        }
        if let existingJump {
            try? await existingJump.close()
        }
    }

    private func isCurrent(_ gen: UInt64) -> Bool {
        sessionGeneration == gen
    }

    private func setJumpClient(_ c: SSHClient, generation: UInt64) {
        guard sessionGeneration == generation else { return }
        self.jumpClient = c
    }

    private func setClient(_ c: SSHClient, generation: UInt64) {
        guard sessionGeneration == generation else { return }
        self.client = c
    }

    private func addForwarder(_ fwd: LocalPortForwarder, generation: UInt64) {
        guard sessionGeneration == generation else { return }
        self.forwarders.append(fwd)
    }

    private func setWriter(_ w: TTYStdinWriter, generation: UInt64) {
        guard sessionGeneration == generation else { return }
        self.writer = w
        self.connected = true
    }

    private func currentSize() -> (cols: Int, rows: Int) {
        (ptyCols, ptyRows)
    }

    private func clearSession() async {
        let existingForwarders = forwarders
        let existingClient = client
        let existingJump = jumpClient
        forwarders = []
        writer = nil
        client = nil
        jumpClient = nil
        connected = false
        for fwd in existingForwarders {
            await fwd.stop()
        }
        if let existingClient {
            try? await existingClient.close()
        }
        if let existingJump {
            try? await existingJump.close()
        }
    }
}
