import SwiftUI
import UIKit

/// Saved hosts + Quick Connect sheet for iOS SSH.
struct SshConnectSheet: View {
    @ObservedObject var hostStore: HostStore
    @ObservedObject var keyManager: KeychainKeyManager
    let lastTarget: String
    let lastPort: Int
    let onConnect: (_ target: SshTarget, _ password: String?, _ keyId: String?) -> Void
    let onOpenKeyManager: () -> Void

    @Environment(\.dismiss) private var dismiss

    @State private var targetInput: String = ""
    @State private var portInput: String = "22"
    @State private var bookmarkLabel: String = ""
    @State private var saveHost: Bool = false
    @State private var selectedKeyId: String = ""
    @State private var passwordInput: String = ""
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            List {
                if !hostStore.hosts.isEmpty {
                    Section("Saved Hosts") {
                        ForEach(hostStore.hosts) { host in
                            Button {
                                dismiss()
                                onConnect(host.target, nil, host.keyId)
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
                            Text(key.name).tag(key.id)
                        }
                    }

                    if selectedKeyId.isEmpty {
                        SecureField("Password (never saved)", text: $passwordInput)
                            .font(.system(size: 14, design: .monospaced))
                    }

                    TextField("Bookmark label (optional)", text: $bookmarkLabel)
                        .font(.system(size: 14))

                    Toggle("Save host (no password stored)", isOn: $saveHost)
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
                }
            }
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

        switch SshTarget.validate(user: user, host: host, port: port) {
        case .failure(let err):
            errorMessage = err.localizedDescription
        case .success(let valid):
            let chosenKeyId = selectedKeyId.isEmpty ? nil : selectedKeyId
            let label = bookmarkLabel.trimmingCharacters(in: .whitespacesAndNewlines)
            if saveHost || !label.isEmpty {
                hostStore.upsert(label: label, user: valid.user, host: valid.host, port: valid.port, keyId: chosenKeyId)
            }
            let pw = passwordInput.isEmpty ? nil : passwordInput
            passwordInput = ""
            dismiss()
            onConnect(valid, pw, chosenKeyId)
        }
    }
}

/// Keychain-backed Ed25519 SSH key manager sheet for iOS.
struct KeyManagerSheet: View {
    @ObservedObject var keyManager: KeychainKeyManager
    @ObservedObject var hostStore: HostStore
    let onCopiedPublicKey: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var newKeyName: String = "segoro-ed25519"
    @State private var statusText: String?

    var body: some View {
        NavigationStack {
            List {
                Section("Generate Ed25519 Key") {
                    TextField("Key name", text: $newKeyName)
                        .font(.system(size: 14, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)

                    Button("Generate & Copy Public Key") {
                        switch keyManager.generateEd25519(name: newKeyName) {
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
                                    Text(key.name)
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
    let onSubmit: (String) -> Void
    let onCancel: () -> Void

    @State private var password: String = ""

    var body: some View {
        NavigationStack {
            Form {
                Section("Authenticate to \(target.display)") {
                    SecureField("SSH Password", text: $password)
                        .font(.system(size: 14, design: .monospaced))
                }
                Section {
                    Button("Connect") {
                        let pw = password
                        password = ""
                        onSubmit(pw)
                    }
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                }
            }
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
