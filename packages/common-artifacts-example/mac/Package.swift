// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CommonArtifacts",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(name: "CommonArtifacts"),
        .testTarget(name: "CommonArtifactsTests", dependencies: ["CommonArtifacts"]),
    ]
)
