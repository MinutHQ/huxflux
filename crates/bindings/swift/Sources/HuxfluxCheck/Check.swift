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
        case .whole(let json, _): seen = json
        case .changed(_, let items, let more, _):
            for one in more { texts[one.id, default: ""] += one.text }
            seen = items.joined() + texts.values.joined()
        case .refused(_, let text): throw Wrong(what: text)
        }
        if seen.contains(text) { return updates }
    }
    return 0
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

    // A screen that is closed while it waits. Its task ends with the next update.
    var other: Following? = hub!.follow(path: transcript, topics: [])
    _ = try await wait(other!, for: words)
    let waiting = Task { [other] in _ = try await other!.next() }
    other = nil
    try await Task.sleep(nanoseconds: 200_000_000)
    waiting.cancel()
    let more = #"{"text": "steps\ntell Still here."}"#
    _ = try await hub!.outcome(key: hub!.send(method: "POST", path: "/v1/agents/\(id)/messages", body: more))
    _ = try await wait(following!, for: "Still here.")
    try expect(try await !following!.loadOlder(), "there is nothing older")
    print("It goes on after waiting was cancelled.")

    let crashes = try await hub!.get(path: "/v1/crashes")
    try expect(crashes.contains("\"data\":["), crashes)
    let diagnostics = try await hub!.get(path: "/v1/diagnostics")
    try expect(diagnostics.contains("Huxflux"), "the file about problems")
    print("Crash reports and the file about problems can be read.")

    let gone = await code { _ = try await hub!.get(path: "/v1/agents/agt_nobody") }
    try expect(gone != "nothing failed", "a chat that isn't there")
    let unknown = await code { _ = try await hub!.outcome(key: "unknown") }
    try expect(unknown == "command_not_found", unknown)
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
    localhost = nil
    print("It used a workspace as localhost.")

    sdk!.setActive(isActive: false)
    try await Task.sleep(nanoseconds: 300_000_000)
    _ = try? await waiting.value
    // The editor is still there, as a screen can be.
    await sdk!.end()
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
            try await Task.sleep(nanoseconds: 60_000_000_000)
            print("It takes too long.")
            exit(1)
        }
        try await check(in: folder)
        limit.cancel()
        print("Everything works.")
    }
}
