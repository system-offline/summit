import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// The scripted flows. Each drives the real UI with synthetic input and checks the app's state afterwards.
/// Setup that isn't the thing under test (e.g. putting five tracks in a scratch playlist) may call stores directly.
@MainActor
enum UITestFlows {
    static let all: [(String, @MainActor (UITestContext) async -> Void)] = [
        ("library", library),
        ("playlists", playlists),
        ("perform", perform),
        ("map", map),
        ("tree", tree),
        ("tabs", tabs),
        ("windows", UITestWindows.windows),                 // Windows agent: detach, cross-window drag, park, restore
        ("windowsRelaunch", UITestWindows.windowsRelaunch), // second process after `windows` (not part of `all`)
    ]

    // MARK: helpers

    /// The visible track table with the most rows (hidden panes are moved off-screen, so check they're on screen).
    static func mainTable(_ c: UITestContext, rows: Int? = nil) -> NSTableView? {
        let win = c.d.window.contentView!.bounds
        return c.d.tables().filter { t in
            let f = c.d.frame(of: t.enclosingScrollView ?? t)
            return f.intersects(CGRect(x: win.minX, y: 0, width: win.width, height: win.height)) && f.minX >= 0 && f.minX < win.width
        }
        .filter { rows == nil || $0.numberOfRows == rows }
        .max { $0.numberOfRows < $1.numberOfRows }
    }

    static func rowID(_ t: NSTableView, _ row: Int, _ c: UITestContext) -> String? {
        // TrackTable rows show tracks; read the id back through the store by title column order isn't reliable,
        // so ask the selection: select the row and read the store's binding via the table's delegate.
        (t.delegate as? TrackRowsProviding)?.trackID(at: row)
    }

    /// Somewhere in the Playlists list (any of its rows on screen).
    static func plArea(_ c: UITestContext) async -> CGRect? {
        _ = await c.d.until(2) { UIAnchors.frames.keys.contains { $0.hasPrefix("pl.") } }
        return UIAnchors.frames.filter { $0.key.hasPrefix("pl.") && $0.value.minY > 60 && $0.value.maxY < c.d.height - 80 }
            .map(\.value).min { $0.minY < $1.minY }
    }

    /// Scrolls the list under `area` (two-finger swipes) until the anchor shows up.
    static func scrollToAnchor(_ c: UITestContext, _ id: String, in area: CGRect?) async -> CGRect? {
        if let r = await c.d.anchor(id, timeout: 0.5), r.minY > 60, r.maxY < c.d.height - 80 { return r }
        guard let a = area else { return nil }
        let p = CGPoint(x: a.midX, y: min(a.maxY + 200, c.d.height - 200))
        func visible() -> CGRect? {
            guard let r = UIAnchors.frames[id], r.minY > 60, r.maxY < c.d.height - 80 else { return nil }
            return r
        }
        // To the top, then down a page at a time.
        for _ in 0..<6 { await c.d.scroll(at: p, dy: 2000, steps: 2); if let r = visible() { return r } }
        for _ in 0..<40 {
            await c.d.scroll(at: p, dy: -240)
            if let r = visible() { return r }
        }
        return nil
    }

    /// A scratch playlist for tests (made through the store: setup, not the thing under test).
    static func scratchPlaylist(_ c: UITestContext, name: String, ids: [String]) async -> Int? {
        let id = await c.playlists.create(name: name, ids: ids, announce: false, undoable: false)
        await c.d.settle(0.3)
        return id
    }

    // MARK: Library

    static func library(_ c: UITestContext) async {
        await c.go(.library, "songs")
        guard let t = mainTable(c, rows: c.library.tracks.count) else { c.check(false, "songs table on screen"); return }
        c.check(true, "songs table on screen", "")

        // Double-click plays.
        await c.d.doubleClick(c.d.point(row: 3, in: t, column: 2))
        let want = rowID(t, 3, c)
        await c.expect("double-click a row plays it", "playing \(c.player.currentID ?? "nil"), wanted \(want ?? "?")") {
            c.player.currentID != nil && c.player.currentID == want
        }

        // Filter: click the field, type, the list narrows; Esc clears.
        if let f = await c.d.anchor("lib.filter") {
            await c.d.click(c.d.center(f))
            await c.d.type("daft")
            await c.expect("typing in Filter narrows the songs", "rows \(t.numberOfRows)") {
                let n = mainTable(c)?.numberOfRows ?? 0
                return n > 0 && n < c.library.tracks.count
            }
            await c.key(.escape)
            await c.expect("Esc clears the filter", "rows \(mainTable(c)?.numberOfRows ?? -1)") {
                mainTable(c)?.numberOfRows == c.library.tracks.count
            }
        } else { c.check(false, "filter field found") }

        // Multi-select in Liked (click, ⌘-click) and Delete unlikes them; ⌘Z brings them back.
        await c.go(.liked)
        let liked0 = c.library.liked.count
        if liked0 >= 2, let lt = mainTable(c, rows: liked0) {
            await c.d.click(c.d.point(row: 0, in: lt, column: 3))
            await c.d.click(c.d.point(row: 1, in: lt, column: 3), mods: .command)
            c.check(lt.selectedRowIndexes.count == 2, "⌘-click adds a second row to the selection", "selected \(lt.selectedRowIndexes.count)")
            await c.key(.delete)
            await c.expect("Delete unlikes the selected songs", "liked \(c.library.liked.count) of \(liked0)") { c.library.liked.count == liked0 - 2 }
            await c.key(.z, .command)
            await c.expect("⌘Z likes them again", "liked \(c.library.liked.count) of \(liked0)") { c.library.liked.count == liked0 }
        } else { c.check(false, "Liked has 2+ songs on screen", "liked \(liked0)") }

        // Drag a row onto a playlist: hover over the sidebar's Playlists to open it (spring-loading), then drop on a row.
        await c.go(.library, "songs")
        guard let st = mainTable(c, rows: c.library.tracks.count), let pid = await scratchPlaylist(c, name: "UITest Drop", ids: []) else {
            c.check(false, "setup for drag to playlist"); return
        }
        let dragged = rowID(st, 7, c)
        await c.d.click(c.d.point(row: 7, in: st, column: 2))
        guard let nav = await c.d.anchor("nav.playlists") else { c.check(false, "sidebar Playlists item"); return }
        let src = c.d.point(row: 7, in: st, column: 2)
        if let cap = await c.d.startDrag([src, CGPoint(x: src.x + 40, y: src.y + 30), c.d.center(nav)]) {
            c.check(true, "dragging a library row starts a drag session", "")
            _ = await c.d.deliverDropHoverOnly(cap, at: c.d.center(nav), hover: 0.9)
            await c.expect("holding a drag over Playlists opens it", "screen \(c.router.screen)") { c.router.screen == .playlists }
            if let row = await scrollToAnchor(c, "pl.row.\(pid)", in: await plArea(c)) {
                let ok = await c.d.deliverDrop(cap, at: c.d.center(row))
                await c.d.release(at: c.d.center(row))
                c.check(ok, "the playlist row accepts the drop")
                await c.expect("the dragged song is in the playlist", "ids \(c.playlists.playlist(pid)?.ids ?? [])") {
                    dragged != nil && c.playlists.playlist(pid)?.ids == [dragged!]
                }
            } else {
                await c.d.release(at: c.d.center(nav))
                c.check(false, "scratch playlist row visible")
            }
        } else { c.check(false, "dragging a library row starts a drag session") }

        // Drop straight on the sidebar's Playlists item: a menu offers the last playlist used.
        var offered: [TrackMenuItem] = []
        let present = AppModel.presentMenu
        AppModel.presentMenu = { items, _, _ in offered = items }
        let other = c.library.tracks[11].id
        if let nav2 = await c.d.anchor("nav.playlists") {
            let ok = await c.d.dropTracks([other], at: c.d.center(nav2))
            c.check(ok, "dropping on the sidebar's Playlists is accepted")
            await c.expect("…and opens a menu (last used, new playlist, all)", "items \(offered.count)") { offered.count > 3 }
            if case let .action(title, _, _, _, run)? = offered.first {
                c.check(title.contains("UITest Drop"), "the first choice is the last playlist used", title)
                run()
                await c.expect("choosing it adds the song", "ids \(c.playlists.playlist(pid)?.ids ?? [])") {
                    c.playlists.playlist(pid)?.ids.contains(other) == true
                }
            }
        }
        AppModel.presentMenu = present
        c.playlists.delete(pid, announce: false)
    }

    // MARK: Playlists

    static func playlists(_ c: UITestContext) async {
        await c.go(.playlists)
        let before = Set(c.playlists.playlists.map(\.id))
        guard let new = await scrollToAnchor(c, "pl.new", in: await plArea(c)) else { c.check(false, "New playlist row"); return }
        await c.d.click(c.d.center(new))
        await c.expect("clicking New playlist creates one", "") { Set(c.playlists.playlists.map(\.id)).subtracting(before).count == 1 }
        guard let pid = Set(c.playlists.playlists.map(\.id)).subtracting(before).first else { return }
        await c.d.settle(0.4)
        await c.d.type("UITest Inline")
        await c.key(.returnKey)
        await c.expect("typing a name and Return names it in place", "name \(c.playlists.playlist(pid)?.name ?? "-")") {
            c.playlists.playlist(pid)?.name == "UITest Inline"
        }

        // Rename inline: double-click the row.
        if let row = await scrollToAnchor(c, "pl.row.\(pid)", in: await plArea(c)) {
            await c.d.doubleClick(c.d.center(row))
            await c.d.settle(0.4)
            await c.d.type("UITest Renamed")
            await c.key(.returnKey)
            await c.expect("double-click renames in place", "name \(c.playlists.playlist(pid)?.name ?? "-")") {
                c.playlists.playlist(pid)?.name == "UITest Renamed"
            }
        } else { c.check(false, "new playlist row visible") }

        // Songs dropped on the row (like from Finder / another window) are added.
        let ids = c.library.tracks.prefix(6).map(\.id)
        if let row = await scrollToAnchor(c, "pl.row.\(pid)", in: await plArea(c)) {
            let ok = await c.d.dropTracks(Array(ids), at: c.d.center(row))
            await c.expect("dropping songs on a playlist row adds them", "ok \(ok), ids \(c.playlists.playlist(pid)?.ids.count ?? -1)") {
                c.playlists.playlist(pid)?.ids == Array(ids)
            }
        }

        // Reorder by drag inside the playlist's table.
        await c.go(.playlists, String(pid))
        await c.d.settle(0.4)
        if let t = mainTable(c, rows: 6) {
            await c.d.click(c.d.point(row: 0, in: t, column: 3))
            let from = c.d.point(row: 0, in: t, column: 3)
            let to = c.d.point(row: 3, in: t, column: 3)
            let r = await c.d.drag(from: from, to: CGPoint(x: to.x, y: to.y + 6))
            c.check(r == true, "dragging a row inside the playlist is accepted", "\(String(describing: r))")
            await c.expect("…and moves it", "ids \(c.playlists.playlist(pid)?.ids ?? [])") {
                c.playlists.playlist(pid)?.ids == [ids[1], ids[2], ids[3], ids[0], ids[4], ids[5]]
            }
            // Remove + undo.
            let order = c.playlists.playlist(pid)?.ids ?? []
            await c.d.click(c.d.point(row: 1, in: t, column: 3))
            await c.key(.delete)
            await c.expect("Delete removes the selected song", "ids \(c.playlists.playlist(pid)?.ids.count ?? -1)") { c.playlists.playlist(pid)?.ids.count == 5 }
            await c.key(.z, .command)
            await c.expect("⌘Z puts it back in place", "ids \(c.playlists.playlist(pid)?.ids ?? [])") { c.playlists.playlist(pid)?.ids == order }
        } else { c.check(false, "playlist table with 6 rows") }

        // Delete + undo + redo (the Delete item in the header's … menu calls this).
        await c.playlists.settle()
        c.playlists.delete(pid)
        await c.d.settle()
        c.check(!c.playlists.playlists.contains { $0.name == "UITest Renamed" }, "Delete removes the playlist")
        await c.key(.z, .command)
        await c.expect("⌘Z brings the playlist back with its songs", "") {
            c.playlists.playlists.first { $0.name == "UITest Renamed" }?.ids.count == 6
        }
        await c.key(.z, [.command, .shift])
        await c.expect("⇧⌘Z deletes it again (redo)", "") { !c.playlists.playlists.contains { $0.name == "UITest Renamed" } }
        await c.key(.z, .command)
        await c.expect("…and ⌘Z restores it again", "") { c.playlists.playlists.contains { $0.name == "UITest Renamed" } }
        await c.playlists.settle()
        if let p = c.playlists.playlists.first(where: { $0.name == "UITest Renamed" }) { c.playlists.delete(p.id, announce: false) }
    }

    // MARK: Perform

    static func perform(_ c: UITestContext) async {
        await c.go(.perform)
        let m = PerformModel.shared
        m.undoManager = c.model.undoManager
        await c.d.settle(1)
        guard let browser = mainTable(c, rows: c.library.tracks.count) else { c.check(false, "Perform browser table"); return }
        guard let deckA = await c.d.anchor("perf.deck.0"), let deckB = await c.d.anchor("perf.deck.1") else { c.check(false, "deck drop areas"); return }

        // Drag a track from the browser onto deck A.
        await c.d.click(c.d.point(row: 2, in: browser, column: 2))
        let idA = (browser.delegate as? TrackRowsProviding)?.trackID(at: 2)
        let r = await c.d.drag(from: c.d.point(row: 2, in: browser, column: 2), to: c.d.center(deckA))
        c.check(r == true, "deck A accepts a dragged track", "\(String(describing: r))")
        await c.expect("…and loads it", timeout: 10, "deck A \(m.trackIDs[0] ?? "nil") status \(m.decks[0].status)") {
            m.trackIDs[0] != nil && m.trackIDs[0] == idA && m.decks[0].loaded
        }
        guard m.decks[0].loaded else { return }

        // Play, then a drop onto the playing deck is refused with a message.
        if let play = await c.d.anchor("perf.play.0") { await c.d.click(c.d.center(play)) }
        await c.expect("Play starts deck A", timeout: 3) { m.decks[0].playing }
        let toastsBefore = c.model.toasts.history.count
        let other = c.library.tracks[20].id
        _ = await c.d.dropTracks([other], at: c.d.center(deckA))
        await c.d.settle(0.5)
        c.check(m.trackIDs[0] == idA, "a drop onto a playing deck doesn't replace it", "deck A now \(m.trackIDs[0] ?? "nil")")
        c.check(c.model.toasts.history.count > toastsBefore || m.userError != nil, "…and says why",
                "toasts \(c.model.toasts.history.suffix(2))")

        // Click the overview waveform: jumps there, on the beat (phase kept) while playing.
        let waves = c.d.views(PerformWaveView.self).filter { $0.deck == 0 }
        if let ov = waves.first(where: { $0.kind == .overview }) {
            let f = c.d.frame(of: ov)
            let dur = m.decks[0].duration
            let phase0 = beatPhase(m, 0)
            let t0 = c.d.now
            await c.d.click(CGPoint(x: f.minX + f.width * 0.5, y: f.midY))
            await c.d.wait(0.15)
            let pos = m.playhead[0]
            let phase1 = beatPhase(m, 0)
            let elapsed = c.d.now - t0
            c.check(abs(pos - dur * 0.5) < 2.5, "clicking the overview jumps there", String(format: "pos %.2f of %.2f", pos, dur))
            if let p0 = phase0, let p1 = phase1, let bpm = m.decks[0].bpm {
                let len = 60 / bpm
                // Playback moved on `elapsed` since; compare phases modulo a beat, allowing for that.
                var d = abs(p1 - p0 - elapsed).truncatingRemainder(dividingBy: len)
                d = min(d, len - d)
                c.check(d < 0.08, "…landing on the beat (phase kept while playing)", String(format: "phase off by %.3f s", d))
            }
        } else { c.check(false, "overview waveform") }

        // Drag the zoomed waveform to scrub.
        if let zoom = waves.first(where: { $0.kind == .zoom }) {
            let f = c.d.frame(of: zoom)
            let before = m.playhead[0]
            await c.d.path([CGPoint(x: f.midX, y: f.midY), CGPoint(x: f.midX + 200, y: f.midY)], steps: 10, hover: 0)
            await c.d.wait(0.1)
            c.check(m.playhead[0] < before + 0.2, "dragging the waveform right scrubs back", String(format: "%.2f → %.2f", before, m.playhead[0]))
        } else { c.check(false, "zoomed waveform") }

        // Knob: drag up raises it; double-click resets.
        if let k = await c.d.anchor("perf.hi.0") {
            let p = c.d.center(k)
            await c.d.path([p, CGPoint(x: p.x, y: p.y - 40)], steps: 8, hover: 0)
            await c.expect("dragging the HI knob up raises it", "\(m.decks[0].eqHigh)") { m.decks[0].eqHigh > 0.55 }
            let k2 = await c.d.anchor("perf.hi.0")
            await c.d.doubleClick(p)
            await c.expect("double-click resets it", "\(m.decks[0].eqHigh) knob \(k) → \(String(describing: k2)) hit \(c.d.hitChain(p).prefix(4))") { abs(m.decks[0].eqHigh - 0.5) < 0.01 }
        } else { c.check(false, "HI knob") }

        // Hot cue: click an empty pad sets it; ⌘Z clears; ⇧⌘Z sets again; clear + ⌘Z restores.
        // [fixperf] The track comes from the user's library (a scratch copy), so it may already have cues saved: use
        // its first empty pad (clicking a set pad jumps, which isn't undoable; that made "⌘Z clears it" fail).
        if m.decks[0].hotcues.array.allSatisfy({ $0 != nil }) { m.send(.hotcue(deck: 0, index: 7, action: .clear)); await c.d.settle(0.3) }
        let pi = m.decks[0].hotcues.array.firstIndex(where: { $0 == nil }) ?? 7
        if let pad = await c.d.anchor("perf.pad.0.\(pi)") {
            await c.d.click(c.d.center(pad))
            await c.expect("clicking an empty pad sets that hot cue", "pad \(pi + 1)") { m.decks[0].hotcues[pi] != nil }
            let at = m.decks[0].hotcues[pi]
            let um = c.d.window.undoManager
            let why = "undo \(um.map { "\($0.canUndo) '\($0.undoActionName)' same=\($0 === m.undoManager)" } ?? "none") fr \(c.d.window.firstResponder.map { "\(type(of: $0))" } ?? "nil")"
            await c.key(.z, .command)
            await c.expect("⌘Z clears it", why) { m.decks[0].hotcues[pi] == nil }
            await c.key(.z, [.command, .shift])
            await c.expect("⇧⌘Z sets it again at the same time", "\(String(describing: m.decks[0].hotcues[pi])) vs \(String(describing: at))") {
                m.decks[0].hotcues[pi].map { abs($0 - (at ?? -1)) < 0.01 } == true
            }
            m.clearHotcue(0, pi)
            await c.expect("Clear removes it") { m.decks[0].hotcues[pi] == nil }
            await c.key(.z, .command)
            await c.expect("⌘Z after Clear puts it back") { m.decks[0].hotcues[pi] != nil }
        } else { c.check(false, "hot cue pad") }

        // Sync: load B (drop from a hand-made drag), play it, press SYNC: tempo matches A.
        let idB = c.library.tracks.first { $0.id != idA && ($0.bpm ?? 0) > 0 && abs(Double($0.bpm!) - (m.decks[0].bpm ?? 0)) > 2 }?.id ?? other
        _ = await c.d.dropTracks([idB], at: c.d.center(deckB))
        await c.expect("deck B loads a dropped track", timeout: 10) { m.trackIDs[1] == idB && m.decks[1].loaded }
        if let play = await c.d.anchor("perf.play.1") { await c.d.click(c.d.center(play)) }
        if let sync = await c.d.anchor("perf.sync.1") { await c.d.click(c.d.center(sync)) }
        await c.expect("SYNC matches deck B's tempo to A", timeout: 3,
                       "A \(m.decks[0].effectiveBPM ?? 0) B \(m.decks[1].effectiveBPM ?? 0)") {
            guard let a = m.decks[0].effectiveBPM, let b = m.decks[1].effectiveBPM else { return false }
            return abs(a - b) < 0.1 || abs(a - 2 * b) < 0.2 || abs(2 * a - b) < 0.2
        }
        m.togglePlay(0); m.togglePlay(1)
    }

    static func beatPhase(_ m: PerformModel, _ d: Int) -> Double? {
        guard let bpm = m.decks[d].bpm, let f = m.frame else { return nil }
        let len = 60 / bpm
        var p = (m.playhead[d] - f.deck(d).beatOffset).truncatingRemainder(dividingBy: len)
        if p < 0 { p += len }
        return p
    }

    // MARK: Map

    static func map(_ c: UITestContext) async {
        await c.go(.map)
        await c.d.settle(1)
        guard let canvas = c.d.views(MapCanvasView.self).first else { c.check(false, "map canvas"); return }
        let f = c.d.frame(of: canvas)
        let engine = canvas.engine
        let model = canvas.delegate as? MapModel

        // Click a star plays it.
        let proj = engine.projected()
        let star = proj.indices.first { i in
            let p = proj[i]
            return p.z > 0 && p.x > 80 && p.y > 80 && Double(p.x) < f.width - 80 && Double(p.y) < f.height - 80
                && engine.pick(CGPoint(x: CGFloat(p.x), y: CGFloat(p.y))) == i
        }
        if let i = star, let sp = engine.screenPoint(of: i) {
            await c.d.click(CGPoint(x: f.minX + sp.x, y: f.minY + sp.y))
            await c.expect("clicking a star plays it", "playing \(c.player.currentID ?? "nil")") {
                c.player.currentID == c.library.tracks[i].id && model?.current == i
            }
        } else { c.check(false, "a pickable star on screen") }

        // ⌃-drag lasso selects.
        await c.key(.escape)
        let box = [CGPoint(x: f.minX + f.width * 0.2, y: f.minY + f.height * 0.2), CGPoint(x: f.minX + f.width * 0.8, y: f.minY + f.height * 0.2),
                   CGPoint(x: f.minX + f.width * 0.8, y: f.minY + f.height * 0.8), CGPoint(x: f.minX + f.width * 0.2, y: f.minY + f.height * 0.8),
                   CGPoint(x: f.minX + f.width * 0.2, y: f.minY + f.height * 0.25)]
        await c.d.path(box, steps: 6, mods: .control, hover: 0)
        await c.expect("⌃-drag lasso selects the stars inside", "selected \(model?.selection.count ?? -1)") { (model?.selection.count ?? 0) > 10 }

        // Zoom: pinch, ⌘-scroll, double-click.
        let mid = CGPoint(x: f.midX, y: f.midY)
        engine.fit(animate: false); await c.d.settle(0.3)
        var z0 = engine.zoomLevel
        let pinched = await c.d.magnify(at: mid, by: 0.6)
        if pinched {
            await c.d.wait(0.3)
            c.check(engine.zoomLevel > z0 * 1.2, "pinch zooms in", "zoom \(z0) → \(engine.zoomLevel)")
        } else { c.check(false, "magnify events can be synthesized") }
        z0 = engine.zoomLevel
        await c.d.scroll(at: mid, dy: 120, mods: .command)   // two-finger swipe up with ⌘
        await c.d.wait(0.3)
        c.check(engine.zoomLevel > z0 * 1.1, "⌘-scroll (swipe up) zooms in", "zoom \(z0) → \(engine.zoomLevel)")
        // Plain two-finger scroll pans (zoom unchanged).
        z0 = engine.zoomLevel
        await c.d.scroll(at: mid, dy: 80)
        c.check(abs(engine.zoomLevel - z0) < 0.01 * z0, "two-finger scroll pans without zooming", "zoom \(z0) → \(engine.zoomLevel)")
        engine.fit(animate: false); await c.d.settle(0.3)
        z0 = engine.zoomLevel
        let proj2 = engine.projected()
        if let i = proj2.indices.first(where: { proj2[$0].z > 0 && proj2[$0].x > 100 && proj2[$0].y > 100 && Double(proj2[$0].x) < f.width - 100 && Double(proj2[$0].y) < f.height - 100 && engine.pick(CGPoint(x: CGFloat(proj2[$0].x), y: CGFloat(proj2[$0].y))) == $0 }),
           let sp = engine.screenPoint(of: i) {
            await c.d.doubleClick(CGPoint(x: f.minX + sp.x, y: f.minY + sp.y))
            await c.d.wait(1.0)
            c.check(engine.zoomLevel > z0 * 1.2, "double-click a star zooms to it", "zoom \(z0) → \(engine.zoomLevel)")
        }
    }

    // MARK: Tree

    static func tree(_ c: UITestContext) async {
        let tm = TreeModel.shared
        let saved = tm.state
        tm.state = TreeState()
        tm.state.plId = nil
        let seed = c.library.tracks.first { $0.title.count > 3 && ($0.bpm ?? 0) > 0 }!
        // "Explore in Tree" (track menu) plants a tree.
        let item = c.model.trackMenu([seed.id]).compactMap { item -> (@MainActor () -> Void)? in
            if case let .action(t, _, _, _, run) = item, t == L("tm.tree", en: "Explore in Tree", ja: "ツリーでたどる") { return run }
            return nil
        }.first
        item?()
        await c.d.settle(1)
        await c.expect("Explore in Tree plants a tree from the song", timeout: 5) {
            c.router.screen == .tree && tm.state.roots.count == 1 && tm.state.nodes[tm.state.roots[0]]?.tid == seed.id
        }
        guard let root = tm.state.roots.first else { tm.state = saved; return }
        await c.d.settle(1)
        // Expand (if planting didn't already).
        if tm.state.nodes[root]?.kids.isEmpty ?? true, let ex = await c.d.anchor("tree.expand.\(root)") {
            await c.d.click(c.d.center(ex))
        }
        await c.expect("expanding shows similar songs", timeout: 8, "kids \(tm.state.nodes[root]?.kids.count ?? 0)") {
            (tm.state.nodes[root]?.kids.count ?? 0) > 0
        }
        guard let kid = tm.state.nodes[root]?.kids.first, let kidTid = tm.state.nodes[kid]?.tid else { tm.state = saved; return }
        await c.d.settle(0.6)
        let before = Set(c.playlists.playlists.map(\.id))
        if let add = await c.d.anchor("tree.add.\(kid)") {
            await c.d.click(c.d.center(add))
            await c.expect("＋ on a card adds the song to the tree's playlist (made on first add)", timeout: 4) {
                guard let pid = tm.state.plId, let p = c.playlists.playlist(pid) else { return false }
                return p.ids.contains(kidTid)
            }
        } else { c.check(false, "card ＋ button visible") }
        if let pid = tm.state.plId, !before.contains(pid) { await c.playlists.settle(); c.playlists.delete(pid, announce: false) }
        tm.state = saved
    }

    // MARK: tab switch timing

    /// Library tab switches: time from the route change to the window laid out and drawn (synchronously).
    static func tabs(_ c: UITestContext) async {
        await c.go(.library, "songs"); await c.go(.liked); await c.go(.library, "artists")
        var times: [String: [Double]] = [:]
        let seq: [(Screen, String?)] = [(.library, "songs"), (.liked, nil), (.library, "artists"), (.library, "songs"), (.liked, nil), (.library, "artists")]
        let rounds = Int(ProcessInfo.processInfo.environment["SUMMIT_UITEST_ROUNDS"] ?? "") ?? 5
        for _ in 0..<rounds {
            for (s, p) in seq {
                let t0 = CACurrentMediaTime()
                c.router.go(s, p)
                // One run-loop pass lets SwiftUI apply the change (its update runs from a run-loop observer),
                // then lay out and draw the window synchronously.
                UIDriver.pumpRunLoop()
                c.d.window.contentView?.layoutSubtreeIfNeeded()
                c.d.window.displayIfNeeded()
                CATransaction.flush()
                times["\(s.rawValue)\(p.map { ":" + $0 } ?? "")", default: []].append((CACurrentMediaTime() - t0) * 1000)
                await c.d.wait(0.05)
            }
        }
        for (k, v) in times.sorted(by: { $0.key < $1.key }) {
            let s = v.sorted()
            c.d.log(String(format: "  switch → %@: median %.1f ms, max %.1f ms", k, s[s.count / 2], s.last ?? 0))
        }
        let all = times.values.flatMap { $0 }.sorted()
        c.check(all[all.count / 2] < 25, "library tab switch median within two 120 Hz-ish frames incl. full redraw (< 25 ms)",
                String(format: "median %.1f ms", all[all.count / 2]))
    }
}
