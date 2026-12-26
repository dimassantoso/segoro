import SwiftUI
import UIKit

struct SshConnectParams {
    let target: SshTarget
    let password: String?
    let keyId: String?
    let jumpHostId: String?
    let localForwards: [LocalForward]
    let autoReconnect: Bool
    var savePassword: Bool = false
}

/// Saved hosts + Quick Connect sheet for iOS SSH with Jump Host, -L tunnels, and config import.
struct SshConnectSheet: View {
    @ObservedObject var hostStore: HostStore
    @ObservedObject var keyManager: KeychainKeyManager
    let lastTarget: String
    let lastPort: Int
    let onConnect: (SshConnectParams) -> Void
    let onOpenKeyManager: () -> Void
    let onImportConfig: () -> Void

    @Environment(\.dismiss) private var dismiss

    @State private var targetInput: String = ""
    @State private var portInput: String = "22"
    @State private var bookmarkLabel: String = ""
    @State private var forwardsInput: String = ""
    @State private var saveHost: Bool = false
    @State private var autoReconnect: Bool = true
    @State private var selectedKeyId: String = ""
    @State private var selectedJumpHostId: String = ""
    @State private var passwordInput: String = ""
    @State private var savePassword: Bool = false
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            List {
                if !hostStore.hosts.isEmpty {
                    Section("Saved Hosts") {
                        ForEach(hostStore.hosts) { host in
                            Button {
                                dismiss()
                                onConnect(
                                    SshConnectParams(
                                        target: host.target,
                                        password: nil,
                                        keyId: host.keyId,
                                        jumpHostId: host.jumpHostId,
                                        localForwards: host.localForwards,
                                        autoReconnect: host.autoReconnect
                                    )
                                )
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(host.label)
                                            .font(.system(size: 14, design: .monospaced))
                                            .foregroundColor(.primary)
                                        Text(host.subtitle)
                                            .font(.system(size: 12, design: .monospaced))
                                            .foregroundColor(.secondary)
                                    }
                                    Spacer()
                                    if host.jumpHostId != nil {
                                        Text("JUMP")
                                            .font(.system(size: 10, design: .monospaced))
                                            .foregroundColor(.secondary)
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 2)
                                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
                                    }
                                    if !host.localForwards.isEmpty {
                                        Text("-L")
                                            .font(.system(size: 10, design: .monospaced))
                                            .foregroundColor(.secondary)
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 2)
                                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
                                    }
                                    if host.keyId != nil {
                                        Text("KEY")
                                            .font(.system(size: 10, design: .monospaced))
                                            .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 2)
                                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(red: 51/255, green: 51/255, blue: 51/255), lineWidth: 1))
                                    }
                                }
                            }
                            .swipeActions(edge: .trailing) {
                                Button(role: .destructive) {
                                    hostStore.delete(id: host.id)
                                } label: {
                                    Text("Delete")
                                }
                                if PasswordStore.has(host.target) {
                                    Button("Forget password") {
                                        PasswordStore.delete(host.target)
                                    }
                                }
                            }
                        }
                    }
                }

                Section("New Connection") {
                    TextField("user@host", text: $targetInput)
                        .font(.system(size: 14, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)

                    TextField("Port (22)", text: $portInput)
                        .font(.system(size: 14, design: .monospaced))
                        .keyboardType(.numberPad)

                    Picker("SSH Key", selection: $selectedKeyId) {
                        Text("Password auth").tag("")
                        ForEach(keyManager.keys) { key in
                            Text(key.requireBiometric ? "\(key.name) [bio]" : key.name).tag(key.id)
                        }
                    }

                    if !hostStore.hosts.isEmpty {
                        Picker("Jump Host", selection: $selectedJumpHostId) {
                            Text("None (direct)").tag("")
                            ForEach(hostStore.hosts) { h in
                                Text(h.label).tag(h.id)
                            }
                        }
                    }

                    TextField("-L forwards (e.g. 8080:127.0.0.1:80)", text: $forwardsInput)
                        .font(.system(size: 13, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)

                    if selectedKeyId.isEmpty {
                        SecureField("Password (optional)", text: $passwordInput)
                            .font(.system(size: 14, design: .monospaced))

                        Toggle("Save password in Keychain", isOn: $savePassword)
                            .font(.system(size: 13))
                    }

                    TextField("Bookmark label (optional)", text: $bookmarkLabel)
                        .font(.system(size: 14))

                    Toggle("Save host", isOn: $saveHost)
                        .font(.system(size: 13))

                    Toggle("Auto-reconnect on network recovery", isOn: $autoReconnect)
                        .font(.system(size: 13))

                    if let err = errorMessage {
                        Text(err)
                            .font(.system(size: 12))
                            .foregroundColor(Color(red: 229/255, green: 86/255, blue: 111/255))
                    }

                    Button("Connect") {
                        connectPressed()
                    }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                }

                Section {
                    Button("Manage SSH Keys (Keychain)") {
                        dismiss()
                        onOpenKeyManager()
                    }
                    .font(.system(size: 14))

                    Button("Import ~/.ssh/config") {
                        dismiss()
                        onImportConfig()
                    }
                    .font(.system(size: 14))
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.black)
            .navigationTitle("SSH")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
            .onAppear {
                if targetInput.isEmpty { targetInput = lastTarget }
                portInput = String(lastPort)
            }
        }
        .preferredColorScheme(.dark)
    }

    private func connectPressed() {
        let raw = targetInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let atIdx = raw.lastIndex(of: "@"), atIdx > raw.startIndex, atIdx < raw.index(before: raw.endIndex) else {
            errorMessage = "Enter target as user@host"
            return
        }
        let user = String(raw[..<atIdx])
        let host = String(raw[raw.index(after: atIdx)...])
        let port = Int(portInput.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 22

        let parsedForwards: [LocalForward]
        switch LocalForward.parseInput(forwardsInput) {
        case .failure(let err):
            errorMessage = err.localizedDescription
            return
        case .success(let list):
            parsedForwards = list
        }

        switch SshTarget.validate(user: user, host: host, port: port) {
        case .failure(let err):
            errorMessage = err.localizedDescription
        case .success(let valid):
            let chosenKeyId = selectedKeyId.isEmpty ? nil : selectedKeyId
            let chosenJumpId = selectedJumpHostId.isEmpty ? nil : selectedJumpHostId
            let label = bookmarkLabel.trimmingCharacters(in: .whitespacesAndNewlines)
            if saveHost || !label.isEmpty {
                hostStore.upsert(
                    label: label,
                    user: valid.user,
                    host: valid.host,
                    port: valid.port,
                    keyId: chosenKeyId,
                    jumpHostId: chosenJumpId,
                    localForwards: parsedForwards,
                    autoReconnect: autoReconnect
                )
            }
            let pw = passwordInput.isEmpty ? nil : passwordInput
            passwordInput = ""
            dismiss()
            onConnect(
                SshConnectParams(
                    target: valid,
                    password: pw,
                    keyId: chosenKeyId,
                    jumpHostId: chosenJumpId,
                    localForwards: parsedForwards,
                    autoReconnect: autoReconnect,
                    savePassword: savePassword
                )
            )
        }
    }
}

/// Paste-and-import sheet for OpenSSH `~/.ssh/config` parsed by Rust `segoro_parse_ssh_config_json`.
struct ImportSshConfigSheet: View {
    @ObservedObject var hostStore: HostStore
    let onImported: (Int) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var configText: String = ""

    var body: some View {
        NavigationStack {
            Form {
                Section("Paste ~/.ssh/config") {
                    TextEditor(text: $configText)
                        .font(.system(size: 12, design: .monospaced))
                        .frame(minHeight: 180)
                        .autocorrectionDisabled(true)
                        .textInputAutocapitalization(.never)
                }
                Section {
                    Button("Import Hosts") {
                        let count = hostStore.importFromSshConfig(configText)
                        onImported(count)
                        dismiss()
                    }
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                }
            }
            .navigationTitle("Import SSH Config")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
        .preferredColorScheme(.dark)
    }
}

/// Keychain-backed Ed25519 SSH key manager sheet for iOS with Face ID / Touch ID lock toggle.
struct KeyManagerSheet: View {
    @ObservedObject var keyManager: KeychainKeyManager
    @ObservedObject var hostStore: HostStore
    let onCopiedPublicKey: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var newKeyName: String = "segoro-ed25519"
    @State private var requireBiometric: Bool = false
    @State private var statusText: String?

    var body: some View {
        NavigationStack {
            List {
                Section("Generate Ed25519 Key") {
                    TextField("Key name", text: $newKeyName)
                        .font(.system(size: 14, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)

                    Toggle("Require Face ID / Passcode", isOn: $requireBiometric)
                        .font(.system(size: 13))

                    Button("Generate & Copy Public Key") {
                        switch keyManager.generateEd25519(name: newKeyName, requireBiometric: requireBiometric) {
                        case .success(let meta):
                            UIPasteboard.general.string = meta.publicKeyOpenSsh
                            statusText = "Generated \(meta.name) and copied public key."
                            onCopiedPublicKey(meta.name)
                        case .failure(let err):
                            statusText = err.localizedDescription
                        }
                    }
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))

                    if let statusText {
                        Text(statusText)
                            .font(.system(size: 12))
                            .foregroundColor(.secondary)
                    }
                }

                Section("Stored Keys (iOS Keychain)") {
                    if keyManager.keys.isEmpty {
                        Text("No SSH keys yet.")
                            .font(.system(size: 13))
                            .foregroundColor(.secondary)
                    } else {
                        ForEach(keyManager.keys) { key in
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text(key.requireBiometric ? "\(key.name) [bio]" : key.name)
                                        .font(.system(size: 14, design: .monospaced))
                                    Spacer()
                                    Button("Copy Pub") {
                                        UIPasteboard.general.string = key.publicKeyOpenSsh
                                        statusText = "Copied public key for \(key.name)."
                                        onCopiedPublicKey(key.name)
                                    }
                                    .font(.system(size: 12))
                                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                                }
                                Text(key.fingerprint)
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundColor(.secondary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Toggle(
                                    "Require Face ID / Passcode",
                                    isOn: Binding(
                                        get: { key.requireBiometric },
                                        set: { keyManager.setRequireBiometric(id: key.id, required: $0) }
                                    )
                                )
                                .font(.system(size: 12))
                            }
                            .swipeActions(edge: .trailing) {
                                Button(role: .destructive) {
                                    keyManager.deleteKey(id: key.id)
                                    hostStore.clearKeyReferences(keyId: key.id)
                                } label: {
                                    Text("Delete")
                                }
                            }
                        }
                    }
                }
            }
            .navigationTitle("SSH Keys")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .preferredColorScheme(.dark)
    }
}

/// Password prompt sheet when connecting via CLI (`ssh user@host`) or a saved host without a key.
struct PasswordPromptSheet: View {
    let target: SshTarget
    /// The password we had was refused, so say why we ask again.
    let wasRefused: Bool
    let onSubmit: (_ password: String, _ save: Bool) -> Void
    let onCancel: () -> Void

    @State private var password: String = ""
    @State private var save: Bool = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Authenticate to \(target.display)") {
                    SecureField("SSH Password", text: $password)
                        .font(.system(size: 14, design: .monospaced))
                    Toggle("Save password in Keychain", isOn: $save)
                        .font(.system(size: 13))
                    if wasRefused {
                        Text("The last password did not work.")
                            .font(.system(size: 12))
                            .foregroundColor(Color(red: 229/255, green: 86/255, blue: 111/255))
                    }
                }
                Section {
                    Button("Connect") {
                        let pw = password
                        password = ""
                        onSubmit(pw, save)
                    }
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                }
            }
            .onAppear { save = PasswordStore.has(target) }
            .navigationTitle("SSH Password")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") {
                        password = ""
                        onCancel()
                    }
                }
            }
        }
        .preferredColorScheme(.dark)
    }
}

/// Color profile selector sheet backed by `segoro_profile_names_json`.
struct ThemePickerSheet: View {
    let profileNames: [String]
    let selectedIndex: Int
    let onSelect: (Int) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                ForEach(Array(profileNames.enumerated()), id: \.offset) { idx, name in
                    Button {
                        onSelect(idx)
                        dismiss()
                    } label: {
                        HStack {
                            Text(name)
                                .font(.system(size: 14, design: .monospaced))
                                .foregroundColor(.primary)
                            Spacer()
                            if idx == selectedIndex {
                                Text("Active")
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                            }
                        }
                    }
                }
            }
            .navigationTitle("Terminal Theme")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
        .preferredColorScheme(.dark)
    }
}
