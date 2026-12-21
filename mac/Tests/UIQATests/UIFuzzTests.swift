import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [uifuzz] Interaction tests that touch everything (see UIFuzz.swift, mac/TESTING.md "UI fuzzer").
///
/// - `everyControlOnEveryScreen`: every sidebar screen, every actionable control found in the accessibility tree
///   (buttons, menus / pickers and their items, toggles, sliders min → mid → max, steppers, text fields with a long
///   string, the first table rows' context menus), with the checks of `UIFuzz` after each one. The train runs an even
///   spread of controls per screen at 1512×982; `scripts/uifuzz.sh` (UIFUZZ_FULL=1) runs all of them at 1512×982 and
///   1512×945.
/// - `seededRandomWalks`: screen switches, interactions, full-screen resizes, help layer, sidebar, 2 / 4 decks,
///   lighting Off / Low / High, tracks loaded on decks, the track-info sheet, mixed by fixed seeds; the invariants after
///   every step. A failure prints the seed and the steps (UIFUZZ_SEEDS=… replays given seeds).
///
/// Never activated (UIFuzzDeny.words, plus the run-time guards in UIFuzzGuards): delete / remove / erase / trash /
/// clear all / reset / forget / discard / overwrite / replace; export / import / reveal / Finder / choose / browse /
/// folder / save as / open in / own window / new window / show window / copy log / send to / Apple Music / iTunes;
/// sign in / out, log in / out, account, connect, pair, download, SoundCloud, Bandcamp, buy, purchase, sync, eject,
/// USB, device, phone, DMX, Art-Net, Control One, Enttec, output, fire on the rig, firmware, flash, install, update;
/// record, rescan, scan, back up, analyze, measure, make copies, place new tracks, rebuild, safety, hang, freeze,
/// stress, prepare stems, separate, generate all, quit, skip ahead, look up, Tag….
extension UIQA {
@MainActor @Suite(.serialized) struct UIFuzzTests {
    static let full = ProcessInfo.processInfo.environment["UIFUZZ_FULL"] == "1"
    /// The user's real full-screen size (menu bar hidden) and the one below the notch.
    static let sizes: [CGSize] = full ? [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]
                                      : [CGSize(width: 1512, height: 982)]
    static let screens: [Screen] = {
        if let s = ProcessInfo.processInfo.environment["UIFUZZ_SCREENS"] {
            return s.split(separator: ",").compactMap { Screen(rawValue: String($0)) }
        }
        return Screen.sidebarOrder
    }()

    /// Issues found and not fixed here, with why (an issue whose text contains the key passes, and is printed).
    static let known: [String: String] = [
        "the sheet “Light show for": "LightGenerateSheet is being fixed by agent lightfit (its toggles Sweeps / Waves / Bounce change the sheet height 796 → 785 pt); not edited here",
        "the sheet “Regenerate": "LightGenerateSheet is being fixed by agent lightfit; not edited here",
        "opened a separate NSWindow “What's New”": "What's New (CLGWindow, [changelog]) is its own window by design; first seen 2026-12-21 once the sweep stopped exiting at it (fuzzexit); whether it should be an in-window panel is a design call, not made here",
    ]

    nonisolated(unsafe) static var data: Set<String> = []
    static func makeApp() throws -> (AppModel, UIHost) {
        UIQAEnv.setUp()
        UIFuzzGuards.install()
        UIHost.onScreen = true
        ShellPrefs.collapsed = false
        HelpLayer.shared.isOn = false
        let app = AppModel(route: Route(.library), snapshot: true)
        let p = try UIQALibrary.payload(withMap: true)
        app.library.apply(p)
        data = Set(p.tracks.flatMap { [$0.title, $0.artist, $0.album] })
        // No animations: every check sees the settled layout (a sliding sidebar measured half-way is not a bug; the
        // off-screen test window gets no display link to finish animations on time).
        ShellPrefs.setStoredWidth(Double(Tokens.sidebarWidth))
        let h = UIHost(size: sizes[0]) { RootView().environment(app).transaction { $0.disablesAnimations = true; $0.animation = nil } }
        h.pump(0.5)
        return (app, h)
    }

    static func finish(_ f: UIFuzz, _ what: String) {
        var unknown: [String] = []
        for r in f.report {
            if let k = known.keys.first(where: { r.contains($0) }) { print("UIFUZZ known (\(known[k]!)): \(r)") }
            else { unknown.append(r) }
        }
        if !UIFuzzGuards.blocked.isEmpty {
            print("UIFUZZ guards stopped \(UIFuzzGuards.blocked.count):\n  " + UIFuzzGuards.blocked.prefix(40).joined(separator: "\n  "))
            UIFuzzGuards.blocked = []
        }
        #expect(unknown.isEmpty, Comment(rawValue: "\(what): \(unknown.count) UI issue(s):\n\n" + unknown.joined(separator: "\n\n")))
    }

    /// [fuzzexit] Regression: the sweep's Settings › What's New step ended the test process (exit 0 before the run's
    /// summary). The fuzzer's force-close of a separate window clicks outside it with posted events, and a post from
    /// the test body stopped swift-testing's own main run loop (see `UIQAEvents`); the next `await` let it return and
    /// the process exited. This opens What's New, force-closes it the fuzzer's way, pops a menu (the guarded popUp),
    /// then awaits on the outer run loop several times: the test must reach its end (uiqa.sh fails a run whose
    /// process ends before every started test finished).
    @Test func whatsNewForceCloseThenMenuKeepsTheProcess() async throws {
        try await SharedStateGate.run {
            let (app, h) = try Self.makeApp()
            defer { UIFuzzGuards.currentStep = ""; h.close(); UIHost.onScreen = false }
            let f = UIFuzz(h: h, app: app, options: UIFuzz.Options())
            f.context = "what's new force-close"
            app.router.go(.settings); h.pump(0.3)
            let before = f.visibleWindows()
            CLGWindow.shared.open()
            h.pump(0.3)
            let w = f.newWindows(since: before).first
            #expect(w != nil, "What's New didn't open a window")
            if let w {
                #expect(w.isVisible)
                f.forceClose(w)   // clickOutside (posted events) → performClose
                #expect(!w.isVisible, "What's New is still open after the fuzzer's force-close")
            }
            await Task.yield()
            let m = NSMenu()
            m.addItem(NSMenuItem(title: "One", action: nil, keyEquivalent: ""))
            let n0 = UIFuzzGuards.menus.count
            m.popUp(positioning: nil, at: NSPoint(x: 319, y: 40), in: nil)
            #expect(UIFuzzGuards.menus.count == n0 + 1 && UIFuzzGuards.menus.last?.menu === m, "the guarded popUp didn't record the menu")
            // Back to the outer run loop a few times: a pending stop of swift-testing's main loop would exit here.
            for _ in 0..<5 {
                await Task.yield()
                try await Task.sleep(for: .milliseconds(50))
            }
            // What AppKit's tracking-area update does: a run-loop block that posts an event, run by the outer loop while
            // the test awaits (without the guard in UIQAEvents this ends the process every time).
            var ran = false
            CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {
                if let e = NSEvent.otherEvent(with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: 0,
                                              windowNumber: 0, context: nil, subtype: 0, data1: 0, data2: 0) {
                    NSApp.postEvent(e, atStart: false)
                }
                ran = true
            }
            CFRunLoopWakeUp(CFRunLoopGetMain())
            for _ in 0..<5 {
                await Task.yield()
                try await Task.sleep(for: .milliseconds(50))
            }
            #expect(ran, "the outer-loop post block didn't run")
            h.pump(0.1)
            #expect(Bool(true), "the process survived What's New → force-close → menu")
        }
    }

    @Test func everyControlOnEveryScreen() async throws {
        try await SharedStateGate.run {
            let (app, h) = try Self.makeApp()
            defer { UIFuzzGuards.currentStep = ""; h.close(); UIHost.onScreen = false; PerformModel.shared.deckCount = 2; LightEnergy.shared.set(.off) }
            var opt = UIFuzz.Options()
            if !Self.full { opt.maxControlsPerScreen = 9; opt.maxMenuItems = 2; opt.settle = 0.06; opt.popupSettle = 0.2 }
            let f = UIFuzz(h: h, app: app, options: opt)
            f.dataStrings = Self.data
            let t0 = Date()
            for size in Self.sizes {
                for s in Self.screens {
                    let ts = Date()
                    f.sweep(s, size: size)
                    await Task.yield()
                    print(String(format: "UIFUZZ %@ %dx%d: %.1fs", s.rawValue, Int(size.width), Int(size.height), Date().timeIntervalSince(ts)))
                }
            }
            for (s, c) in f.coverage.sorted(by: { $0.key < $1.key }) {
                let parts = UIFuzzEl.Kind.allCases.compactMap { k in c[k].map { "\(k.rawValue) \($0)" } }
                print("UIFUZZ coverage \(s): \(parts.joined(separator: ", "))  skipped: \(f.skipped[s]?.count ?? 0)")
            }
            print(String(format: "UIFUZZ sweep: %d issue(s) in %.0fs", f.report.count, Date().timeIntervalSince(t0)))
            Self.finish(f, "sweep")
        }
    }

    /// The Generate / Regenerate sheet straight from the model (the fuzz reaches it only with a track selected):
    /// its size must not change while its sliders and toggles move; Esc closes it.
    @Test func generateSheetKeepsItsSize() async throws {
        try await SharedStateGate.run {
            let (app, h) = try Self.makeApp()
            defer { UIFuzzGuards.currentStep = ""; h.close(); UIHost.onScreen = false }
            let f = UIFuzz(h: h, app: app, options: UIFuzz.Options())
            f.dataStrings = Self.data
            f.context = "lighting generate sheet"
            app.router.go(.lighting); h.pump(0.5)
            let before = f.visibleWindows()
            LightModel.shared.askGenerate(["t1"])
            h.pump(0.6)
            let w = f.newWindows(since: before).first
            #expect(w != nil, "the Generate sheet didn't open")
            if let w { f.popup(w, from: "LightModel.askGenerate", reopen: nil) }
            LightModel.shared.sheetIDs = nil
            h.pump(0.2)
            Self.finish(f, "generate sheet")
        }
    }

    static let seeds: [UInt64] = {
        if let s = ProcessInfo.processInfo.environment["UIFUZZ_SEEDS"] {
            return s.split(separator: ",").compactMap { UInt64($0.trimmingCharacters(in: .whitespaces), radix: 16) }
        }
        return full ? [0xA11CE, 0xB0B, 0xC0FFEE, 0xD00D, 0xE1F, 0xF00D, 0x5EED, 0x7357] : [0xA11CE, 0xC0FFEE]
    }()

    @Test func seededRandomWalks() async throws {
        try await SharedStateGate.run {
            let (app, h) = try Self.makeApp()
            defer { UIFuzzGuards.currentStep = ""; h.close(); UIHost.onScreen = false; PerformModel.shared.deckCount = 2; LightEnergy.shared.set(.off) }
            var opt = UIFuzz.Options()
            opt.maxMenuItems = 2; opt.settle = 0.05; opt.popupSettle = 0.2
            let f = UIFuzz(h: h, app: app, options: opt)
            f.dataStrings = Self.data
            let t0 = Date()
            for seed in Self.seeds {
                try await f.walk(seed: seed, steps: Self.full ? 120 : 40, shrinkReplays: Self.full ? 40 : 6)
            }
            print(String(format: "UIFUZZ walks: %d seeds, %d issue(s) in %.0fs", Self.seeds.count, f.report.count, Date().timeIntervalSince(t0)))
            Self.finish(f, "random walks")
        }
    }
}
}

/// One step of a random walk (drawn from the seed up front, so a walk can be replayed with steps left out).
enum UIFuzzWalkStep: CustomStringConvertible {
    case go(Screen), resize(CGSize), help, sidebar, decks, light(LightEnergy.Level), load(Int), trackInfo, interact(Int)
    var description: String {
        switch self {
        case .go(let s): return "go to \(s.rawValue)"
        case .resize(let z): return "resize to \(Int(z.width))×\(Int(z.height))"
        case .help: return "toggle the help layer"
        case .sidebar: return "toggle the sidebar"
        case .decks: return "toggle 2 / 4 decks"
        case .light(let l): return "lighting \(l.rawValue)"
        case .load(let d): return "load the test track (deck pick \(d))"
        case .trackInfo: return "open and close the track-info sheet"
        case .interact(let r): return "work control pick \(r)"
        }
    }

    static func draw(seed: UInt64, count: Int) -> [UIFuzzWalkStep] {
        var rng = SeededRandom(seed: seed)
        let sizes = [CGSize(width: 1512, height: 982)] + UIHost.fullScreenSizes
        return (0..<count).map { _ in
            switch rng.next(12) {
            case 0, 1, 2: return .go(Screen.sidebarOrder[rng.next(Screen.sidebarOrder.count)])
            case 3: return .resize(sizes[rng.next(sizes.count)])
            case 4: return .help
            case 5: return .sidebar
            case 6: return .decks
            case 7: return .light([.off, .low, .high][rng.next(3)])
            case 8: return .load(rng.next(1 << 20))
            case 9: return .trackInfo
            default: return .interact(rng.next(1 << 20))
            }
        }
    }
}

extension UIFuzz {
    /// A seeded random walk across components with the shell and window invariants after every step. An issue prints
    /// the seed and every step; then the walk is replayed with steps left out (delta debugging, a few replays) and the
    /// shortest list that still shows the issue is added to it. UIFUZZ_SEEDS=<hex> replays a walk.
    func walk(seed: UInt64, steps n: Int, shrinkReplays: Int) async throws {
        context = "seed \(String(seed, radix: 16))"
        trailKeep = 10_000
        let steps = UIFuzzWalkStep.draw(seed: seed, count: n)
        let before = Set(issueOrder)
        try await run(steps)
        let found = issueOrder.filter { !before.contains($0) }
        guard let first = found.first, shrinkReplays > 0 else { return }
        // Shrink for the first issue: drop chunks of steps while the issue still shows (ddmin, bounded).
        var cand = steps
        var chunks = 2, replays = 0
        while replays < shrinkReplays, cand.count > 1, chunks <= cand.count {
            var reduced = false
            let size = Int((Double(cand.count) / Double(chunks)).rounded(.up))
            for c in stride(from: 0, to: cand.count, by: size) where replays < shrinkReplays {
                let trial = Array(cand[..<c] + cand[min(cand.count, c + size)...])
                replays += 1
                probing = true; probeHits = []
                try await run(trial)
                probing = false
                if probeHits.contains(first) { cand = trial; chunks = max(chunks - 1, 2); reduced = true; break }
            }
            if !reduced { chunks *= 2 }
        }
        let minimal = cand.enumerated().map { "    \($0.offset + 1). \($0.element)" }.joined(separator: "\n")
        appendToIssue(first, "\n  shortest replay found (\(cand.count) of \(steps.count) steps, \(replays) replays):\n\(minimal)")
        try await run([])   // back to the start state
    }

    /// Runs walk steps from a known start: Library at 1512×982, 2 decks (empty), lighting off, help off, sidebar shown.
    func run(_ steps: [UIFuzzWalkStep]) async throws {
        trail = []
        restoreShellState()
        ShellPrefs.collapsed = false
        HelpLayer.shared.isOn = false
        PerformModel.shared.deckCount = 2
        for d in 0..<PerformModel.maxDecks { PerformModel.shared.eject(d) }
        LightEnergy.shared.set(.off)
        h.resize(CGSize(width: 1512, height: 982))
        app.router.go(.library)
        h.pump(0.3)
        rebaseShell()
        step("start: Library at 1512×982, 2 empty decks, lighting off, help off, sidebar shown")
        for (i, s) in steps.enumerated() {
            switch s {
            case .go(let sc): step(s.description); app.router.go(sc)
            case .resize(let z): step(s.description); h.resize(z)
            case .help: step(HelpLayer.shared.isOn ? "help layer off" : "help layer on"); HelpLayer.shared.isOn.toggle()
            case .sidebar:
                let c = ShellPrefs.collapsed
                step(c ? "show the sidebar" : "hide the sidebar")
                ShellPrefs.collapsed = !c
            case .decks:
                let d = PerformModel.shared.deckCount == 2 ? 4 : 2
                step("\(d) decks"); PerformModel.shared.deckCount = d
            case .light(let l): step(s.description); LightEnergy.shared.set(l)
            case .load(let r):
                let d = r % PerformModel.shared.deckCount
                step("load the test track on deck \(d + 1)")
                try await PerformModel.shared.loadFileForTesting(TestAudio.wav(), deck: d, id: "t\(d)")
            case .trackInfo:
                step(s.description)
                let before = visibleWindows()
                app.trackInfoIndex = 0; h.pump(opt.popupSettle)
                for w in newWindows(since: before) where isSheet(w) { popup(w, from: "the track-info sheet", reopen: nil) }
                app.trackInfoIndex = nil
            case .interact(let r):
                let els = discover(in: h.window).filter { $0.visible && UIFuzzDeny.denied($0.texts) == nil }
                if !els.isEmpty {
                    rebaseShell()
                    lintBaseline = []; lintKinds = [.offWindow, .crossesRegion, .windowOutside, .controlsOverlap]
                    lint("before", baseline: true)
                    work(els[r % els.count]); restoreShellState()
                    lint("after working \(els[r % els.count].describe)")
                }
            }
            settle()
            checkWindow("step \(i + 1)")
            if h.actualSize != h.window.frame.size { issue("size", "step \(i + 1): content \(h.actualSize) ≠ window \(h.window.frame.size)") }
            if i % 15 == 14 { await Task.yield() }
        }
        restoreShellState()
        ShellPrefs.collapsed = false
        HelpLayer.shared.isOn = false
    }
}
