// swift-tools-version: 5.10
import PackageDescription

// `package.sh` puts this next to the library and the code that it makes.
let package = Package(
    name: "Huxflux",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [.library(name: "Huxflux", targets: ["Huxflux"])],
    targets: [
        .binaryTarget(name: "huxfluxFFI", path: "huxfluxFFI.xcframework"),
        .target(
            name: "Huxflux",
            dependencies: ["huxfluxFFI"],
            linkerSettings: [.linkedFramework("Security"), .linkedFramework("SystemConfiguration")]
        ),
        .executableTarget(name: "HuxfluxCheck", dependencies: ["Huxflux"]),
    ]
)
