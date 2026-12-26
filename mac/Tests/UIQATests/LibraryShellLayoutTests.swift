import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit
@testable import SummitUI

/// [fixlib] Library / Explore / Settings / shell layout at every full-screen size, English
/// (QA: mac/QA/library-explore-settings.md):
/// - every track table's last column (TIME) lies inside its table with room to spare, its values and header untruncated;
/// - the sidebar can always be brought back once collapsed, and its width stays within its cap whatever was dragged;
/// - collapsed, the top bar doesn't keep a traffic-light gap where there are no traffic lights (full screen);
/// - Tree fits itself: every card inside the canvas after opening and after a resize;
/// - Settings uses the width of a full screen (a centred column, not a 720 pt strip on the left).
extension UIQA {
@MainActor @Suite(.serialized) struct LibraryShellLayoutTests {

    static let sizes = UIHost.fullScreenSizes

    /// Library with playlists and likes, so Library, Liked, Playlists and Search all show a track table.
    static func payload() throws -> LibraryPayload {
        let tracks = (0..<60).map { i in
            #"{"id":"t\#(i)","artist":"Artist \#(i % 7)","title":"Test track \#(i) with a fairly long title","album":"Album \#(i % 4)","dur":\#(180 + i * 37),"ext":"wav","bpm":\#(120 + i % 10),"key":"\#(1 + i % 12)A","audition":60,"liked":\#(i % 5 == 0),"added":1792302055,"no":null}"#
        }.joined(separator: ",")
        let ids = (0..<40).map { "\"t\($0)\"" }.joined(separator: ",")
        let liked = stride(from: 0, to: 60, by: 5).map { "\"t\($0)\"" }.joined(separator: ",")
        let json = #"{"tracks":[\#(tracks)],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[{"id":1,"name":"Warm-up","kind":"playlist","ids":[\#(ids)],"version":1}],"folders":[],"liked":[\#(liked)],"rbPlaylists":[],"rekordbox":{}}"#
        return try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
    }

    static func app(_ route: Route) throws -> AppModel {
        let app = AppModel(route: route, snapshot: true)
        let p = try payload()
        app.library.apply(p)
        app.playlists.apply(p)
        return app
    }

    /// Defaults the shell reads, put back after each test.
    static func withDefaults(_ keys: [String], _ body: () async throws -> Void) async rethrows {
        let d = UserDefaults.standard
        let saved = keys.map { d.object(forKey: $0) }
        defer { for (k, v) in zip(keys, saved) { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } } }
        try await body()
    }

    /// `SUMMIT_UIQA_SHOTS=<folder>`: save what a test looked at, for eyeballing (before / after screenshots).
    static func shot(_ h: UIHost, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS"] else { return }
        let v = h.host
        guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
    }

    // MARK: track tables

    /// Window frame (top-left origin) of an AppKit view.
    static func windowFrame(_ v: NSView, in h: UIHost) -> CGRect {
        let r = v.convert(v.bounds, to: nil)
        return CGRect(x: r.minX, y: h.size.height - r.maxY, width: r.width, height: r.height)
    }

    static func tables(in v: NSView) -> [NSScrollView] {
        var out: [NSScrollView] = []
        if NSView.isVeiled(v) { return [] }   // [sw-bugs] a kept screen built at idle, not the one shown
        if let s = v as? NSScrollView, let t = s.documentView as? NSTableView,
           t.tableColumns.contains(where: { $0.identifier.rawValue == TrackColumn.title.rawValue }) { out.append(s) }
        for sub in v.subviews { out += tables(in: sub) }
        return out
    }

    /// Problems with one track table's last column: outside the table, closer than `pad` to its right edge, or cut.
    static func lastColumnProblems(_ scroll: NSScrollView, _ h: UIHost, pad: CGFloat = 12) -> [String] {
        guard let t = scroll.documentView as? NSTableView, !scroll.isHidden, scroll.bounds.width > 0 else { return [] }
        let box = windowFrame(scroll, in: h)
        let cols = t.tableColumns.enumerated().filter { !$0.element.isHidden }
        guard let (i, col) = cols.max(by: { t.rect(ofColumn: $0.offset).maxX < t.rect(ofColumn: $1.offset).maxX }) else { return [] }
        let colRect = windowFrame(t, in: h).minX + t.rect(ofColumn: i).minX
        let colMax = colRect + t.rect(ofColumn: i).width
        let name = col.identifier.rawValue
        var out: [String] = []
        if colMax > box.maxX + 0.5 { out.append("\(name) column ends at \(colMax), past the table's edge \(box.maxX)") }
        // Header: the title (as IceHeaderCell draws it) fits its column, and ends ≥ pad inside the table.
        let titleW = IceHeaderCell.titleWidth(col.headerCell.stringValue)
        if titleW > col.width - 16 + 0.5 { out.append("\(name) header \"\(col.headerCell.stringValue)\" needs \(titleW) pt, has \(col.width - 16)") }
        let headerEnd = col.headerCell.alignment == .right ? colMax - 8 : colRect + 8 + titleW
        if headerEnd > box.maxX - pad + 0.5 { out.append("\(name) header ends \(box.maxX - headerEnd) pt from the table's edge (want ≥ \(pad))") }
        // Values: the visible rows' text fits and ends ≥ pad inside the table.
        let rows = t.rows(in: t.visibleRect)
        for r in rows.location..<min(rows.location + rows.length, rows.location + 8) {
            guard let cell = t.view(atColumn: i, row: r, makeIfNecessary: false) as? NSTableCellView, let f = cell.textField else { continue }
            let fr = windowFrame(f, in: h)
            let need = f.attributedStringValue.size().width
            if need > fr.width + 1 { out.append("\(name) row \(r) \"\(f.stringValue)\" truncated (\(need) > \(fr.width))") }
            if fr.maxX > box.maxX - pad + 0.5 { out.append("\(name) row \(r) text ends \(box.maxX - fr.maxX) pt from the table's edge (want ≥ \(pad))") }
        }
        return out
    }

    @Test(arguments: [Route(.library), Route(.liked), Route(.playlists, "1"), Route(.search, "q:Test track")])
    func lastColumnInsideEveryTrackTable(_ route: Route) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["sidebar.width", "sidebar.collapsed"]) {
                ShellPrefs.collapsed = false
                for size in Self.sizes {
                    let app = try Self.app(route)
                    let h = UIHost(size: size) { RootView().environment(app) }
                    await Task.yield()
                    h.pump(0.7)
                    let tag = "\(route.screen.rawValue) \(Int(size.width))×\(Int(size.height))"
                    Self.shot(h, "\(route.screen.rawValue)-\(Int(size.width))x\(Int(size.height))")
                    let tables = Self.tables(in: h.host)
                    #expect(!tables.isEmpty, "\(tag): no track table on screen")
                    for s in tables {
                        let p = Self.lastColumnProblems(s, h)
                        #expect(p.isEmpty, "\(tag): \(p)")
                    }
                    h.close()
                }
            }
        }
    }

    /// [aklib] The heart is drawn by the row: each row still exposes it as an accessibility button ("Like" /
    /// "Unlike", pressable) at the heart's box, inside the Liked column.
    @Test func drawnHeartIsAnAccessibilityButton() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = try Self.app(Route(.liked))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            await Task.yield()
            h.pump(0.7)
            let scroll = try #require(Self.tables(in: h.host).first)
            let table = try #require(scroll.documentView as? NSTableView)
            #expect(table.numberOfRows > 0)
            let rv = try #require(table.rowView(atRow: 0, makeIfNecessary: true))
            let kids = (rv.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
            let heart = try #require(kids.first { $0.accessibilityRole() == .button })
            #expect(heart.accessibilityLabel() == "Unlike" || heart.accessibilityLabel() == "Like")
            let f = heart.accessibilityFrameInParentSpace()
            #expect(f.width == 20 && f.height == 20, "heart box \(f)")
            let col = table.column(withIdentifier: NSUserInterfaceItemIdentifier(TrackColumn.liked.rawValue))
            if col >= 0 { #expect(table.rect(ofColumn: col).insetBy(dx: -0.5, dy: 0).contains(NSPoint(x: f.midX, y: table.rect(ofColumn: col).midY))) }
        }
    }

    @Test func trackTableDrawsOpaqueSelectedRowsAndRefreshesPreparedBadges() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let savedLights = TrackBadges.hasLights
            let savedStems = TrackBadges.stems
            let savedPair = TrackBadges.pair
            defer {
                TrackBadges.hasLights = savedLights
                TrackBadges.stems = savedStems
                TrackBadges.pair = savedPair
            }

            var lightIDs: Set<String> = ["t0", "t2"]
            TrackBadges.hasLights = { lightIDs.contains($0) }
            TrackBadges.stems = { $0 == "t0" ? .ready : nil }
            TrackBadges.pair = { $0 == "t0" ? .partner : nil }

            let payload = try Self.payload()
            let tracks = payload.tracks
            try #require(tracks.count >= 40)

            let controller = TrackTableController(TrackTableSpec(
                tracks: tracks,
                columns: [.liked, .title, .artist, .album, .bpm, .key, .time],
                selection: ["t0", "t1"],
                playingID: "t0"
            ))
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 300), styleMask: .borderless, backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            defer { w.close() }
            controller.view.frame = NSRect(x: 0, y: 0, width: 1000, height: 300)
            w.contentView = controller.view
            w.orderFront(nil)
            w.layoutIfNeeded()
            w.displayIfNeeded()
            CATransaction.flush()

            let table = controller.tableView
            let vis = table.rows(in: table.visibleRect)
            try #require(vis.length >= 5 && vis.length < tracks.count - 5)

            let wantPrepared = table.visibleRect.insetBy(dx: 0, dy: -table.visibleRect.height).intersection(table.bounds)
            table.prepareContent(in: wantPrepared)
            try await Task.sleep(for: .milliseconds(120))
            w.layoutIfNeeded()
            w.displayIfNeeded()
            CATransaction.flush()

            @MainActor func titleCell(_ rv: IceRowView) -> FastRowView.Cell? {
                rv.cells.first { $0.column.rawValue == TrackColumn.title.rawValue }
            }

            for r in [0, 1, 2, 3] {
                let rv = try #require(table.rowView(atRow: r, makeIfNecessary: false) as? IceRowView)
                let nonTagSubviews = rv.subviews.filter { !($0 is TagChipsCell) }
                #expect(nonTagSubviews.isEmpty, "row \(r) should have zero TextCell or label subviews, found \(nonTagSubviews)")
                let cell = try #require(titleCell(rv), "row \(r) missing title cell in FastRowView.cells")
                #expect(cell.text == tracks[r].title)
            }

            let rv0 = try #require(table.rowView(atRow: 0, makeIfNecessary: false) as? IceRowView)
            let rv1 = try #require(table.rowView(atRow: 1, makeIfNecessary: false) as? IceRowView)
            let rv2 = try #require(table.rowView(atRow: 2, makeIfNecessary: false) as? IceRowView)
            let rv3 = try #require(table.rowView(atRow: 3, makeIfNecessary: false) as? IceRowView)
            #expect(rv0.playing)
            #expect(rv0.isSelected && rv1.isSelected && !rv2.isSelected)
            #expect(titleCell(rv0)?.attributed?.string == "▶ \(tracks[0].title)")
            #expect(titleCell(rv0)?.trailing.count == 3)
            #expect(titleCell(rv1)?.attributed == nil && titleCell(rv1)?.trailing.isEmpty == true)
            #expect(titleCell(rv2)?.attributed == nil && titleCell(rv2)?.trailing.count == 1)
            #expect(titleCell(rv3)?.trailing.isEmpty == true)

            @MainActor func verifyOpaqueAndVisibleTitle(_ rv: IceRowView, label: String) throws {
                let rep = try #require(rv.bitmapImageRepForCachingDisplay(in: rv.bounds))
                rv.cacheDisplay(in: rv.bounds, to: rep)
                let wPx = rep.pixelsWide, hPx = rep.pixelsHigh
                try #require(wPx > 0 && hPx > 0)
                var minAlpha: CGFloat = 1
                for y in 0..<hPx {
                    for x in stride(from: 0, to: wPx, by: 2) {
                        if let c = rep.colorAt(x: x, y: y) {
                            minAlpha = min(minAlpha, c.alphaComponent)
                        }
                    }
                }
                #expect(minAlpha >= 0.999, "\(label): isOpaque row wrote semi-transparent pixel (min alpha \(minAlpha))")

                let titleCol = table.column(withIdentifier: .init(TrackColumn.title.rawValue))
                let colRect = table.rect(ofColumn: titleCol)
                let sx = CGFloat(wPx) / max(1, rv.bounds.width)
                let x0 = max(0, Int((colRect.minX + 8) * sx))
                let x1 = min(wPx, Int((colRect.maxX - 8) * sx))
                var brightPixels = 0
                for y in 0..<hPx {
                    for x in x0..<x1 {
                        guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                        if max(c.redComponent, c.greenComponent, c.blueComponent) > 0.55 {
                            brightPixels += 1
                        }
                    }
                }
                #expect(brightPixels > 20, "\(label): expected visible title text pixels in title column, saw \(brightPixels)")
            }

            try verifyOpaqueAndVisibleTitle(rv0, label: "selected playing+marked row 0")
            try verifyOpaqueAndVisibleTitle(rv1, label: "selected unmarked row 1")
            try verifyOpaqueAndVisibleTitle(rv2, label: "unselected badged row 2")

            let pbRow = PerformBrowserRowView(frame: NSRect(x: 0, y: 0, width: 400, height: 28))
            for (name, match, shift, selected) in [
                ("normal", false, false, false),
                ("match", true, false, false),
                ("shift", false, true, false),
                ("selected", false, false, true),
            ] {
                pbRow.match = match
                pbRow.shift = shift
                pbRow.isSelected = selected
                let rep = try #require(pbRow.bitmapImageRepForCachingDisplay(in: pbRow.bounds))
                pbRow.cacheDisplay(in: pbRow.bounds, to: rep)
                var minAlpha: CGFloat = 1
                for y in 0..<rep.pixelsHigh {
                    for x in stride(from: 0, to: rep.pixelsWide, by: 2) {
                        if let c = rep.colorAt(x: x, y: y) { minAlpha = min(minAlpha, c.alphaComponent) }
                    }
                }
                #expect(minAlpha >= 0.999, "PerformBrowserRowView (\(name)): wrote semi-transparent pixel (min alpha \(minAlpha))")
            }

            var preparedRow: Int?
            table.enumerateAvailableRowViews { v, r in
                if v is IceRowView, !NSLocationInRange(r, vis), r >= 0, r < tracks.count, preparedRow == nil {
                    preparedRow = r
                }
            }
            if preparedRow == nil {
                // Force-materialize an offscreen row view in the table's prepared/available set if responsive scrolling did not overdraw on an alpha-0 window.
                let offscreen = min(tracks.count - 1, vis.location + vis.length + 3)
                _ = table.rowView(atRow: offscreen, makeIfNecessary: true)
                table.enumerateAvailableRowViews { v, r in
                    if v is IceRowView, !NSLocationInRange(r, vis), r >= 0, r < tracks.count, preparedRow == nil {
                        preparedRow = r
                    }
                }
            }
            let prepIndex = try #require(preparedRow, "expected at least one available row outside visibleRect (prepared=\(table.preparedContentRect), visible=\(table.visibleRect))")
            let rvPrep = try #require(table.rowView(atRow: prepIndex, makeIfNecessary: false) as? IceRowView)
            #expect(titleCell(rvPrep)?.trailing.isEmpty == true)

            lightIDs.insert(tracks[3].id)
            lightIDs.insert(tracks[prepIndex].id)
            NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
            #expect(titleCell(rv3)?.trailing.count == 1, "visible row must refresh on TrackBadges.changed")
            #expect(titleCell(rvPrep)?.trailing.count == 1, "prepared row outside visibleRect must refresh on TrackBadges.changed")
            #expect(rv3.subviews.filter { !($0 is TagChipsCell) }.isEmpty)
            #expect(rvPrep.subviews.filter { !($0 is TagChipsCell) }.isEmpty)

            controller.update { $0.playingID = tracks[prepIndex].id }
            #expect(!rv0.playing && titleCell(rv0)?.attributed == nil)
            #expect(rvPrep.playing && titleCell(rvPrep)?.attributed?.string == "▶ \(tracks[prepIndex].title)")
        }
    }

    @Test func snapshotMenuSkipsVeiledTables() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
            let veiledHost = NSView(frame: root.bounds)
            let shownHost = NSView(frame: root.bounds)
            let tracks = try Self.payload().tracks
            let c1 = TrackTableController(TrackTableSpec(tracks: tracks))
            let c2 = TrackTableController(TrackTableSpec(tracks: tracks))
            c1.view.frame = veiledHost.bounds
            c2.view.frame = shownHost.bounds
            veiledHost.addSubview(c1.view)
            shownHost.addSubview(c2.view)
            root.addSubview(veiledHost)
            root.addSubview(shownHost)
            defer { NSView.veiled(veiledHost, false) }
            NSView.veiled(veiledHost, true)

            let found = SnapshotMenu.table(in: root)
            #expect(found === c2.tableView, "SnapshotMenu.table(in:) must skip veiled subviews")
        }
    }

    // MARK: sidebar

    /// Real clicks: "Hide sidebar" on the sidebar gives its room to the screen, "Show sidebar" brings it back.
    @Test func hideAndShowSidebarByClicking() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["sidebar.width", "sidebar.collapsed"]) {
                ShellPrefs.collapsed = false
                let app = try Self.app(Route(.perform))
                let size = UIHost.fullScreen1512
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                await Task.yield()
                h.pump(0.7)
                @MainActor func click(_ anchor: String) throws {
                    let f = try #require(h.frame(anchor), "no \(anchor)")
                    #expect(CGRect(origin: .zero, size: size).contains(f), "\(anchor) is off screen: \(f)")
                    for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                        let e = try #require(NSEvent.mouseEvent(with: t, location: NSPoint(x: f.midX, y: size.height - f.midY), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                windowNumber: h.window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                        h.window.sendEvent(e)
                    }
                    h.pump(0.6)
                }
                Self.shot(h, "sidebar-shown")
                try click("sidebar.hide")
                #expect(ShellPrefs.collapsed)
                #expect((h.frame("sidebar.toggle")?.minX ?? 999) < 30, "the screen didn't take the sidebar's room")
                Self.shot(h, "sidebar-hidden")
                try click("sidebar.toggle")
                #expect(!ShellPrefs.collapsed)
                #expect((h.frame("sidebar.toggle")?.minX ?? 0) > 150, "the sidebar didn't come back")
            }
        }
    }

    @Test func collapsedSidebarCanBeRestoredAndTopBarHasNoGap() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["sidebar.collapsed"]) {
                ShellPrefs.collapsed = true
                for size in Self.sizes {
                    let app = try Self.app(Route(.library))
                    let h = UIHost(size: size) { RootView().environment(app) }
                    await Task.yield()
                    h.pump(0.6)
                    let tag = "\(Int(size.width))×\(Int(size.height))"
                    Self.shot(h, "collapsed-\(Int(size.width))x\(Int(size.height))")
                    // Gone, or (still sliding out) entirely left of the window.
                    #expect((h.frame("sidebar")?.maxX ?? 0) <= 0.5, "\(tag): sidebar still shown while collapsed: \(String(describing: h.frame("sidebar")))")
                    let bounds = CGRect(origin: .zero, size: size)
                    if let t = h.frame("sidebar.toggle") {
                        #expect(bounds.contains(t), "\(tag): the sidebar toggle is off screen: \(t)")
                    } else {
                        Issue.record("\(tag): collapsed sidebar has no on-screen way back (no sidebar.toggle)")
                    }
                    // No traffic lights in a full-screen (here: borderless) window: no 64 pt gap before Back.
                    if let b = h.frame("topbar.back") {
                        #expect(b.minX < (h.frame("sidebar.toggle")?.maxX ?? 0) + 24, "\(tag): Back starts at x = \(b.minX): a traffic-light gap is kept where there are none")
                        #expect((h.frame("sidebar.toggle")?.minX ?? 99) < 30, "\(tag): a traffic-light gap is kept where there are none")
                    }
                    h.close()
                }
            }
        }
    }

    @Test(arguments: UIHost.fullScreenSizes)
    func sidebarWidthStaysWithinItsCap(_ size: CGSize) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["sidebar.width", "sidebar.collapsed"]) {
                ShellPrefs.collapsed = false
                let app = try Self.app(Route(.playlists, "1"))
                let h = UIHost(size: size) { RootView().environment(app) }
                defer { h.close() }
                h.pump(0.5)
                var last: CGFloat = 0
                for w in stride(from: 100.0, through: 900.0, by: 50.0) {
                    ShellPrefs.setStoredWidth(w)
                    h.pump(0.12)
                    await Task.yield()
                    let tag = "\(Int(size.width))×\(Int(size.height)) dragged to \(Int(w))"
                    guard let s = h.frame("sidebar") else { Issue.record("\(tag): no sidebar"); continue }
                    #expect(s.width + 0.5 >= last, "\(tag): wider drag made the sidebar narrower (\(last) → \(s.width))")
                    #expect(s.width <= 360.5 && s.width <= size.width * 0.35, "\(tag): sidebar \(s.width) pt is over its cap")
                    #expect(h.frame("sidebar.divider") != nil, "\(tag): the divider is gone, it can't be dragged back")
                    last = s.width
                }
            }
        }
    }

    // MARK: Tree

    @Test func treeFitsOnOpenAndAfterResize() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["summit.tree", "summit.tree.outline", "summit.tree.pl"]) {
                let tree = TreeModel.shared
                let saved = tree.state
                defer { tree.state = saved }
                for size in Self.sizes {
                    for big in [false, true] {
                    // A tree left over from a smaller window: zoomed out in a corner (QA: it sat in ~25 % of the
                    // canvas), or partly above the top (QA: cards cut at the toolbar).
                    var s = TreeState()
                    let root = s.plant(index: 0, tid: "t0")
                    let kids = s.addChildren(root, (1...8).map { (index: $0, tid: "t\($0)") }, limit: 8)
                    if big { _ = s.addChildren(kids[2], (9...13).map { (index: $0, tid: "t\($0)") }, limit: 8) }
                    s.cam = big ? TreeCamera(x: 40, y: -120, s: 0.55) : TreeCamera(x: 30, y: 20, s: 0.55)
                    tree.state = s
                    let app = try Self.app(Route(.tree))
                    let h = UIHost(size: size) { RootView().environment(app) }
                    await Task.yield()
                    h.pump(0.9)
                    let tag = "\(Int(size.width))×\(Int(size.height)) \(big ? "3 levels" : "2 levels")"
                    @MainActor func check(_ when: String) {
                        guard let canvas = h.frame("tree.canvas") else { Issue.record("\(tag): no tree canvas"); return }
                        // Where each card is drawn: the stage's camera applied to the layout, in the canvas. (The
                        // cards' own anchors don't follow the camera: it is a render transform, not a layout.)
                        let L = tree.state.layout(), cam = tree.state.cam
                        var cards: [String: CGRect] = [:]
                        for n in tree.state.visible() {
                            guard let p = L.pos[n.id] else { continue }
                            let hgt = n.parent == nil ? TreeState.rootH : TreeState.cardH
                            cards["tree.card.\(n.id)"] = CGRect(x: canvas.minX + cam.x + p.x * cam.s, y: canvas.minY + cam.y + p.y * cam.s,
                                                                width: TreeState.cardW * cam.s, height: hgt * cam.s)
                        }
                        #expect(cards.count == (big ? 14 : 9), "\(tag) \(when): \(cards.count) cards")
                        #expect(abs(tree.stage.width - canvas.width) < 1 && abs(tree.stage.height - canvas.height) < 1,
                                "\(tag) \(when): the tree model thinks the stage is \(tree.stage), the canvas is \(canvas.size)")
                        if !big {
                            // Fits readably: every card inside, and the tree uses the canvas.
                            let out = UIGeometry.outside(cards, bounds: canvas)
                            #expect(out.isEmpty, "\(tag) \(when): cards outside the canvas \(canvas): \(out.map { "\($0) \(cards[$0]!)" })")
                            let all = cards.values.reduce(CGRect.null) { $0.union($1) }
                            #expect(all.width >= canvas.width * 0.5 || all.height >= canvas.height * 0.5,
                                    "\(tag) \(when): tree \(all.size) in canvas \(canvas.size) isn't fitted")
                        } else {
                            // Too big to fit readably: the focused song is in view at a readable size.
                            let f = cards["tree.card.\(root)"]
                            #expect(f.map { canvas.insetBy(dx: -0.5, dy: -0.5).contains($0) } == true, "\(tag) \(when): focused card \(String(describing: f)) not in \(canvas)")
                            #expect((f?.width ?? 0) >= TreeState.cardW * 0.6, "\(tag) \(when): zoomed out to \(f?.width ?? 0) pt cards")
                        }
                    }
                    Self.shot(h, "tree-\(big ? "3" : "2")levels-\(Int(size.width))x\(Int(size.height))")
                    check("after opening")
                    h.resize(CGSize(width: size.width * 0.8, height: size.height * 0.85))
                    h.pump(0.1)
                    // The stage refits once the size settles (a main-actor task): let it run, then let it animate.
                    try await Task.sleep(for: .milliseconds(400))
                    h.pump(0.6)
                    check("after a resize")
                    h.close()
                    }
                }
            }
        }
    }

    // MARK: Settings

    @Test func settingsUsesTheFullScreenWidth() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.withDefaults(["sidebar.collapsed"]) {
                ShellPrefs.collapsed = false
                for size in Self.sizes {
                    let app = try Self.app(Route(.settings))
                    let h = UIHost(size: size) { RootView().environment(app) }
                    await Task.yield()
                    h.pump(0.6)
                    let tag = "\(Int(size.width))×\(Int(size.height))"
                    Self.shot(h, "settings-\(Int(size.width))x\(Int(size.height))")
                    guard let col = h.frame("settings.column"), let side = h.frame("sidebar") else {
                        Issue.record("\(tag): settings.column / sidebar anchors missing"); h.close(); continue
                    }
                    let left = col.minX - side.maxX, right = size.width - col.maxX
                    #expect(abs(left - right) < 2, "\(tag): Settings column isn't centred (\(left) pt left, \(right) pt right)")
                    #expect(col.width >= min(880, size.width - side.maxX - 64), "\(tag): Settings column only \(col.width) pt wide")
                    h.close()
                }
            }
        }
    }
}
}
