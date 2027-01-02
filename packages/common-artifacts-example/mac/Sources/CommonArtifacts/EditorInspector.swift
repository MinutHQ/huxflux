import SwiftUI

struct EditorInspector: View {
    private enum Tab { case style, versions }

    let session: EditorSession
    let artifact: Artifact
    let library: Library
    @State private var tab = Tab.style

    var body: some View {
        if artifact.isPage {
            VStack(spacing: 0) {
                Picker("Inspector", selection: $tab) {
                    Text("Style").tag(Tab.style)
                    Text("Versions").tag(Tab.versions)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .padding(10)
                Divider()
                Group {
                    if tab == .style { StyleInspector(session: session) } else { versions }
                }
                .frame(maxHeight: .infinity)
            }
        } else {
            versions
        }
    }

    private var versions: some View {
        VersionsInspector(artifact: artifact.id, newest: session.state.version, library: library)
    }
}

private struct VersionsInspector: View {
    let artifact: String
    /// The newest one that the editor knows. The list is loaded again when it changes.
    let newest: String
    let library: Library

    @State private var versions: [ArtifactVersion] = []
    @State private var restoring: Int?
    @State private var problem: String?

    var body: some View {
        List {
            Section("Versions") {
                if let problem { Text(problem).foregroundStyle(.red) }
                // Going back can give two versions the same id, so the number tells them apart.
                ForEach(Array(versions.enumerated()), id: \.offset) { offset, version in
                    row(version, number: versions.count - offset, isNewest: offset == 0)
                }
            }
            Text("A new version is saved 8 seconds after the last change. Going back makes a new one too.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .listRowSeparator(.hidden)
        }
        .task(id: newest) { await load() }
    }

    private func row(_ version: ArtifactVersion, number: Int, isNewest: Bool) -> some View {
        HStack {
            Image(systemName: version.isAgent ? "sparkles" : "person").foregroundStyle(.secondary).frame(width: 18)
            VStack(alignment: .leading, spacing: 1) {
                Text("Version \(number)")
                Text("\(version.by) · \(formatRelativeTime(version.createdAt))").font(.caption).foregroundStyle(.secondary)
            }
            .lineLimit(1)
            Spacer()
            if isNewest {
                Text("Now").font(.caption).foregroundStyle(.secondary)
            } else {
                Button(restoring == number ? "Going back" : "Go back") { Task { await restore(version.id, number: number) } }
                    .controlSize(.small)
                    .disabled(restoring != nil)
            }
        }
        .padding(.vertical, 3)
    }

    private func load() async {
        do {
            versions = try await library.server.loadVersions(artifact: artifact)
            problem = nil
        } catch {
            if !Task.isCancelled { problem = error.localizedDescription }
        }
    }

    private func restore(_ version: String, number: Int) async {
        restoring = number
        defer { restoring = nil }
        do {
            try await library.server.restoreVersion(version, artifact: artifact)
            await load()
            await library.load()
        } catch {
            problem = error.localizedDescription
        }
    }
}
