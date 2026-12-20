import AppKit
import SummitKit
import SummitUI
import SwiftUI
import SummitObjC
import PerformEngine

/// `SUMMIT_UITEST=all` or a comma list of flows (library, playlists, perform, map, tree, …) runs scripted-input
/// tests against the app's own invisible window and exits with 0 when every check passed (see mac/UITests/run.sh).
/// `SUMMIT_UITEST_OUT=/path/report.json` writes the results; `SUMMIT_UITEST_SHOTS=/dir` saves a PNG per flow.
@MainActor
enum UITest {
    static var isRequested: Bool { ProcessInfo.processInfo.environment["SUMMIT_UITEST"] != nil }

    /// Tests write playlists, likes and cues: refuse anything but an explicit scratch database (`SUMMIT_CORE_DB`),
    /// never the real ~/summit/data/summit-core.db.
    static func guardDatabase() {
        let s = ProcessInfo.processInfo.environment["SUMMIT_CORE_DB"] ?? ""
        let real = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/summit-core.db").standardizedFileURL.path
        guard !s.isEmpty, URL(fileURLWithPath: s).standardizedFileURL.path != real else {
            FileHandle.standardError.write("SUMMIT_UITEST needs SUMMIT_CORE_DB pointing at a scratch copy (never the real database); got '\(s)'\n".data(using: .utf8)!)
            ProcessExit.leave(3)
        }
    }

    struct Result: Codable { var flow: String; var check: String; var ok: Bool; var detail: String }
    static var results: [Result] = []
    static var flow = ""

    static func run(window: SummitWindow, model: AppModel, delegate: AppDelegate) async {
        UIDriver.installDragCapture()
        SummitLogObjCExceptions()
        FrameDriver.useTimer = true
        model.player.outputMuted = true
        window.alphaValue = 0
        window.ignoresMouseEvents = true      // the window server never routes the user's clicks here
        // On a real screen (fully transparent, click-through, never key, behind everything): scroll and pinch events
        // built from CGEvents carry screen positions, which the system clamps to the displays.
        let origin = NSScreen.screens.first?.frame.origin ?? .zero
        window.setFrame(NSRect(x: origin.x, y: origin.y, width: 1440, height: 900), display: false)
        window.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
        window.orderBack(nil)
        window.uitestKey = true
        let d = UIDriver(window: window)
        let t0 = Date()
        await model.start()
        guard model.library.state.isLoaded else {
            d.log("library didn't load from \(model.api.base)"); ProcessExit.leave(2)
        }
        await d.settle(0.5)
        let env = ProcessInfo.processInfo.environment["SUMMIT_UITEST"] ?? "all"
        let all = UITestFlows.all
        let wanted = env == "all" || env == "1" ? all.map(\.0).filter { $0 != "windowsRelaunch" } : env.split(separator: ",").map(String.init)
        let ctx = UITestContext(d: d, model: model, delegate: delegate)
        for name in wanted {
            guard let f = all.first(where: { $0.0 == name }) else { d.log("unknown flow \(name)"); continue }
            flow = name
            d.log("▶ \(name)")
            let ft = Date()
            await f.1(ctx)
            await shot(name, window: window)
            d.log(String(format: "  (%.1fs)", Date().timeIntervalSince(ft)))
        }
        let failed = results.filter { !$0.ok }
        d.log(String(format: "\nUI tests: %d checks, %d passed, %d failed (%.1fs)", results.count, results.count - failed.count, failed.count, Date().timeIntervalSince(t0)))
        for f in failed { d.log("  FAIL [\(f.flow)] \(f.check) — \(f.detail)") }
        if let out = ProcessInfo.processInfo.environment["SUMMIT_UITEST_OUT"],
           let data = try? JSONEncoder().encode(results) { try? data.write(to: URL(fileURLWithPath: out)) }
        await model.playlists.settle()
        ProcessExit.leave(failed.isEmpty ? 0 : 1)
    }

    static func check(_ ok: Bool, _ name: String, _ detail: @autoclosure () -> String = "") {
        let det = ok ? "" : detail()
        results.append(Result(flow: flow, check: name, ok: ok, detail: det))
        print("  \(ok ? "✓" : "✗") \(name)\(ok ? "" : " — \(det)")"); fflush(stdout)
    }

    static func shot(_ name: String, window: NSWindow) async {
        guard let dir = ProcessInfo.processInfo.environment["SUMMIT_UITEST_SHOTS"] else { return }
        let view = window.contentView!.superview ?? window.contentView!
        view.layoutSubtreeIfNeeded(); view.displayIfNeeded()
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("uitest-\(name).png"))
    }
}

/// What a flow gets: the driver, the app's stores, and shortcuts.
@MainActor
struct UITestContext {
    let d: UIDriver
    let model: AppModel
    let delegate: AppDelegate
    var library: LibraryStore { model.library }
    var playlists: PlaylistStore { model.playlists }
    var player: PlayerStore { model.player }
    var router: Router { model.router }

    func go(_ s: Screen, _ param: String? = nil) async {
        router.go(s, param)
        await d.settle(0.5)
    }
    func key(_ k: UIDriver.Key, _ mods: NSEvent.ModifierFlags = []) async { await d.key(k, mods: mods, delegate: delegate) }
    func check(_ ok: Bool, _ name: String, _ detail: @autoclosure () -> String = "") { UITest.check(ok, name, detail()) }
    /// Waits up to `timeout` for `cond`, then records the check.
    func expect(_ name: String, timeout: Double = 3, _ detail: @autoclosure () -> String = "", _ cond: () -> Bool) async {
        let ok = await d.until(timeout, cond)
        UITest.check(ok, name, detail())
    }
    var lastToast: String? { model.toasts.history.last }
}
