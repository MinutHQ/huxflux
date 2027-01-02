import AppKit
import Observation
import WebKit

/// One open artifact: the editor in its web view, and what it last said about itself.
@MainActor @Observable
final class EditorSession: NSObject {
    private(set) var isReady = false
    private(set) var state = EditorState()
    private(set) var selection: EditorSelection?
    var notice: String?

    @ObservationIgnored let webView: WKWebView
    @ObservationIgnored private let address: URL
    @ObservationIgnored private var nextTry: Task<Void, Never>?
    @ObservationIgnored private var isEnded = false

    init(address: URL) {
        self.address = address
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        webView = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        configuration.userContentController.add(ReportReceiver(session: self), name: "editor")
        webView.navigationDelegate = self
        webView.underPageBackgroundColor = .textBackgroundColor
        open()
    }

    var text: TextSelection? {
        if case .text(let text) = selection { text } else { nil }
    }

    var page: PageSelection? {
        if case .page(let page) = selection { page } else { nil }
    }

    /// There is a cursor or a selected block that a button can work on.
    var hasPlace: Bool { isReady && (text != nil || page?.block != nil) }

    var marks: [TextMark] { text?.marks ?? page?.marks ?? [] }
    var heading: Int { text?.heading ?? page?.heading ?? 0 }
    var link: String? { text?.link ?? page?.link }

    func perform(_ action: EditorAction) {
        run("artifactEditor.do({ type: 'do', action })", with: ["action": action.json])
    }

    /// Takes leave of the server. The web view lives until the page has done so.
    func end() {
        isEnded = true
        nextTry?.cancel()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "editor")
        webView.evaluateJavaScript("artifactEditor.end()") { [webView] _, _ in webView.stopLoading() }
    }

    fileprivate func hear(_ body: Any) {
        do {
            let data = try JSONSerialization.data(withJSONObject: body)
            take(try JSONDecoder().decode(EditorReport.self, from: data))
        } catch {
            NSLog("The editor said something that this app can't read: \(error)")
        }
    }

    private func take(_ report: EditorReport) {
        switch report {
        case .ready: isReady = true
        case .state(let state): self.state = state
        case .selection(let selection): self.selection = selection
        case .page(let isEmpty): if isEmpty { notice = "Scripts make this page, so an agent has to change it." }
        case .follow(let url): follow(url)
        case .closed(let message): notice = message
        case .kept(let text): notice = "The document began again. These words of yours didn't fit in:\n\(text)"
        case .unknown: break
        }
    }

    private func follow(_ link: String) {
        guard let url = URL(string: link), ["http", "https", "mailto", "tel"].contains(url.scheme?.lowercased()) else { return }
        NSWorkspace.shared.open(url)
    }

    private func open() {
        webView.load(URLRequest(url: address))
    }

    /// Nothing of the page before holds for the next one.
    private func forgetPage() {
        isReady = false
        state = EditorState()
        selection = nil
    }

    private func openLater() {
        guard !isEnded else { return }
        nextTry?.cancel()
        nextTry = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { self?.open() }
        }
    }

    private func run(_ script: String, with arguments: [String: Any]) {
        guard isReady else { return }
        webView.callAsyncJavaScript(script, arguments: arguments, in: nil, in: .page) { [weak self] result in
            if case .failure(let error) = result { self?.notice = error.localizedDescription }
        }
    }
}

extension EditorSession: WKNavigationDelegate {
    /// Only the editor itself is shown here. It reports links instead of following them.
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard action.targetFrame?.isMainFrame ?? true else {
            // The page that is edited is in a frame without an address.
            return action.request.url?.scheme == "about" ? .allow : .cancel
        }
        return action.request.url == address ? .allow : .cancel
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        forgetPage()
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        openLater()
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        forgetPage()
        openLater()
    }
}

/// The web view keeps its message handler, so this must not keep the session.
private final class ReportReceiver: NSObject, WKScriptMessageHandler {
    private weak var session: EditorSession?

    init(session: EditorSession) { self.session = session }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        // Only the editor speaks for itself, not the page that is edited.
        guard message.frameInfo.isMainFrame, JSONSerialization.isValidJSONObject(message.body) else { return }
        session?.hear(message.body)
    }
}
