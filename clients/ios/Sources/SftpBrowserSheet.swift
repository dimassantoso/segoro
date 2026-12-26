import Citadel
import Foundation
import NIO
import SwiftUI
import UniformTypeIdentifiers

struct SftpBrowserEntry: Identifiable, Equatable {
    var id: String { fullPath }
    let name: String
    let fullPath: String
    let isDir: Bool
    let sizeBytes: UInt64
}

struct ExportedDataDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.data] }
    var data: Data

    init(data: Data) {
        self.data = data
    }

    init(configuration: ReadConfiguration) throws {
        self.data = configuration.file.regularFileContents ?? Data()
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}

/// Native SFTP file browser powered by Citadel `SFTPClient` (zero extra deps).
/// Enforces a 100 MB transfer bound.
struct SftpBrowserSheet: View {
    private static let maxTransferBytes = 100 * 1024 * 1024

    let sshManager: SshSessionManager
    @Environment(\.dismiss) private var dismiss

    @State private var sftp: SFTPClient?
    @State private var currentPath: String = "/"
    @State private var entries: [SftpBrowserEntry] = []
    @State private var isLoading: Bool = true
    @State private var statusMessage: String?

    @State private var showImporter: Bool = false
    @State private var showExporter: Bool = false
    @State private var exportDoc = ExportedDataDocument(data: Data())
    @State private var exportFilename: String = "download"

    @State private var showMkdirAlert: Bool = false
    @State private var newFolderName: String = ""

    var body: some View {
        NavigationStack {
            List {
                if let msg = statusMessage {
                    Section {
                        Text(msg)
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundColor(.secondary)
                    }
                }

                Section(currentPath) {
                    if currentPath != "/" {
                        Button {
                            let parent = (currentPath as NSString).deletingLastPathComponent
                            let next = parent.isEmpty ? "/" : parent
                            Task { await loadDirectory(next) }
                        } label: {
                            Text(".. (Parent directory)")
                                .font(.system(size: 13, design: .monospaced))
                                .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                        }
                    }

                    if isLoading {
                        HStack(spacing: 8) {
                            ProgressView()
                            Text("Loading \(currentPath)...")
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundColor(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    } else if entries.isEmpty {
                        Text("This directory is empty. Tap Upload or + Dir to add files.")
                            .font(.system(size: 13))
                            .foregroundColor(.secondary)
                    } else {
                        ForEach(entries) { entry in
                            Button {
                                if entry.isDir {
                                    Task { await loadDirectory(entry.fullPath) }
                                } else {
                                    Task { await downloadFile(entry) }
                                }
                            } label: {
                                HStack {
                                    Text(entry.isDir ? "[dir] \(entry.name)" : entry.name)
                                        .font(.system(size: 13, design: .monospaced))
                                        .foregroundColor(.primary)
                                        .lineLimit(1)
                                    Spacer()
                                    if !entry.isDir {
                                        Text(formatSize(entry.sizeBytes))
                                            .font(.system(size: 11, design: .monospaced))
                                            .foregroundColor(.secondary)
                                    }
                                }
                            }
                            .swipeActions(edge: .trailing) {
                                Button(role: .destructive) {
                                    Task { await deleteEntry(entry) }
                                } label: {
                                    Text("Delete")
                                }
                            }
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.black)
            .navigationTitle("SFTP Files")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
                ToolbarItemGroup(placement: .primaryAction) {
                    Button("+ Dir") {
                        newFolderName = ""
                        showMkdirAlert = true
                    }
                    Button("Upload") {
                        showImporter = true
                    }
                }
            }
            .alert("New Remote Folder", isPresented: $showMkdirAlert) {
                TextField("folder-name", text: $newFolderName)
                Button("Create") {
                    Task { await createFolder(newFolderName) }
                }
                Button("Cancel", role: .cancel) {}
            }
            .fileImporter(isPresented: $showImporter, allowedContentTypes: [.data, .item]) { result in
                if case .success(let url) = result {
                    Task { await uploadFile(from: url) }
                }
            }
            .fileExporter(
                isPresented: $showExporter,
                document: exportDoc,
                contentType: .data,
                defaultFilename: exportFilename
            ) { result in
                if case .success = result {
                    statusMessage = "Downloaded \(exportFilename)"
                }
            }
            .task {
                await connectSftp()
            }
            .onDisappear {
                let client = sftp
                sftp = nil
                Task { try? await client?.close() }
            }
        }
        .preferredColorScheme(.dark)
    }

    private func connectSftp() async {
        isLoading = true
        do {
            guard let client = try await sshManager.openSftp() else {
                statusMessage = "SSH session is not connected."
                isLoading = false
                return
            }
            sftp = client
            let home = (try? await client.getRealPath(atPath: ".")) ?? "/"
            await loadDirectory(home)
        } catch {
            statusMessage = "SFTP failed: \(error.localizedDescription)"
            isLoading = false
        }
    }

    private func loadDirectory(_ path: String) async {
        guard let sftp else { return }
        isLoading = true
        do {
            let safePath = path.isEmpty ? "/" : path
            let responses = try await sftp.listDirectory(atPath: safePath)
            var out: [SftpBrowserEntry] = []
            for resp in responses {
                for comp in resp.components {
                    let name = comp.filename
                    if name == "." || name == ".." { continue }
                    let full = safePath.hasSuffix("/") ? "\(safePath)\(name)" : "\(safePath)/\(name)"
                    let perms = comp.attributes.permissions ?? 0
                    let isDir = (perms & 0o170000) == 0o040000
                    out.append(SftpBrowserEntry(name: name, fullPath: full, isDir: isDir, sizeBytes: comp.attributes.size ?? 0))
                }
            }
            out.sort {
                if $0.isDir != $1.isDir { return $0.isDir }
                return $0.name.lowercased() < $1.name.lowercased()
            }
            currentPath = safePath
            entries = out
            statusMessage = nil
        } catch {
            statusMessage = "List error: \(error.localizedDescription)"
        }
        isLoading = false
    }

    private func downloadFile(_ entry: SftpBrowserEntry) async {
        guard let sftp else { return }
        if entry.sizeBytes > UInt64(Self.maxTransferBytes) {
            statusMessage = "File exceeds 100 MB transfer cap"
            return
        }
        do {
            let file = try await sftp.openFile(filePath: entry.fullPath, flags: .read)
            defer { Task { try? await file.close() } }
            let buf = try await file.readAll()
            guard buf.readableBytes <= Self.maxTransferBytes else {
                statusMessage = "File exceeds 100 MB transfer cap"
                return
            }
            exportDoc = ExportedDataDocument(data: Data(buf.readableBytesView))
            exportFilename = entry.name
            showExporter = true
        } catch {
            statusMessage = "Download failed: \(error.localizedDescription)"
        }
    }

    private func uploadFile(from url: URL) async {
        guard let sftp else { return }
        let granted = url.startAccessingSecurityScopedResource()
        defer { if granted { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try Data(contentsOf: url)
            guard data.count <= Self.maxTransferBytes else {
                statusMessage = "File exceeds 100 MB transfer cap"
                return
            }
            let safeName = url.lastPathComponent.replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "..", with: "_")
            let remotePath = currentPath.hasSuffix("/") ? "\(currentPath)\(safeName)" : "\(currentPath)/\(safeName)"
            let file = try await sftp.openFile(filePath: remotePath, flags: [.write, .create, .truncate])
            defer { Task { try? await file.close() } }
            var buf = ByteBufferAllocator().buffer(capacity: data.count)
            buf.writeBytes(data)
            try await file.write(buf, at: 0)
            statusMessage = "Uploaded \(safeName)"
            await loadDirectory(currentPath)
        } catch {
            statusMessage = "Upload failed: \(error.localizedDescription)"
        }
    }

    private func createFolder(_ rawName: String) async {
        guard let sftp else { return }
        let name = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !name.contains("/"), name != ".", name != ".." else {
            statusMessage = "Invalid folder name"
            return
        }
        let target = currentPath.hasSuffix("/") ? "\(currentPath)\(name)" : "\(currentPath)/\(name)"
        do {
            try await sftp.createDirectory(atPath: target)
            statusMessage = "Created \(name)"
            await loadDirectory(currentPath)
        } catch {
            statusMessage = "mkdir failed: \(error.localizedDescription)"
        }
    }

    private func deleteEntry(_ entry: SftpBrowserEntry) async {
        guard let sftp else { return }
        do {
            if entry.isDir {
                try await sftp.rmdir(at: entry.fullPath)
            } else {
                try await sftp.remove(at: entry.fullPath)
            }
            statusMessage = "Deleted \(entry.name)"
            await loadDirectory(currentPath)
        } catch {
            statusMessage = "Delete failed: \(error.localizedDescription)"
        }
    }

    private func formatSize(_ bytes: UInt64) -> String {
        if bytes < 1024 { return "\(bytes)B" }
        if bytes < 1024 * 1024 { return "\(bytes / 1024)KB" }
        return String(format: "%.1fMB", Double(bytes) / (1024.0 * 1024.0))
    }
}
