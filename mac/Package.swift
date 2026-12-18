// swift-tools-version: 6.0
// Summit for Mac. Build: `swift build` (debug) or `scripts/bundle.sh` (release .app). See ARCHITECTURE.md / FOUNDATION.md.
import PackageDescription

let v5: [SwiftSetting] = [.swiftLanguageMode(.v5)]

let package = Package(
    name: "Summit",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "Summit", targets: ["Summit"]),
    ],
    targets: [
        // API client, Codable models, observable stores. Swift 6 mode: models are Sendable, stores are @MainActor.
        .target(name: "SummitKit", path: "Sources/SummitKit"),
        // Design system: Ice Wire tokens, fonts, flat components (no cards).
        .target(name: "SummitUI", dependencies: ["SummitKit"], path: "Sources/SummitUI",
                exclude: ["Fonts"], swiftSettings: v5),
        // Swift wrapper over the Rust engine's C ABI (Perform agent adds the C module / static library).
        // C module over libperform_ffi.a (perform/ffi; built by scripts/build-engine.sh into Engine/lib).
        .systemLibrary(name: "CPerformEngine", path: "Sources/CPerformEngine"),
        .target(name: "PerformEngine", dependencies: ["CPerformEngine"], path: "Sources/PerformEngine",
                swiftSettings: v5,
                linkerSettings: [.unsafeFlags(["-L\(Context.packageDirectory)/Engine/lib"])]),
        // Tiny Objective-C helper (exception catching for the UI-test driver).
        .target(name: "SummitObjC", path: "Sources/SummitObjC"),
        // The app: shell + one folder per screen.
        .executableTarget(name: "Summit", dependencies: ["SummitKit", "SummitUI", "PerformEngine", "SummitObjC"],
                          path: "Sources/Summit", swiftSettings: v5),
        .testTarget(name: "PerformEngineTests", dependencies: ["PerformEngine"], path: "Tests/PerformEngineTests",
                    swiftSettings: v5),
        // Map agent: pure map logic (colours, names, labels, camera, picking, lasso) in the app target.
        .testTarget(name: "MapTests", dependencies: ["Summit"], path: "Tests/MapTests", swiftSettings: v5),
        .testTarget(name: "SummitKitTests", dependencies: ["SummitKit"], path: "Tests/SummitKitTests",
                    resources: [.copy("Fixtures")]),
    ]
)
