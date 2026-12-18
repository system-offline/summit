import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Detached windows (Windows agent). `windows`: detach by dragging a sidebar item out and by ⇧⌘N, drag tracks from the
/// main window's Library onto a Perform deck and a playlist in other windows, navigation follows a screen into its
/// window, Window menu lists them, a miniaturised window parks its content (Perform's display link stops), Back to main
/// window, closing tears the screen down, and quit → restore puts windows back at their frames. It leaves a Map and a
/// Visualizer window saved for `windowsRelaunch`, which runs in a second process (a real relaunch: run.sh windows,
/// then run.sh windowsRelaunch) and checks they come back where they were.
@MainActor
enum UITestWindows {
    static let expectKey = "windows.expect"

    static func windows(_ c: UITestContext) async {
        guard let wm = ShellWindows.shared else { c.check(false, "window manager"); return }
        for e in wm.entries { wm.close(e) }
        wm.clearSaved()
        await c.go(.library, "songs")

        // 1. Drag the sidebar's Perform item out of the window.
        guard let nav = await c.d.anchor("nav.perform") else { c.check(false, "sidebar Perform item"); return }
        let p = c.d.center(nav)
        let outside = CGPoint(x: c.d.window.frame.width + 160, y: p.y + 40)
        await c.d.path([p, CGPoint(x: p.x + 30, y: p.y), CGPoint(x: p.x + 300, y: p.y + 20), outside], steps: 10, hover: 0)
        await c.expect("dragging Perform out of the sidebar opens it in its own window", timeout: 2) { wm.entry(slot: .perform) != nil }
        let perf = wm.entry(slot: .perform) ?? wm.open(.screen(.perform))
        c.check(c.router.screen == .library, "…and the main window stays on Library", "main on \(c.router.screen)")
        c.check(perf.window.title.contains(Screen.perform.title), "the window is titled after its screen", perf.window.title)
        await c.expect("the sidebar marks Perform as open in its own window", timeout: 2) { UIAnchors.frames["nav.win.perform"] != nil }
        let d2 = UIDriver(window: perf.window)
        await d2.settle(1.5)

        // 2. Drag a song from the main window's Library onto deck A in the Perform window.
        let m = PerformModel.shared
        m.undoManager = c.model.undoManager
        guard let table = UITestFlows.mainTable(c, rows: c.library.tracks.count),
              let deckA = await d2.anchor("perf.deck.0", timeout: 4) else { c.check(false, "library table and Perform deck A"); return }
        await c.d.click(c.d.point(row: 4, in: table, column: 2))
        let id = (table.delegate as? TrackRowsProviding)?.trackID(at: 4)
        let src = c.d.point(row: 4, in: table, column: 2)
        if let cap = await c.d.startDrag([src, CGPoint(x: src.x + 40, y: src.y + 30), CGPoint(x: src.x + 90, y: src.y + 60)]) {
            let ok = await d2.deliverDrop(cap, at: d2.center(deckA))
            c.check(ok, "deck A in the Perform window accepts a song dragged from the main window")
            await c.expect("…and loads it", timeout: 10, "deck A \(m.trackIDs[0] ?? "nil")") { id != nil && m.trackIDs[0] == id }
        } else { c.check(false, "dragging a library row starts a drag session") }

        // 3. Navigating to Perform from the main window brings its window forward instead of showing it twice.
        c.router.go(.perform)
        await c.d.settle(0.2)
        c.check(c.router.screen == .library && wm.activeID == perf.id, "going to Perform in the main window focuses its window",
                "main \(c.router.screen), active \(String(describing: wm.activeID))")
        wm.testActivate(nil)

        // 4. ⇧⌘N on the current screen (Playlists) moves it to its own window; the main window goes back.
        await c.go(.playlists)
        await c.key(.n, [.command, .shift])
        await c.expect("⇧⌘N opens the current screen (Playlists) in a new window", timeout: 2) { wm.entry(slot: .playlists) != nil }
        c.check(c.router.screen == .library, "…and the main window goes back to where it was", "main on \(c.router.screen)")
        if let pls = wm.entry(slot: .playlists), let pid = await UITestFlows.scratchPlaylist(c, name: "UITest Windows", ids: []) {
            let d3 = UIDriver(window: pls.window)
            await d3.settle(0.8)
            let c3 = UITestContext(d: d3, model: c.model, delegate: c.delegate)
            if let row = await UITestFlows.scrollToAnchor(c3, "pl.row.\(pid)", in: await UITestFlows.plArea(c3)),
               let t = UITestFlows.mainTable(c, rows: c.library.tracks.count) {
                let id2 = (t.delegate as? TrackRowsProviding)?.trackID(at: 9)
                let s2 = c.d.point(row: 9, in: t, column: 2)
                if let cap = await c.d.startDrag([s2, CGPoint(x: s2.x + 40, y: s2.y + 30), CGPoint(x: s2.x + 90, y: s2.y + 60)]) {
                    let ok = await d3.deliverDrop(cap, at: d3.center(row))
                    c.check(ok, "a playlist in the Playlists window accepts a song from the main window")
                    await c.expect("…and the song is in it", "ids \(c.playlists.playlist(pid)?.ids ?? [])") {
                        id2 != nil && c.playlists.playlist(pid)?.ids == [id2!]
                    }
                } else { c.check(false, "second drag session") }
            } else { c.check(false, "scratch playlist row visible in the Playlists window") }
            await shots(c, [c.d.window, perf.window, pls.window], name: "windows-three")
            // 5. Back to main window (the bar's button).
            if let b = await d3.anchor("win.back.screen.playlists") {
                wm.testActivate(pls)
                await d3.click(d3.center(b))
                wm.testActivate(nil)
                await c.expect("“Back to main window” closes it and shows Playlists in the main window", timeout: 2) {
                    wm.entry(slot: .playlists) == nil && c.router.screen == .playlists
                }
            } else { c.check(false, "Back to main window button") }
            c.playlists.delete(pid, announce: false)
            await c.go(.library, "songs")
        }

        // 6. The Window menu lists the screen windows.
        let titles = NSApp.windowsMenu?.items.map(\.title) ?? []
        c.check(titles.contains(perf.window.title), "the Window menu lists the Perform window", "\(titles)")

        // 7. Zero cost when hidden: a miniaturised window parks its content (Perform's display link stops) and gets it back.
        c.check(m.isDriving, "Perform's frame driver runs while its window shows")
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: perf.window)
        await d2.settle(0.3)
        c.check(wm.isParked(perf.window) && !m.isDriving, "miniaturised: content parked and Perform's frames stop",
                "parked \(wm.isParked(perf.window)) driving \(m.isDriving)")
        NotificationCenter.default.post(name: NSWindow.didDeminiaturizeNotification, object: perf.window)
        await d2.settle(0.3)
        c.check(!wm.isParked(perf.window) && m.isDriving && m.trackIDs[0] == id, "restored: frames run again, deck A still loaded",
                "driving \(m.isDriving)")

        // 8. Closing tears the screen down and forgets it.
        let pw = perf.window!
        pw.performClose(nil)
        await c.d.settle(0.3)
        c.check(wm.entry(slot: .perform) == nil && pw.contentView == nil, "closing the window removes it and its content")
        c.check(!m.isDriving, "…Perform's display link is gone with it")
        c.check(!wm.savedStates().contains { $0.kind == .screen(.perform) }, "…and it isn't restored next launch")
        c.check(m.trackIDs[0] == id, "the shared engine keeps deck A loaded (one engine for all windows)")

        // 9. Quit and restore (in process): a Map and a Visualizer window come back at their frames.
        let map = wm.open(.screen(.map))
        let viz = wm.open(.visualizer)
        let o = NSScreen.screens.first?.frame.origin ?? .zero
        map.window.setFrame(NSRect(x: o.x + 120, y: o.y + 160, width: 900, height: 600), display: false)
        viz.window.setFrame(NSRect(x: o.x + 300, y: o.y + 200, width: 820, height: 520), display: false)
        wm.save()
        let want = [map.window.frame, viz.window.frame].map { NSStringFromRect($0) }
        wm.store?.set(want, forKey: expectKey)
        await d2.settle(0.5)
        wm.simulateQuit()
        c.check(wm.entries.isEmpty && wm.savedStates().count == 2, "quitting closes the windows but remembers them",
                "\(wm.savedStates().map(\.kind.key))")
        wm.restore()
        await c.d.settle(0.5)
        let got = [wm.entry(kind: .screen(.map))?.window.frame, wm.entry(kind: .visualizer)?.window.frame].map { $0.map(NSStringFromRect) ?? "-" }
        c.check(got == want, "restore reopens them at the same frames", "\(got) vs \(want)")
        await shots(c, [c.d.window] + wm.entries.map { $0.window }, name: "windows-restored")
        // Left open and saved for windowsRelaunch.
    }

    /// Second process: the windows the first run left are restored at launch (AppDelegate calls restore()).
    static func windowsRelaunch(_ c: UITestContext) async {
        guard let wm = ShellWindows.shared else { c.check(false, "window manager"); return }
        let want = wm.store?.stringArray(forKey: expectKey) ?? []
        c.check(want.count == 2, "the first run left two windows saved", "\(want)")
        let got = [wm.entry(kind: .screen(.map))?.window.frame, wm.entry(kind: .visualizer)?.window.frame].map { $0.map(NSStringFromRect) ?? "-" }
        c.check(got == want, "after a relaunch the Map and Visualizer windows are back at their frames", "\(got) vs \(want)")
        if let map = wm.entry(kind: .screen(.map)) {
            c.check(map.router.screen == .map && c.router.screen != .map, "the Map window shows the Map; the main window doesn't",
                    "main \(c.router.screen)")
            await UIDriver(window: map.window).settle(2)
        }
        await c.go(.library, "songs")
        await shots(c, [c.d.window] + wm.entries.map { $0.window }, name: "windows-relaunch")
        for e in wm.entries { wm.close(e) }
        wm.clearSaved()
        wm.store?.removeObject(forKey: expectKey)
        c.check(wm.entries.isEmpty && wm.savedStates().isEmpty, "cleanup: windows closed, nothing saved")
    }

    /// One PNG per window plus all of them side by side (scaled to a common height).
    static func shots(_ c: UITestContext, _ windows: [NSWindow], name: String) async {
        guard let dir = ProcessInfo.processInfo.environment["SUMMIT_UITEST_SHOTS"] else { return }
        var reps: [NSBitmapImageRep] = []
        for w in windows {
            guard let v = w.contentView?.superview ?? w.contentView else { continue }
            v.layoutSubtreeIfNeeded(); v.displayIfNeeded()
            guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { continue }
            v.cacheDisplay(in: v.bounds, to: rep)
            reps.append(rep)
        }
        let h: CGFloat = 900
        let sizes = reps.map { CGSize(width: $0.size.width * h / $0.size.height, height: h) }
        let total = CGSize(width: sizes.reduce(0) { $0 + $1.width } + CGFloat(max(reps.count - 1, 0)) * 24, height: h)
        let img = NSImage(size: total)
        img.lockFocus()
        NSColor.black.setFill(); NSRect(origin: .zero, size: total).fill()
        var x: CGFloat = 0
        for (r, s) in zip(reps, sizes) { r.draw(in: NSRect(x: x, y: 0, width: s.width, height: s.height)); x += s.width + 24 }
        img.unlockFocus()
        if let t = img.tiffRepresentation, let b = NSBitmapImageRep(data: t), let png = b.representation(using: .png, properties: [:]) {
            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("uitest-\(name).png"))
        }
    }
}
