import Foundation

struct Artifact: Decodable, Identifiable, Equatable {
    let id: String
    let title: String
    let kind: String
    let updatedAt: String
    let updatedBy: String

    var isPage: Bool { kind == "html" }
    var symbol: String { isPage ? "macwindow" : "doc.text" }
}

struct ArtifactVersion: Decodable, Identifiable {
    let id: String
    let by: String
    let isAgent: Bool
    let createdAt: String
}

struct Person: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
}

struct ServerProblem: LocalizedError {
    let errorDescription: String?
}

/// The API of the example server, as one person.
struct ArtifactServer {
    static let address: URL = {
        let given = ProcessInfo.processInfo.environment["COMMON_ARTIFACTS_SERVER"] ?? "http://127.0.0.1:4800"
        guard let address = parseAddress(given) else {
            fatalError("COMMON_ARTIFACTS_SERVER has to be a whole address, such as http://127.0.0.1:4800. It is \"\(given)\".")
        }
        return address
    }()

    static func parseAddress(_ text: String) -> URL? {
        guard let url = URL(string: text), ["http", "https"].contains(url.scheme?.lowercased()), url.host() != nil else { return nil }
        return url
    }

    let person: String

    static func loadPeople() async throws -> [Person] {
        try await ArtifactServer(person: "").load(["people"])
    }

    func loadArtifacts() async throws -> [Artifact] { try await load(["artifacts"]) }

    func loadVersions(artifact: String) async throws -> [ArtifactVersion] {
        try await load(["artifacts", artifact, "versions"])
    }

    func createArtifact(kind: String) async throws -> Artifact {
        try decode(await send(["artifacts"], body: ["kind": kind]))
    }

    func askAgent(artifact: String) async throws {
        _ = try await send(["artifacts", artifact, "agent"], body: [:])
    }

    func restoreVersion(_ version: String, artifact: String) async throws {
        _ = try await send(["artifacts", artifact, "versions", version, "restore"], body: [:])
    }

    func getEditorAddress(artifact: String) -> URL {
        Self.address.appending(path: "embed.html").appending(queryItems: [
            URLQueryItem(name: "artifact", value: artifact),
            URLQueryItem(name: "as", value: person),
            URLQueryItem(name: "device", value: "Mac"),
        ])
    }

    private func load<Answer: Decodable>(_ path: [String]) async throws -> Answer {
        try decode(await send(path, body: nil))
    }

    private func decode<Answer: Decodable>(_ data: Data) throws -> Answer {
        try JSONDecoder().decode(Answer.self, from: data)
    }

    private func send(_ path: [String], body: [String: String]?) async throws -> Data {
        var request = URLRequest(url: path.reduce(Self.address.appending(path: "api")) { $0.appending(component: $1) })
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.setValue(person, forHTTPHeaderField: "x-person")
        if let body {
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "content-type")
            request.httpBody = try JSONEncoder().encode(body)
        }
        let (data, response) = try await URLSession.shared.data(for: request)
        if let status = (response as? HTTPURLResponse)?.statusCode, !(200..<300).contains(status) {
            let said = try? JSONDecoder().decode(Refusal.self, from: data)
            throw ServerProblem(errorDescription: said?.error.message ?? "The server answered with \(status).")
        }
        return data
    }

    private struct Refusal: Decodable {
        struct Reason: Decodable { let message: String }
        let error: Reason
    }
}
