import Foundation
import Huxflux

// What a Mac or iOS app does, with the real example hub. `check.sh` starts it.

/// In place of the keychain.
final class Memory: KeyStore, @unchecked Sendable {
    private let lock = NSLock()
    private var secret: Data?
    private let isBroken: Bool

    init(isBroken: Bool = false) { self.isBroken = isBroken }

    func read() throws -> Data? {
        if isBroken { throw CocoaError(.fileReadUnknown) }
        return lock.withLock { secret }
    }

    func save(secret: Data) throws { lock.withLock { self.secret = secret } }
}

struct Wrong: Error { let what: String }

func expect(_ isRight: Bool, _ what: String) throws {
    if !isRight { throw Wrong(what: what) }
}

func environment(_ name: String) throws -> String {
    guard let value = ProcessInfo.processInfo.environment[name] else { throw Wrong(what: "\(name) is missing") }
    return value
}

func code(of work: () async throws -> Void) async -> String {
    do {
        try await work()
        return "nothing failed"
    } catch HubProblem.Failed(let code, _) {
        return code
    } catch {
        return "\(error)"
    }
}

func wait(_ following: Following, for text: String) async throws -> Int {
    var texts: [String: String] = [:]
    for updates in 1... {
        var seen = ""
        switch try await following.next() {
        case .whole(let json, _, _): seen = json
        case .changed(_, let items, let more, _, _):
            for one in more { texts[one.id, default: ""] += one.text }
            seen = items.joined() + texts.values.joined()
        case .refused(_, let text): throw Wrong(what: text)
        }
        if seen.contains(text) { return updates }
    }
    return 0
}

/// `waits` never ends by itself. Once its task is cancelled, it has to stop, although nothing new comes.
func checkStops(_ what: String, _ waits: @escaping () async throws -> Void) async throws {
    let waiting = Task { while true { try await waits() } }
    try await Task.sleep(nanoseconds: 300_000_000)
    let begun = Date()
    waiting.cancel()
    let ended = await waiting.result
    try expect(Date().timeIntervalSince(begun) < 1, "\(what) stops late")
    guard case .failure(let error) = ended, error is CancellationError else {
        throw Wrong(what: "\(what) ended with \(ended)")
    }
}

/// The texts of a chat, as an app puts them together.
struct Chat {
    private var texts: [String: String] = [:]

    mutating func add(_ update: Update) throws {
        switch update {
        case .whole(let json, _, _):
            texts = [:]
            let all = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [[String: Any]]
            all?.forEach { put($0) }
        case .changed(_, let items, let more, _, _):
            for item in items {
                try (JSONSerialization.jsonObject(with: Data(item.utf8)) as? [String: Any]).map { put($0) }
            }
            for one in more { texts[one.id, default: ""] += one.text }
        case .refused(_, let text): throw Wrong(what: text)
        }
    }

    private mutating func put(_ entry: [String: Any]) {
        guard let id = entry["id"] as? String, let content = entry["content"] as? [String: Any] else { return }
        texts[id] = content["text"] as? String ?? ""
    }

    func has(_ text: String) -> Bool { texts.values.contains { $0.contains(text) && !$0.hasPrefix("steps") } }
}

/// Cancels all the time while an agent writes. Each word has to arrive once, whoever waited for it.
func checkNothingIsLost(_ hub: Hub, _ chat: String) async throws {
    let following = hub.follow(path: "\(chat)/transcript", topics: [])
    let words = (1...200).map { "word\($0)" }.joined(separator: " ")
    let message = #"{"text": "steps\nslow 10 \#(words) done"}"#
    _ = try await hub.outcome(key: hub.send(method: "POST", path: "\(chat)/messages", body: message))
    var (seen, cancelled) = (Chat(), 0)
    while !seen.has("\(words) done") {
        let waiting = Task { try await following.next() }
        try await Task.sleep(nanoseconds: UInt64.random(in: 0...45_000_000))
        waiting.cancel()
        do {
            try seen.add(await waiting.value)
        } catch is CancellationError {
            cancelled += 1
        }
    }
    try expect(cancelled > 0, "nothing was cancelled")
    print("Nothing was lost when waiting was cancelled \(cancelled) times.")
}

func check(in folder: URL) async throws {
    let keys = Memory()
    let (path, place) = (folder.path, folder.appendingPathComponent("sent"))
    let sdk: Sdk? = try await openSdk(folder: path, name: "Swift", keys: keys)
    let hub: Hub? = try await sdk!.pair(link: environment("LINK"))
    let states: States? = hub!.states()
    while try await states!.next() != .connected(throughRelay: true) {}
    print("It is paired, and connected through the relay.")

    let words = "Größer als der Mond 🥾"
    let message = #"{"text": "steps\ntell \#(words)"}"#
    let chat = #"{"harness": "scripted", "machine": "\#(try environment("MACHINE"))", "message": \#(message)}"#
    let made = try await hub!.outcome(key: hub!.send(method: "POST", path: "/v1/agents", body: chat))
    guard let found = made.range(of: #"agt_\w+"#, options: .regularExpression) else { throw Wrong(what: made) }
    let id = String(made[found])
    let transcript = "/v1/agents/\(id)/transcript"
    let following: Following? = hub!.follow(path: transcript, topics: [])
    print("It followed the chat with \(try await wait(following!, for: words)) updates.")

    // A screen that is closed while it waits.
    var other: Following? = hub!.follow(path: transcript, topics: [])
    _ = try await wait(other!, for: words)
    weak var closed = other
    try await checkStops("a chat") { [other] in _ = try await other!.next() }
    other = nil
    for _ in 1...20 where closed != nil { try await Task.sleep(nanoseconds: 50_000_000) }
    try expect(closed == nil, "the closed screen keeps its chat")
    try await checkStops("the same chat") { _ = try await following!.next() }
    try await checkStops("the state") { _ = try await states!.next() }
    let page = hub!.pageData(artifact: "art_nobody", agreed: false)
    try await checkStops("a page") { try await page.wantsToSave() }
    let more = #"{"text": "steps\ntell Still here."}"#
    _ = try await hub!.outcome(key: hub!.send(method: "POST", path: "/v1/agents/\(id)/messages", body: more))
    _ = try await wait(following!, for: "Still here.")
    try expect(try await !following!.loadOlder(), "there is nothing older")
    print("Waiting stops at once when it is cancelled, and can begin again.")
    try await checkNothingIsLost(hub!, "/v1/agents/\(id)")

    let crashes = try await hub!.get(path: "/v1/crashes")
    try expect(crashes.contains("\"data\":["), crashes)
    let diagnostics = try await hub!.get(path: "/v1/diagnostics")
    try expect(diagnostics.contains("Huxflux"), "the file about problems")
    print("Crash reports and the file about problems can be read.")

    let gone = await code { _ = try await hub!.get(path: "/v1/agents/agt_nobody") }
    try expect(gone != "nothing failed", "a chat that isn't there")
    let unknown = await code { _ = try await hub!.outcome(key: "unknown") }
    try expect(unknown == "command_not_found", unknown)
    let secret = await code { _ = try await hub!.sendUnsaved(method: "POST", path: "/v1/secret-requests/req_nobody/answer", body: "{}") }
    try expect(secret != "nothing failed" && hub!.commands().isEmpty, "a secret that was saved")
    let second = await code { _ = try await openSdk(folder: path, name: "Swift", keys: keys) }
    try expect(second == "already_open", second)
    let strange = await code { _ = try openNotification(keys: keys, message: "AAAA") }
    try expect(strange == "unreadable", strange)
    let broken = await code {
        _ = try await openSdk(folder: path + "/broken", name: "Swift", keys: Memory(isBroken: true))
    }
    try expect(broken == "keys_unavailable", broken)
    print("Errors are values, also those of the app.")

    let editing = hub!.edit(artifact: "art_nobody")
    editing.hear(message: #"{"type": "connect", "query": {}}"#)
    let heard = try await editing.next()
    try expect(heard.contains(#""offline""#), heard)
    try expect(hub!.unsentEdits().isEmpty, "nothing was written")
    try await checkStops("an editor") { _ = try await editing.next() }
    print("An editor hears from the hub.")

    try Data(repeating: 7, count: 3_000_000).write(to: place)
    let hash = try await hub!.upload(file: place.path).finish()
    try expect(hash.count == 64, hash)
    print("A file arrived.")

    let about = try await hub!.get(path: "/v1/agents/\(id)")
    guard let at = about.range(of: #"wsp_\w+"#, options: .regularExpression) else { throw Wrong(what: about) }
    var localhost: Localhost? = try hub!.localhost(workspace: String(about[at]), ports: nil)
    while try await localhost!.next().status != .on {}
    try await localhost!.choose(ports: [9])
    while try await !localhost!.next().ports.contains(where: { $0.port == 9 && $0.state == .waiting }) {}
    try await checkStops("localhost") { [localhost] in _ = try await localhost!.next() }
    localhost = nil
    print("It used a workspace as localhost.")

    sdk!.setActive(isActive: false)
    try await Task.sleep(nanoseconds: 300_000_000)
    // The editor is still there, as a screen can be. What can't fail goes on in a cancelled task too.
    let ending = Task { await sdk!.end() }
    ending.cancel()
    await ending.value
    try await openAgain(path, transcript, keys)
}

func openAgain(_ path: String, _ transcript: String, _ keys: Memory) async throws {
    let begun = Date()
    let sdk = try await openSdk(folder: path, name: "Swift", keys: keys)
    guard let hub = sdk.hubs().first else { throw Wrong(what: "the hub is forgotten") }
    _ = try await wait(hub.follow(path: transcript, topics: []), for: "Still here.")
    print("It opened again after \(Int(Date().timeIntervalSince(begun) * 1000)) ms.")
    try await sdk.remove(hub: hub.id())
    try expect(sdk.hubs().isEmpty, "the hub is removed")
}

@main
struct Check {
    static func main() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("huxflux-swift-\(UUID())")
        defer { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let limit = Task {
            try await Task.sleep(nanoseconds: 120_000_000_000)
            print("It takes too long.")
            exit(1)
        }
        try await check(in: folder)
        limit.cancel()
        print("Everything works.")
    }
}
