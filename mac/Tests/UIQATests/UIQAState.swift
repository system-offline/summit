import AppKit
import Foundation
import SummitKit
@testable import Summit

/// [uistable] The one per-test reset of everything a UI QA test can leave behind. `SharedStateGate.run` calls it
/// before every test body, so each test starts from the app's first-launch state whatever ran before it:
/// - every `UIHost` still open is closed (a window left open keeps re-rendering on preference changes and writes its
///   anchors into the shared `UIAnchors.frames`, at its own size: the "deck strip off screen at 1352" and "sidebar
///   collapsed to 0 mid-test" failures), including IdleBudgetTests' shared window;
/// - the remembered UI state (UserDefaults: sidebar width / collapsed, panel widths, tabs, deck count, table columns…)
///   is cleared back to "never touched";
/// - the process-wide models tests drive (PerformModel, LightEnergy / LightModel, BrowseModel, the tag palette, Map's
///   live layer) are put back to their defaults.
/// IdleBudgetTests keeps its one window (and loaded decks) across its own tests: `SharedStateGate.run(keeping:)`.
/// A test that needs other state sets it after this, inside its gate body. See mac/TESTING.md ("Every UI QA test…").
@MainActor
enum UIQAState {
    /// uiqa.sh runs each process under a defaults domain of its own (`SUMMIT_UIQA_PRIVATE_PREFS=1`): there every key
    /// of the process's domain is cleared. Run any other way (a bare `swift test`), the domain is the shared
    /// `swiftpm-testing-helper` one, so only the app's own UI keys are cleared.
    static let privatePrefs = ProcessInfo.processInfo.environment["SUMMIT_UIQA_PRIVATE_PREFS"] == "1"
    static let appPrefixes = ["sidebar.", "light.", "perform.", "library.", "summit.", "controllers.", "video.", "tagfilter.",
                              "tracks.", "NSTableView ", "help.", "grid.", "cues."]

    static func reset(keeping: UIHost? = nil) {
        UIQAEnv.setUp()
        // 1. Windows first: nothing may observe the state changes below.
        if let f = UIQA.IdleBudgetTests.shared, f.host !== keeping { UIQA.IdleBudgetTests.shared = nil; f.host.close() }
        UIHost.closeAll(except: keeping)
        Prewarm.reset()   // [int] nothing queued ahead of time carries over (off unless a test turns it on)
        Prewarm.enabled = UIQAEnv.appPath   // [sw-bugs] the app-path shard: on for every test
        // 2. Models (their didSets write defaults: clear the defaults after).
        let pm = PerformModel.shared
        pm.renderSinks()   // [swcpu] what the engine has now: without a window nothing else brings `decks` up to date
        for d in 0..<PerformModel.maxDecks where pm.decks[d].playing { pm.togglePlay(d) }
        pm.deckCount = 2
        // Empty decks (a test that wants a track loads it: `loadFileForTesting`).
        if keeping == nil, pm.decks.contains(where: \.loaded) {
            for d in 0..<PerformModel.maxDecks { pm.eject(d) }
            let end = Date().addingTimeInterval(2)
            while pm.decks.contains(where: \.loaded), Date() < end {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
                pm.renderSinks()   // [swcpu] the 4 Hz tick can't: its reply waits for the main queue, which this loop holds
            }
        }
        LightEnergy.shared.set(.off)
        LightModel.shared.snapshotSide = nil
        let b = BrowseModel.shared
        b.browseTab = .artists
        b.artist = nil
        b.songSort = .az
        b.filter = ""
        b.likedFilter = ""
        b.groupCategory = nil
        b.trackFilter = TrackFilter()
        b.likeSeed = nil
        b.showTags = false
        if TagPalette.shared.isOpen { TagPalette.shared.close() }
        MapCanvasView.liveLayerInSnapshot = false
        // 3. Remembered UI state.
        ShellPrefs.reset()   // [akshell] the shell's FastPrefs (sidebar width / collapsed)
        let d = UserDefaults.standard
        for k in d.dictionaryRepresentation().keys where privatePrefs || appPrefixes.contains(where: { k.hasPrefix($0) }) {
            d.removeObject(forKey: k)
        }
        FastPrefs.reset()   // [aklower]
        UIAnchors.frames = [:]
        UIAnchors.ideals = [:]
    }
}
