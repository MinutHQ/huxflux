import Foundation
import Observation

/// What one window shows: who you are, and all artifacts.
@MainActor @Observable
final class Library {
    private(set) var people: [Person] = []
    private(set) var artifacts: [Artifact]?
    private(set) var isLost = false
    var person: String {
        didSet { UserDefaults.standard.set(person, forKey: Self.personKey) }
    }
    var openArtifact: Artifact.ID?

    private static let personKey = "person"

    init() {
        person = UserDefaults.standard.string(forKey: Self.personKey) ?? "ada"
    }

    var server: ArtifactServer { ArtifactServer(person: person) }
    var shownArtifact: Artifact? { artifacts?.first { $0.id == openArtifact } }

    /// Until the window closes.
    func keepLoading() async {
        while !Task.isCancelled {
            await load()
            try? await Task.sleep(for: .seconds(2.5))
        }
    }

    func load() async {
        do {
            if people.isEmpty { people = try await ArtifactServer.loadPeople() }
            let loaded = try await server.loadArtifacts()
            if loaded != artifacts { artifacts = loaded }
            isLost = false
        } catch {
            if !Task.isCancelled { isLost = true }
        }
    }

    func createArtifact(kind: String) async {
        do {
            let created = try await server.createArtifact(kind: kind)
            await load()
            openArtifact = created.id
        } catch {
            isLost = true
        }
    }
}
