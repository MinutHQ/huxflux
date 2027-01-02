import SwiftUI
import WebKit

struct ArtifactEditorView: View {
    let artifact: Artifact
    let library: Library

    @State private var session: EditorSession?
    @State private var isInspectorShown = true
    @State private var isAgentWorking = false

    var body: some View {
        ZStack {
            Color(nsColor: .textBackgroundColor)
            if let session { EditorWebView(webView: session.webView) }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            if let session, let notice = session.notice {
                NoticeBar(text: notice) { session.notice = nil }
            }
        }
        .navigationTitle(artifact.title)
        .navigationSubtitle(status)
        .toolbar {
            if let session {
                EditorToolbar(session: session, isPage: artifact.isPage)
                if !session.state.people.isEmpty {
                    ToolbarItem(placement: .primaryAction) { VisitorsView(visitors: session.state.people) }
                }
                ToolbarItem(placement: .primaryAction) { agentButton(session) }
                ToolbarItem(placement: .primaryAction) {
                    Button("Inspector", systemImage: "sidebar.trailing") { isInspectorShown.toggle() }
                        .help("Show or hide the inspector")
                }
            }
        }
        .inspector(isPresented: $isInspectorShown) {
            if let session {
                EditorInspector(session: session, artifact: artifact, library: library)
                    .inspectorColumnWidth(min: 240, ideal: 270, max: 360)
            }
        }
        .focusedSceneValue(\.editorSession, session)
        .onAppear {
            if session == nil { session = EditorSession(address: library.server.getEditorAddress(artifact: artifact.id)) }
        }
        .onDisappear {
            session?.end()
            session = nil
        }
    }

    private var status: String {
        guard let state = session?.state else { return "Opening" }
        if state.connected { return state.unsent ? "Sending" : "All changes are in" }
        if state.version.isEmpty { return "Opening" }
        return state.unsent ? "Offline. Your changes wait here." : "Offline"
    }

    private func agentButton(_ session: EditorSession) -> some View {
        Button {
            Task { await letAgentEdit(session) }
        } label: {
            Label(isAgentWorking ? "Agent works" : "Let the agent edit", systemImage: "sparkles")
                .labelStyle(.titleAndIcon)
                .symbolEffect(.pulse, isActive: isAgentWorking)
        }
        .disabled(isAgentWorking)
        .help("A pretend agent changes one thing after the other, while you go on writing")
    }

    private func letAgentEdit(_ session: EditorSession) async {
        isAgentWorking = true
        defer { isAgentWorking = false }
        do {
            try await library.server.askAgent(artifact: artifact.id)
            await library.load()
        } catch {
            session.notice = error.localizedDescription
        }
    }
}

struct EditorWebView: NSViewRepresentable {
    let webView: WKWebView

    func makeNSView(context: Context) -> WKWebView { webView }
    func updateNSView(_ view: WKWebView, context: Context) {}
}

private struct NoticeBar: View {
    let text: String
    let close: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
            Text(text).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            Button("Close", systemImage: "xmark", action: close).labelStyle(.iconOnly).buttonStyle(.borderless)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(.bar)
        .overlay(alignment: .bottom) { Divider() }
    }
}

/// Who else has this open.
private struct VisitorsView: View {
    let visitors: [EditorState.Visitor]

    var body: some View {
        HStack(spacing: -5) {
            ForEach(visitors) { visitor in
                Text(visitor.name.prefix(1))
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 22, height: 22)
                    .background(Color(css: visitor.color) ?? .gray, in: .circle)
                    .overlay(Circle().strokeBorder(.background, lineWidth: 1.5))
                    .help("\(visitor.name), \(visitor.device)")
                    .accessibilityLabel("\(visitor.name), \(visitor.device)")
            }
        }
        .padding(.trailing, 6)
    }
}
