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
                swiftSettings: v5 + [.define("SUMMIT_CORE")],
                linkerSettings: [.unsafeFlags(["-L\(Context.packageDirectory)/Engine/lib"])]),
        // The app's data source on Summit's own database (perform/core): answers the stores' API paths in-process,
        // first-run import, backups, the helper (Python service) bridge. See Sources/SummitCoreKit/README in CoreBackend.swift.
        .target(name: "SummitCoreKit", dependencies: ["SummitKit", "PerformEngine"], path: "Sources/SummitCoreKit",
                swiftSettings: v5),
        // Tiny Objective-C helper (exception catching for the UI-test driver).
        .target(name: "SummitObjC", path: "Sources/SummitObjC"),
        // The app: shell + one folder per screen.
        .executableTarget(name: "Summit", dependencies: ["SummitKit", "SummitUI", "PerformEngine", "SummitObjC", "SummitCoreKit"],
                          path: "Sources/Summit", swiftSettings: v5),
        .testTarget(name: "PerformEngineTests", dependencies: ["PerformEngine"], path: "Tests/PerformEngineTests",
                    swiftSettings: v5),
        // Map agent: pure map logic (colours, names, labels, camera, picking, lasso) in the app target.
        .testTarget(name: "MapTests", dependencies: ["Summit"], path: "Tests/MapTests", swiftSettings: v5),
        // [video] Show videos (Producer): queue state machine, resume, sidecar, one real 10 s encode.
        .testTarget(name: "ShowVideoTests", dependencies: ["Summit"], path: "Tests/ShowVideoTests", swiftSettings: v5),
        // Grid editor agent: the grid & cue editor's model on a temp core database.
        .testTarget(name: "GridEditorTests", dependencies: ["Summit", "PerformEngine", "SummitKit"], path: "Tests/GridEditorTests", swiftSettings: v5),
        // Stems menu: the right-click "Prepare Stems" label (counts, cached skipped).
        .testTarget(name: "StemsMenuTests", dependencies: ["Summit"], path: "Tests/StemsMenuTests", swiftSettings: v5),
        // [fourdeck] Perform model guards (per-deck arrays sized for 4 decks).
        .testTarget(name: "PerformTests", dependencies: ["Summit", "PerformEngine"], path: "Tests/PerformTests", swiftSettings: v5),
        // [changelog] What's New: changelog parsing, order, the running-release match, the once-per-release toast.
        .testTarget(name: "ChangelogTests", dependencies: ["Summit"], path: "Tests/ChangelogTests", swiftSettings: v5),
        // [downloads] Downloads page model end to end on pretend services, a temp core and a stand-in for Music.
        .testTarget(name: "DownloadsTests", dependencies: ["Summit", "PerformEngine", "SummitKit"], path: "Tests/DownloadsTests", swiftSettings: v5),
        // [uifix] UI QA: hosts real screens at exact sizes (offscreen, display-independent), reads element frames via
        // uiAnchor ids, counts layout passes and frame-sink rates. See TESTING.md.
        .testTarget(name: "UIQATests", dependencies: ["Summit", "PerformEngine", "SummitKit", "SummitUI", "SummitObjC"],
                    path: "Tests/UIQATests", swiftSettings: v5),
        .testTarget(name: "SummitCoreKitTests", dependencies: ["SummitCoreKit"], path: "Tests/SummitCoreKitTests",
                    swiftSettings: v5),
        .testTarget(name: "SummitKitTests", dependencies: ["SummitKit"], path: "Tests/SummitKitTests",
                    resources: [.copy("Fixtures")]),
    ]
)
