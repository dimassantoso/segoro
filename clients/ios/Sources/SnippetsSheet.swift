import SwiftUI

/// Quick reusable command snippets sheet for iOS.
struct SnippetsSheet: View {
    @ObservedObject var snippetStore: SnippetStore
    let onRunSnippet: (SavedSnippet) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var label: String = ""
    @State private var command: String = ""
    @State private var sendEnter: Bool = true
    @State private var errorText: String?

    var body: some View {
        NavigationStack {
            List {
                Section("Saved Snippets") {
                    ForEach(snippetStore.snippets) { snippet in
                        Button {
                            dismiss()
                            onRunSnippet(snippet)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(snippet.label)
                                    .font(.system(size: 14, design: .monospaced))
                                    .foregroundColor(.primary)
                                Text(snippet.command)
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundColor(.secondary)
                                    .lineLimit(1)
                            }
                        }
                        .swipeActions(edge: .trailing) {
                            Button(role: .destructive) {
                                snippetStore.delete(id: snippet.id)
                            } label: {
                                Text("Delete")
                            }
                        }
                    }
                }

                Section("Add Snippet") {
                    TextField("Label", text: $label)
                        .font(.system(size: 14))
                    TextField("Command", text: $command)
                        .font(.system(size: 13, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)
                    Toggle("Send Enter after command", isOn: $sendEnter)
                        .font(.system(size: 13))
                    if let errorText {
                        Text(errorText)
                            .font(.system(size: 12))
                            .foregroundColor(Color(red: 229/255, green: 86/255, blue: 111/255))
                    }
                    Button("Save Snippet") {
                        switch snippetStore.upsert(label: label, command: command, sendEnter: sendEnter) {
                        case .success:
                            label = ""
                            command = ""
                            sendEnter = true
                            errorText = nil
                        case .failure(let err):
                            errorText = err.localizedDescription
                        }
                    }
                    .foregroundColor(Color(red: 88/255, green: 166/255, blue: 255/255))
                }
            }
            .navigationTitle("Snippets")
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
