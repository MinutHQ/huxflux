import SwiftUI

struct LibraryWindow: View {
    @State private var library = Library()

    var body: some View {
        NavigationSplitView {
            LibrarySidebar(library: library)
                .navigationSplitViewColumnWidth(min: 210, ideal: 240, max: 340)
        } detail: {
            if let artifact = library.shownArtifact {
                ArtifactEditorView(artifact: artifact, library: library)
                    .id([artifact.id, library.person])
            } else {
                ContentUnavailableView(
                    library.openArtifact == nil || library.artifacts == nil ? "No Artifact Selected" : "This Artifact Is Gone",
                    systemImage: "doc.text",
                    description: Text("Choose an artifact, or make a new one.")
                )
                .navigationTitle("Artifacts")
            }
        }
        .frame(minWidth: 820, minHeight: 480)
        .task { await library.keepLoading() }
    }
}

struct LibrarySidebar: View {
    @Bindable var library: Library

    var body: some View {
        List(selection: $library.openArtifact) {
            Section("Artifacts") {
                ForEach(library.artifacts ?? []) { ArtifactRow(artifact: $0) }
            }
        }
        .toolbar {
            ToolbarItem {
                Menu("New", systemImage: "plus") {
                    Button("New Document", systemImage: "doc.text") { create("markdown") }
                    Button("New Page", systemImage: "macwindow") { create("html") }
                }
                .menuIndicator(.hidden)
                .help("New document or page")
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { footer }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if library.isLost {
                Label("The server doesn't answer. Trying again.", systemImage: "wifi.exclamationmark")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Picker("You are", selection: $library.person) {
                ForEach(library.people) { Text($0.name).tag($0.id) }
            }
            .disabled(library.people.isEmpty)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func create(_ kind: String) {
        Task { await library.createArtifact(kind: kind) }
    }
}

private struct ArtifactRow: View {
    let artifact: Artifact

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 1) {
                Text(artifact.title).lineLimit(1)
                Text("\(artifact.updatedBy) · \(formatRelativeTime(artifact.updatedAt))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        } icon: {
            Image(systemName: artifact.symbol)
        }
        .padding(.vertical, 3)
    }
}
