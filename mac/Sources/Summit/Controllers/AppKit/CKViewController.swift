import AppKit
import SummitObjC
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

extension ShellScreens {
    /// [akdecks] Controllers in AppKit (AKCTL_LEGACY=1: the SwiftUI `CtlScreen`, for comparisons).
    static func registerControllers() {
        guard ProcessInfo.processInfo.environment["AKCTL_LEGACY"] == nil else { unregister(.controllers); return }
        register(.controllers) { app, _ in CKViewController(app: app) }
    }
}

/// [akdecks] The Controllers screen: tabs (MIDI controllers | Pro DJ Link), devices / maps / rekordbox import on the
/// left, the active map's header, the live monitor and the function table (learn, remove, undo) on the right.
/// Built in steps at idle (each well under 4 ms) once the shell has made it hidden, so the first visit is only a show.
@MainActor final class CKViewController: NSViewController, ShellScreenController {
    let app: AppModel
    var model: CtlModel { CtlModel.shared }
    let root = CKRootView()
    private var obs: [PKObservation] = []
    private var steps: [() -> Void] = []
    private var shown = false
    private var escMonitor: Any?
    private var counted = false
    /// [sw-bugs] A window closed on Controllers never hid it: the 10 Hz read of the controller ran on for good.
    deinit {
        MainActor.assumeIsolated {
            if counted { CtlModel.shared.disappear() }
            if let m = escMonitor { NSEvent.removeMonitor(m) }
        }
    }
    private var sheet: NSViewController?
    /// Each idle build step's duration (ms), for the prebuild test.
    /// The first show's parts (tests).
    static var showMs: [String] = []
    static var stepMs: [Double] = []
    static var stepLog: [String] = []
    static let showDebug = ProcessInfo.processInfo.environment["CK_SHOW_DEBUG"] != nil
    private var stepIndex = 0

    init(app: AppModel) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
        CtlModel.shared.toasts = app.toasts
    }
    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        view = root
        root.vc = self
        steps = [
            { [unowned self] in root.buildHeader() },
            { [unowned self] in root.buildSide() },
            { [unowned self] in root.buildMapHeader() },
            { [unowned self] in root.buildMonitor() },
            { [unowned self] in root.buildAudioOff() },
            { [unowned self] in root.buildTable() },
            { [unowned self] in root.buildLink() },
            { [unowned self] in observe() },
            { CtlModel.shared.preload() },
            // First draws: SF Symbols and glyphs are looked up on a view's first draw (24 ms of CoreUI on the first
            // visit); each part is drawn once offscreen here, while hidden.
            { [unowned self] in root.side?.layoutSubtreeIfNeeded() },
            { [unowned self] in root.layoutSubtreeIfNeeded() },
            { [unowned self] in keptReady = true; keptStep() },
            { [unowned self] in Self.warm(root.mapHeader) },
            { [unowned self] in Self.warm(root.monitor) },
            { [unowned self] in Self.warm(root.functions, from: 0, to: 150) },
            { [unowned self] in Self.warm(root.functions, from: 150, to: 400) },
            { [unowned self] in Self.warm(root.functions, from: 400, to: 900) },
            { [unowned self] in Self.warm(root.side, from: 0, to: 100) },
            { [unowned self] in Self.warm(root.side, from: 100, to: 250) },
            { [unowned self] in Self.warm(root.side, from: 250, to: 350) },
            { [unowned self] in Self.warm(root.side, from: 350, to: 450) },
            { [unowned self] in Self.warm(root.side, from: 450, to: 900) },
            { [unowned self] in Self.warm(root.emptyView) },
            { [unowned self] in root.fitHiddenLink() },
            { [unowned self] in Self.warm(root.link) },
            // Drawn views (rows, buttons) render into their own layer contents now, a few per step (AppKit drops a
            // hidden view's backing store, so drawing them on a reveal was lost; `PKKeptDraw`).
            { [unowned self] in keptStep() },
            { [unowned self] in root.layoutSubtreeIfNeeded(); keptStep() },   // what the data read changed meanwhile
            // The labels' layers too (the first show drew every glyph into new backing stores: 18 ms of
            // CoreGraphics). Each part is shown for one commit under the screen that covers this one, then hidden.
            { [unowned self] in reveal([root.mapHeader, root.monitor, root.tabsView]) },
            // The function table's rows draw into their own contents (above), and skip the redraw the table asks for
            // the first time it is on screen: one commit for its head's labels.
        ] + stride(from: 0, through: 720, by: 96).map { h in { [unowned self] in root.functions?.revealLimit = CGFloat(h); reveal([root.functions]) } } + [
            { [unowned self] in root.functions?.revealLimit = nil; reveal([root.functions]) },
            { [unowned self] in revealSide { $0.frame.minY < 400 } },
            { [unowned self] in revealSide { $0.frame.minY >= 400 } },
            { [unowned self] in reveal([root.emptyView]) },
            { [unowned self] in keptStep() },   // anything the data read meanwhile changed
        ]
        // [int] One `Prewarm` idle step per piece (the shared scheduler: only when the next frame is > 4 ms away).
        Prewarm.idle("controllers") { [weak self] in self?.idleStep() ?? false }
    }

    /// One build step while hidden; true while more remain.
    private func idleStep() -> Bool {
        guard !steps.isEmpty, !shown else { return false }
        let t0 = CACurrentMediaTime(), n0 = PKKeptDraw.count
        steps.removeFirst()()
        Self.stepMs.append((CACurrentMediaTime() - t0) * 1000)
        Self.stepLog.append("s\(stepIndex) \(String(format: "%.1f", Self.stepMs.last!)) r\(PKKeptDraw.count - n0)"); stepIndex += 1
        if steps.isEmpty { root.layoutSubtreeIfNeeded() }   // now, at idle (a pending layout would run on show)
        return !steps.isEmpty
    }
    /// Renders dirty kept-contents views (see `PKKeptDraw`) for up to 3 ms; queues itself again until none is left.
    private func keptStep() {
        if keptPass() { steps.insert({ [unowned self] in keptStep() }, at: 0) }
    }
    /// One ≤ 2.5 ms pass; true while dirty views remain.
    private func keptPass() -> Bool {
        let t0 = CACurrentMediaTime()
        var stack: [NSView] = [root]
        while let v = stack.popLast() {
            if Self.dirty(v), !v.isHidden, v.bounds.width >= 1 {
                v.updateLayer()   // PKKeptDraw
                v.needsDisplay = false
                if CACurrentMediaTime() - t0 > 0.0025 { return true }
            }
            stack.append(contentsOf: v.subviews)
        }
        return false
    }
    /// Data changed while hidden after the build: redraw what it touched at idle, before the next visit.
    private var keptQueued = false, keptReady = false, keptInserted = false
    private func queueKept() {
        guard !shown, !keptQueued else { return }
        if !steps.isEmpty {   // mid-build: redraw before the next step (a reveal would draw it in one go)
            if keptReady, !keptInserted {
                keptInserted = true
                steps.insert({ [unowned self] in keptInserted = false; keptStep() }, at: 0)
            }
            return
        }
        keptQueued = true
        Prewarm.idle("controllers redraw") { [weak self] in
            guard let self, !self.shown else { self?.keptQueued = false; return false }
            let more = self.keptPass()
            if !more { self.keptQueued = false }
            return more
        }
    }
    private static func dirty(_ v: NSView) -> Bool {
        (v as? PKView)?.keptDirty ?? (v as? CKFnRowView)?.keptDirty ?? (v as? CKGroupRowView)?.keptDirty ?? false
    }

    /// Shows the hidden screen with only `parts` in it for one commit (drawn into their layers), while the screen
    /// on top covers it entirely; hidden again at once. Skipped when nothing covers it.
    private func reveal(_ parts: [NSView?]) {
        let ps = parts.compactMap { $0 }
        guard !shown, root.isHidden, let sup = root.superview, let top = sup.subviews.last, top !== root, !top.isHidden,
              top.frame.contains(root.frame), sup.subviews.firstIndex(of: root)! < sup.subviews.firstIndex(of: top)! else { return }
        let others = root.subviews.filter { v in !v.isHidden && !ps.contains { $0 === v } }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        others.forEach { $0.isHidden = true }
        root.isHidden = false
        root.displayIfNeeded()
        root.isHidden = true
        others.forEach { $0.isHidden = false }
        CATransaction.commit()
    }

    /// `reveal` for the left column, only the rows that `pick` chooses (two passes of about half the column each).
    private func revealSide(_ pick: (NSView) -> Bool) { revealRows(root.side, part: root.side, pick) }
    /// `reveal([part])` with only the subviews of `container` that `pick` chooses shown.
    private func revealRows(_ container: NSView?, part: NSView?, _ pick: (NSView) -> Bool) {
        guard let container else { return }
        let parked = container.subviews.filter { !$0.isHidden && !pick($0) }
        parked.forEach { $0.isHidden = true }
        reveal([part])
        parked.forEach { $0.isHidden = false }
    }

    /// Draws a part once into an offscreen bitmap (a band of it, at most its top 900 pt).
    static func warm(_ v: NSView?, from y0: CGFloat = 0, to y1: CGFloat = 900) {
        guard let v, v.bounds.width > 0, v.bounds.height > y0 else { return }
        let r = CGRect(x: 0, y: y0, width: v.bounds.width, height: min(v.bounds.height, y1) - y0)
        guard let rep = v.bitmapImageRepForCachingDisplay(in: r) else { return }
        v.cacheDisplay(in: r, to: rep)
    }

    /// Shown before the idle build finished: the rest now.
    private func finishBuild() {
        while !steps.isEmpty { steps.removeFirst()() }
        root.functions?.revealLimit = nil
    }

    private func observe() {
        guard obs.isEmpty else { return }
        // While hidden (the idle build), each refresh is timed with the build steps.
        func timed(_ name: String = #function, line: Int = #line, _ f: @escaping @MainActor (CKViewController) -> Void) -> PKObservation {
            let name = "obs\(line)"
            return PKObservation { [weak self] in
                guard let self else { return }
                let t0 = CACurrentMediaTime()
                f(self)
                if !self.shown {
                    self.queueKept()
                    Self.stepMs.append((CACurrentMediaTime() - t0) * 1000)
                    Self.stepLog.append("\(name) \(String(format: "%.1f", Self.stepMs.last!))")
                }
            }
        }
        obs = [
            timed { $0.root.refreshHeader() },
            timed { $0.root.refreshSide() },
            timed { $0.root.refreshRight() },
            timed { $0.root.monitor?.refresh() },
            timed { $0.root.functions?.refreshRows() },
            timed { $0.root.functions?.refreshCells() },
            timed { $0.root.link?.refresh() },
            timed { $0.importReportChanged() },
        ]
    }

    func shellScreenDidShow() {
        shown = true
        var t = CACurrentMediaTime()
        func lap(_ n: String) { let x = CACurrentMediaTime(); if Self.showMs.count < 40 { Self.showMs.append("\(n) \(String(format: "%.2f", (x - t) * 1000))") }; t = x }
        finishBuild(); lap("finish")
        root.side?.finishRows()
        if !counted { counted = true; model.appear() }; lap("appear")
        root.syncTab(); lap("tab")
        root.active = true; lap("active")
        if Self.showDebug, let w = view.window {
            // What the switch's frame does, timed here (debug only): layout, drawing, the commit.
            w.contentView?.layoutSubtreeIfNeeded(); lap("winLayout")
            w.displayIfNeeded(); lap("winDisplay")
            let n0 = PKKeptDraw.count
            print("[ckshowdbg] \(Self.showMs.suffix(8)) kept \(PKKeptDraw.count - n0)")
        }
        escMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            // `.onExitCommand`: Esc cancels learning (unless a text field takes it).
            guard e.keyCode == 53, let self, self.root.active, self.model.learning != nil,
                  !(self.view.window?.firstResponder is NSText) else { return e }
            self.model.cancelLearn()
            return nil
        }
    }

    func shellScreenDidHide() {
        root.active = false
        if counted { counted = false; model.disappear() }
        if let m = escMonitor { NSEvent.removeMonitor(m); escMonitor = nil }
    }

    private func importReportChanged() {
        let r = model.importReport
        if let r, sheet == nil {
            let h = NSHostingController(rootView: AnyView(CtlImportSheet(model: model, report: r).environment(app)))
            sheet = h
            presentAsSheet(h)
        } else if r == nil, let s = sheet {
            sheet = nil
            dismiss(s)
        }
    }
}

/// The screen: header (tabs, message), then the MIDI pane or the Pro DJ Link pane.
@MainActor final class CKRootView: PKView {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    weak var vc: CKViewController?
    var model: CtlModel { CtlModel.shared }
    var active = false
    private(set) var tab = 0
    static let tabKey = "controllers.tab"

    // header
    private var tabs: PKSegmented?
    private let message = CKWrap("", font: PKFont.body(11), color: PKColor.muted, lines: 2)
    private var clearMsg: PKIconButton?
    private let headLine = PKHairline(PKColor.line)
    // MIDI pane
    private(set) var side: CKSideView?
    private var sideScroll: NSScrollView?
    private let vline = PKHairline(PKColor.line)
    private(set) var mapHeader: CKMapHeader?
    private let line1 = PKHairline(PKColor.line)
    private(set) var monitor: CKMonitorView?
    private let line2 = PKHairline(PKColor.line)
    private(set) var functions: CKFunctionsView?
    private var empty: CKAudioOffView?
    var emptyView: NSView? { empty }
    var tabsView: NSView? { tabs }
    // Pro DJ Link pane
    private(set) var link: CKLinkView?
    private var linkScroll: NSScrollView?
    private var audioOn = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.backgroundColor = PKColor.bg.cgColor
        layerContentsRedrawPolicy = .never
        uiAnchor("ctl.screen", fit: false)
        setAccessibilityElement(false)
        registerForDraggedTypes([.fileURL])
        tab = UserDefaults.standard.integer(forKey: Self.tabKey)
    }
    required init?(coder: NSCoder) { fatalError() }

    func syncTab() {
        let t = UserDefaults.standard.integer(forKey: Self.tabKey)
        if t != tab { tab = t; tabs?.selected = t; needsLayout = true }
    }

    // MARK: build steps

    func buildHeader() {
        guard tabs == nil else { return }
        let t = PKSegmented([CtlS.tabMidi, CtlS.tabLink], compact: true)
        t.selected = tab
        t.onPick = { [weak self] k in
            guard let self else { return }
            UserDefaults.standard.set(k, forKey: Self.tabKey)
            guard RowStage.live else { self.tab = k; self.needsLayout = true; return }
            // [r35] The button answers in this frame, the panes change places in the next (both at once: up to 15 ms).
            SummitVeilActing(0.1)
            ShellRunLoop.after(0.009) { [weak self] in self?.syncTab() } // ADR-0009
        }
        t.uiAnchor("ctl.tabs")
        tabs = t
        let x = PKIconButton("xmark", size: 9, help: nil) { CtlModel.shared.clearMessage() }
        x.setAccessibilityLabel("Clear")
        clearMsg = x
        [t, message, x, headLine].forEach(addSubview)
    }
    func buildSide() {
        guard side == nil else { return }
        let s = CKSideView()
        side = s
        let sc = CKScroll.make(s)
        sideScroll = sc
        addSubview(sc)
        addSubview(vline)
    }
    func buildMapHeader() {
        guard mapHeader == nil else { return }
        mapHeader = CKMapHeader()
        [mapHeader!, line1].forEach(addSubview)
    }
    func buildMonitor() {
        guard monitor == nil else { return }
        monitor = CKMonitorView()
        [monitor!, line2].forEach(addSubview)
    }
    func buildAudioOff() {
        guard empty == nil else { return }
        empty = CKAudioOffView()
        addSubview(empty!)
    }
    func buildTable() {
        guard functions == nil else { return }
        let f = CKFunctionsView()
        functions = f
        addSubview(f)
    }
    func buildLink() {
        guard link == nil else { return }
        let l = CKLinkView(app: vc?.app)
        link = l
        let sc = CKScroll.make(l)
        linkScroll = sc
        addSubview(sc)
    }

    /// [r35] The pane of the other tab at its size ahead of time: its first layout came with the click.
    func fitHiddenLink() {
        guard tab == 0, let ls = linkScroll, let link, bounds.width > 1 else { return }
        let y0 = Tokens.topBarHeight + PKHairline.px(self)
        place(ls, CGRect(x: 0, y: y0, width: bounds.width, height: bounds.height - y0))
        link.fit(width: bounds.width, minHeight: bounds.height - y0)
        link.layoutSubtreeIfNeeded()
    }

    // MARK: refresh (observation scopes)

    func refreshHeader() {
        let e = model.error, m = model.message
        if let e { message.set(e, color: PKColor.danger) } else { message.set(m ?? "", color: PKColor.muted) }
        needsLayout = true
    }
    func refreshSide() {
        side?.refresh()
        needsLayout = true
    }
    func refreshRight() {
        let on = model.audioOn
        if on != audioOn { audioOn = on; needsLayout = true }
        mapHeader?.refresh()
    }

    // MARK: layout

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        let px = PKHairline.px(self)
        let topH = Tokens.topBarHeight
        if let tabs {
            place(tabs, CGRect(x: Tokens.s4, y: ((topH - tabs.idealHeight) / 2).rounded(), width: tabs.idealWidth, height: tabs.idealHeight))
            // [fixlight] message on the right: error (2 lines, danger) with ×, or a one-line note
            let hasErr = model.error != nil, hasMsg = !message.stringValue.isEmpty
            show(message, hasMsg)
            show(clearMsg!, hasErr)
            var right = w - Tokens.s4
            if hasErr, let x = clearMsg {
                place(x, CGRect(x: right - x.ideal.width, y: (topH - x.ideal.height) / 2, width: x.ideal.width, height: x.ideal.height))
                right -= x.ideal.width + Tokens.s3
            }
            if hasMsg {
                let maxW = max(0, right - (tabs.frame.maxX + Tokens.s3))
                let natural = PKFont.width(message.stringValue, message.font!)
                let mw = min(natural, maxW)
                let mh = message.height(for: mw)
                message.put(x: right - mw, y: ((topH - mh) / 2).rounded(), width: mw)
            }
        }
        place(headLine, CGRect(x: 0, y: topH, width: w, height: px))
        let y0 = topH + px
        let midi = tab == 0
        for v in [sideScroll, vline, mapHeader, line1, monitor, line2, functions, empty] as [NSView?] {
            if let v { show(v, midi) }
        }
        if let ls = linkScroll { show(ls, !midi) }
        if midi {
            let sw: CGFloat = 280
            if let sc = sideScroll, let side {
                place(sc, CGRect(x: 0, y: y0, width: sw, height: h - y0))
                side.fit(width: sw, minHeight: h - y0)
            }
            place(vline, CGRect(x: sw, y: y0, width: px, height: h - y0))
            let x = sw + px, rw = max(0, w - x)
            if let mapHeader, let monitor, let functions, let empty {
                // Audio off: the maps and what each control does can still be looked at; only the live monitor needs it.
                [monitor, line2].forEach { show($0, audioOn) }
                show(empty, !audioOn)
                if audioOn {
                    place(mapHeader, CGRect(x: x, y: y0, width: rw, height: 48))
                    place(line1, CGRect(x: x, y: y0 + 48, width: rw, height: px))
                    let my = y0 + 48 + px
                    place(monitor, CGRect(x: x, y: my, width: rw, height: CKMonitorView.outerHeight))
                    place(line2, CGRect(x: x, y: my + CKMonitorView.outerHeight, width: rw, height: px))
                    let fy = my + CKMonitorView.outerHeight + px
                    place(functions, CGRect(x: x, y: fy, width: rw, height: max(0, h - fy)))
                } else {
                    let eh = empty.height(for: rw)
                    place(empty, CGRect(x: x, y: y0, width: rw, height: eh))
                    place(mapHeader, CGRect(x: x, y: y0 + eh, width: rw, height: 48))
                    place(line1, CGRect(x: x, y: y0 + eh + 48, width: rw, height: px))
                    let fy = y0 + eh + 48 + px
                    place(functions, CGRect(x: x, y: fy, width: rw, height: max(0, h - fy)))
                }
            }
        } else if let ls = linkScroll, let link {
            place(ls, CGRect(x: 0, y: y0, width: w, height: h - y0))
            link.fit(width: w, minHeight: h - y0)
        }
    }

    // MARK: drop a .json map anywhere on the screen

    override func draggingEntered(_ s: NSDraggingInfo) -> NSDragOperation { .copy }
    override func performDragOperation(_ s: NSDraggingInfo) -> Bool {
        let urls = s.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        for u in urls where u.pathExtension == "json" { CtlModel.shared.importFile(u) }
        return true
    }

    // ⌘Z: undo the last learn / remove (only while shown, and not while a text field edits)
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard active, !isHiddenOrVeiled, e.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
              e.charactersIgnoringModifiers == "z", !(window?.firstResponder is NSText), !model.undoStack.isEmpty, tab == 0 else {
            return super.performKeyEquivalent(with: e)
        }
        model.undo()
        return true
    }
}

// MARK: - left column

/// Devices, maps (import / export, yours, built in) and rekordbox's own maps (filter, pick one to import).
@MainActor final class CKSideView: CKDocView {
    var model: CtlModel { CtlModel.shared }
    private let devTitle = CK.caps(CtlS.devices, 9.5)
    private let devNote = CKWrap("", font: PKFont.body(11), color: PKColor.faint)
    private var ports: [CKPortRow] = []
    private let hair1 = PKHairline(PKColor.lineSoft)
    private let mapsTitle = CK.caps(CtlS.maps, 9.5)
    private let importB = PKFlatButton(CtlS.importFile, icon: "square.and.arrow.down", kind: .outline) { CtlModel.shared.importFile() }
    private let exportB = PKFlatButton(CtlS.export, icon: "square.and.arrow.up", kind: .outline) { CtlModel.shared.exportMap() }
    private let yoursTitle = CK.caps(CtlS.savedMaps, 8.5)
    private let noSaved = CKWrap(CtlS.noSaved, font: PKFont.body(10.5), color: PKColor.faint)
    private var savedRows: [CKMapRow] = []
    private let builtinTitle = CK.caps(CtlS.builtinMaps, 8.5)
    private var builtinRows: [CKMapRow] = []
    private let hair2 = PKHairline(PKColor.lineSoft)
    private let rbTitle = CK.caps(CtlS.rekordbox, 9.5)
    private let rbHelp = CKWrap(CtlS.rekordboxHelp, font: PKFont.body(10.5), color: PKColor.faint)
    private let rbMissing = CKWrap(CtlS.rekordboxMissing, font: PKFont.body(10.5), color: PKColor.faint)
    let filter = FlatSearchBox(prompt: CtlS.filter, style: .outlined(fontSize: 11.5))
    private var files: [CKFileRow] = []
    private var rbFilter = ""
    private var lastWidth: CGFloat = 0
    private var minH: CGFloat = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        filter.debounce = 0
        filter.escapePassesThrough = false
        filter.onTextChange = { [weak self] s in self?.setFilter(s) }
        filter.onCommit = { [weak self] s in self?.setFilter(s) }
        filter.uiAnchor("ctl.rb.filter")
        [devTitle, devNote, hair1, mapsTitle, importB, exportB, yoursTitle, noSaved, builtinTitle, hair2, rbTitle, rbHelp, rbMissing, filter]
            .forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }

    private func setFilter(_ s: String) {
        guard s != rbFilter else { return }
        rbFilter = s
        relayout()
    }

    /// Reads the model (in the root's observation scope) and updates the rows.
    func refresh() {
        let on = model.audioOn
        let plist = model.portList, active = model.unit
        let several = model.units.filter { $0.port != nil }.count > 1
        devNote.set(!on ? CtlS.audioOffShort : plist.isEmpty ? CtlS.noPorts : "")
        while ports.count < plist.count { let r = CKPortRow(); ports.append(r); addSubview(r) }
        for (i, r) in ports.enumerated() {
            if i < plist.count { r.set(plist[i], selected: plist[i].unit?.unit == active, alone: !several) }
        }
        for (i, r) in ports.enumerated() { show(r, i < plist.count) }
        exportB.enabled = model.shownMap != nil
        let activeID = model.shownMap?.id
        sync(&savedRows, model.saved, deletable: true, active: activeID, audio: on)
        sync(&builtinRows, model.builtin, deletable: false, active: activeID, audio: on)
        let rb = model.rekordboxFiles
        // While hidden (built ahead), at most 20 new rows per pass; the rest in the next Prewarm passes.
        let hidden = isHiddenOrVeiled
        var made = 0
        while files.count < rb.count, !hidden || made < 20 { let r = CKFileRow(); files.append(r); addSubview(r); made += 1 }
        if files.count < rb.count { Prewarm.next("controllers rows") { [weak self] in self?.refresh() } }
        for (i, r) in files.enumerated() { r.file = i < rb.count ? rb[i] : nil }
        _ = model.rekordboxError
        relayout()
    }
    /// [swlib] Shown before every rekordbox row was made: the rest now, not when the user next stops clicking.
    func finishRows() { if files.count < model.rekordboxFiles.count { refresh() } }
    private func sync(_ rows: inout [CKMapRow], _ maps: [ControllerMapDoc], deletable: Bool, active: String?, audio: Bool) {
        while rows.count < maps.count { let r = CKMapRow(deletable: deletable); rows.append(r); addSubview(r) }
        for (i, r) in rows.enumerated() {
            if i < maps.count { r.set(maps[i], active: maps[i].id == active, audioOn: audio) }
            show(r, i < maps.count)
        }
    }

    func fit(width: CGFloat, minHeight: CGFloat) {
        minH = minHeight
        if width != lastWidth || frame.height < minHeight { lastWidth = width; relayout() }
    }

    /// Lays out the column (SwiftUI: VStack(spacing 12) of three VStack(spacing 6) sections, padding 12).
    func relayout() {
        let w = lastWidth
        guard w > 0 else { return }
        let px = PKHairline.px(self)
        let pad = Tokens.s3, cw = w - 2 * pad
        var outer = CKStack(y: pad, spacing: Tokens.s3)

        // Devices
        var s = CKStack(y: outer.next(0), spacing: 6)
        devTitle.put(x: pad, y: s.next(devTitle.ideal.height))
        show(devNote, !devNote.stringValue.isEmpty)
        if !devNote.stringValue.isEmpty { devNote.put(x: pad, y: s.next(devNote.height(for: cw)), width: cw) }
        for r in ports where !r.isHidden {
            let h = r.height(width: cw)
            place(r, CGRect(x: pad, y: s.next(h), width: cw, height: h))
        }
        outer.y = s.bottom
        place(hair1, CGRect(x: pad, y: outer.next(px), width: cw, height: px))

        // Maps
        s = CKStack(y: outer.next(0), spacing: 6)
        mapsTitle.put(x: pad, y: s.next(mapsTitle.ideal.height))
        let by = s.next(importB.idealHeight)
        place(importB, CGRect(x: pad, y: by, width: importB.idealWidth, height: importB.idealHeight))
        place(exportB, CGRect(x: pad + importB.idealWidth + 8, y: by, width: exportB.idealWidth, height: exportB.idealHeight))
        yoursTitle.put(x: pad, y: s.next(yoursTitle.ideal.height + 4) + 4)
        show(noSaved, model.saved.isEmpty)
        if model.saved.isEmpty { noSaved.put(x: pad, y: s.next(noSaved.height(for: cw)), width: cw) }
        for r in savedRows where !r.isHidden { place(r, CGRect(x: pad, y: s.next(r.rowHeight), width: cw, height: r.rowHeight)) }
        builtinTitle.put(x: pad, y: s.next(builtinTitle.ideal.height + 4) + 4)
        for r in builtinRows where !r.isHidden { place(r, CGRect(x: pad, y: s.next(r.rowHeight), width: cw, height: r.rowHeight)) }
        outer.y = s.bottom
        place(hair2, CGRect(x: pad, y: outer.next(px), width: cw, height: px))

        // rekordbox
        s = CKStack(y: outer.next(0), spacing: 6)
        rbTitle.put(x: pad, y: s.next(rbTitle.ideal.height))
        rbHelp.put(x: pad, y: s.next(rbHelp.height(for: cw)), width: cw)
        let missing = model.rekordboxError != nil
        show(rbMissing, missing)
        show(filter, !missing)
        let count = min(model.rekordboxFiles.count, files.count)
        if missing {
            rbMissing.put(x: pad, y: s.next(rbMissing.height(for: cw)), width: cw)
            for r in files { show(r, false) }
        } else {
            place(filter, CGRect(x: pad, y: s.next(24), width: cw, height: 24))
            let q = rbFilter
            for (i, r) in files.enumerated() {
                let on = i < count && (q.isEmpty || (r.file?.name.localizedCaseInsensitiveContains(q) ?? false))
                show(r, on)
                if on { place(r, CGRect(x: pad, y: (s.next(20) * 2).rounded() / 2, width: cw, height: 20)) }   // y on the pixel grid (the row draws into its own bitmap)
            }
        }
        outer.y = s.bottom
        let h = max(minH, outer.bottom + pad)
        if frame.size != CGSize(width: w, height: h) { setFrameSize(CGSize(width: w, height: h)) }
    }
}

/// A controller: LED, name, Connect; once connected its map under the name; then its settings ("Connects by itself" is its
/// switch: off disconnects it). Click: the right side shows this controller's map, messages and learning.
@MainActor final class CKPortRow: PKView {
    private let led = PKLEDView()
    private let name = CK.text("", PKFont.body(12), PKColor.text)
    private let sub = CK.text("", PKFont.body(10.5), PKColor.faint)
    private let connect = PKFlatButton(CtlS.connect, kind: .outline) { }
    private let az = CKWrap(CtlS.azNote, font: PKFont.body(10), color: PKColor.faint)
    private let mark = PKHairline(PKColor.sign)
    private(set) var item: CtlModel.Port?
    private var selected = false, alone = false
    /// [ctlview] The unit's settings, under its name.
    private let auto = PKFlatButton(CtlUnitS.auto, kind: .outline) { }
    private let jog = PKFlatButton(CtlUnitS.jog, kind: .outline) { }
    private let levels = PKFlatButton(CtlUnitS.levels, kind: .outline) { }
    private var prefs = CtlUnitPrefs()

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        connect.action = { [weak self] in if let p = self?.item?.port { CtlModel.shared.connect(p) } }
        auto.help = CtlUnitS.autoHelp; jog.help = CtlUnitS.jogHelp; levels.help = CtlUnitS.levelsHelp
        auto.uiAnchor("ctl.unit.auto"); jog.uiAnchor("ctl.unit.jog"); levels.uiAnchor("ctl.unit.levels")
        auto.action = { [weak self] in if let i = self?.item { CtlModel.shared.setAuto(i, !CtlUnits.shared.of(i.port).auto) } }
        levels.action = { [weak self] in if let p = self?.item?.port { CtlUnits.shared.change(p) { $0.leaveLevels.toggle() } } }
        jog.action = { [weak self] in
            guard let self, let p = self.item?.port else { return }
            JogTurnView.open(p, state: PKScreenState(), from: self.jog, below: true)
        }
        [mark, led, name, sub, connect, az, auto, jog, levels].forEach(addSubview)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var isAz: Bool { item.map { CtlModel.isXdjAz($0.port) } ?? false }
    private var pickable: Bool { item?.unit != nil && !isAz }

    /// `selected`: the right side shows it; `alone`: the only one there is (nothing to mark).
    func set(_ i: CtlModel.Port, selected s: Bool, alone o: Bool) {
        let p = CtlUnits.shared.of(i.port)
        guard i != item || s != selected || o != alone || p != prefs else { return }
        item = i; selected = s; alone = o; prefs = p
        let u = i.unit, live = u?.connected == true
        name.set(i.port, color: live ? PKColor.hi : PKColor.text, font: PKFont.body(12, live ? .medium : .regular))
        led.set(on: live, busy: false)
        sub.set(u.map { $0.connected ? ($0.map.name == i.port && $0.map.source == "rekordbox" ? CtlS.mapFromRekordbox : $0.map.name) : $0.on ? CtlS.notPlugged : CtlS.isOff } ?? "")
        auto.active = p.auto; levels.active = !p.leaveLevels
        show(az, isAz)
        show(connect, !isAz && !live && i.present)
        show(sub, pickable)
        show(auto, !isAz); show(jog, !isAz && live && u?.map.jogs == true && (s || o)); show(levels, CtlUnits.hasOwnLevels(i.port) && (s || o))   // the rest of the settings: for the one shown
        show(mark, pickable && s && !o)
        toolTip = pickable && !s ? CtlS.showUnit : nil
        setAccessibilityLabel([i.port, sub.stringValue].filter { !$0.isEmpty }.joined(separator: ", "))
        setAccessibilitySelected(s)
        needsLayout = true
    }
    private var lineH: CGFloat { max(name.ideal.height, connect.isHidden ? 0 : connect.idealHeight) }
    private var headH: CGFloat { lineH + (pickable ? sub.ideal.height + 1 : 0) }
    func height(width: CGFloat) -> CGFloat {
        headH + (isAz ? 2 + az.height(for: width - 14) : CGFloat(unitRows(width).count) * (auto.idealHeight + 4))
    }
    /// The settings' buttons, as many to a row as fit.
    private func unitRows(_ width: CGFloat) -> [[PKFlatButton]] {
        var rows: [[PKFlatButton]] = [], x: CGFloat = 0
        for b in [auto, jog, levels] where !b.isHidden {
            if rows.isEmpty || x + b.idealWidth > width { rows.append([]); x = 14 }
            rows[rows.count - 1].append(b)
            x += b.idealWidth + 6
        }
        return rows
    }
    override func layout() {
        super.layout()
        let w = bounds.width, lh = lineH, mid = lh / 2
        if !mark.isHidden { place(mark, CGRect(x: -8, y: 1, width: 2, height: headH - 2)) }
        var ry = headH + 4
        for r in unitRows(w) {
            var x: CGFloat = 14
            for b in r { place(b, CGRect(x: x, y: ry, width: min(b.idealWidth, w - x), height: b.idealHeight)); x += b.idealWidth + 6 }
            ry += auto.idealHeight + 4
        }
        place(led, CGRect(x: 0, y: mid - 3.5, width: 7, height: 7))
        var right = w
        if !connect.isHidden {
            place(connect, CGRect(x: w - connect.idealWidth, y: mid - connect.idealHeight / 2, width: connect.idealWidth, height: connect.idealHeight))
            right = connect.frame.minX - 8
        }
        name.put(x: 14, midY: mid, maxWidth: right - 14)
        if !sub.isHidden { sub.put(x: 14, y: lh, maxWidth: w - 14) }
        if !az.isHidden { az.put(x: 14, y: lh + 2, width: w - 14) }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { if !pickable { super.mouseDown(with: e) } }
    override func mouseUp(with e: NSEvent) {
        if bounds.contains(convert(e.locationInWindow, from: nil)) { _ = accessibilityPerformPress() }
    }
    override func accessibilityPerformPress() -> Bool {
        guard pickable, let u = item?.unit else { return false }
        CtlModel.shared.select(u.unit)
        return true
    }
}

/// A saved / built-in map: name, Use, delete.
@MainActor final class CKMapRow: PKView {
    private let name = CK.text("", PKFont.body(11.5), PKColor.text)
    private let use: PKFlatButton
    private let trash: PKIconButton?
    private var map: ControllerMapDoc?
    private var active = false, audio = false

    init(deletable: Bool) {
        use = PKFlatButton(CtlS.use, kind: .outline) { }
        trash = deletable ? PKIconButton("trash", size: 9, help: nil) { } : nil
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        use.action = { [weak self] in if let m = self?.map { CtlModel.shared.use(m) } }
        trash?.action = { [weak self] in if let m = self?.map { CtlModel.shared.deleteSaved(m) } }
        trash?.setAccessibilityLabel("Delete")
        [name, use].forEach(addSubview)
        if let trash { addSubview(trash) }
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ m: ControllerMapDoc, active a: Bool, audioOn: Bool) {
        guard m != map || a != active || audioOn != audio else { return }
        map = m; active = a; audio = audioOn
        name.set(m.name, color: a ? PKColor.hi : PKColor.text, font: PKFont.body(11.5, a ? .medium : .regular))
        show(use, !a && audioOn)
        needsLayout = true
    }
    var rowHeight: CGFloat {
        max(name.ideal.height, use.isHidden ? 0 : use.idealHeight, trash?.ideal.height ?? 0)
    }
    override func layout() {
        super.layout()
        let mid = bounds.height / 2
        var right = bounds.width
        if let trash {
            let s = trash.ideal
            place(trash, CGRect(x: right - s.width, y: mid - s.height / 2, width: s.width, height: s.height))
            right -= s.width + 6
        }
        if !use.isHidden {
            place(use, CGRect(x: right - use.idealWidth, y: mid - use.idealHeight / 2, width: use.idealWidth, height: use.idealHeight))
            right -= use.idealWidth + 6
        }
        name.put(x: 0, midY: mid, maxWidth: right)
    }
    // Audio off: a click shows that map's controls (nothing is switched).
    override func mouseDown(with e: NSEvent) { if audio { super.mouseDown(with: e) } }
    override func mouseUp(with e: NSEvent) {
        if audio { super.mouseUp(with: e) } else if bounds.contains(convert(e.locationInWindow, from: nil)) { CtlModel.shared.previewID = map?.id }
    }
}

/// One of rekordbox's map files: click to import (report sheet).
@MainActor final class CKFileRow: PKView {
    var file: RekordboxCSVFile? { didSet { if file != oldValue { needsDisplay = true; setAccessibilityLabel(file?.name) } } }
    override init(frame: NSRect) {
        super.init(frame: frame); keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ r: NSRect) {
        guard let f = file else { return }
        let chev = PKFont.symbol("chevron.right", 8, .regular)?.size.width ?? 5
        // As CK.draw, 0.5 pt lower: where SwiftUI's centred Text lands (measured against the SwiftUI screen at 2x).
        let font = PKFont.body(11.5), h = PKFont.lineHeight(font)
        NSAttributedString(string: f.name, attributes: PKFont.attrs(font, kern: 0, color: PKColor.text, truncate: true))
            .draw(with: CGRect(x: 0, y: (bounds.midY - h / 2).rounded(.toNearestOrEven) + 0.5, width: max(0, bounds.width - chev - 8), height: h),
                  options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        PKDraw.symbol("chevron.right", 8, .regular, color: PKColor.faint, center: CGPoint(x: bounds.width - chev / 2, y: bounds.midY))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        if bounds.contains(convert(e.locationInWindow, from: nil)), let f = file { CtlModel.shared.importRekordbox(f) }
    }
    override func accessibilityPerformPress() -> Bool { if let f = file { CtlModel.shared.importRekordbox(f) }; return true }
}

// MARK: - right column

/// The active map: name, source and counts; SHIFT / VINYL|CDJ; Undo.
@MainActor final class CKMapHeader: PKView {
    var model: CtlModel { CtlModel.shared }
    private let name = CK.text("", PKFont.body(14, .semibold), PKColor.hi)
    private let info = CK.text("", PKFont.body(10.5), PKColor.faint)
    private let noMap = PKLabel(CtlS.noMap, font: PKFont.body(13), color: PKColor.muted)
    private let shift = CK.caps("SHIFT", 9, PKColor.cyan)
    private let mode = CK.caps("CDJ", 9, PKColor.faint)
    private let undo = PKFlatButton(CtlS.undo, icon: "arrow.uturn.backward", kind: .outline) { CtlModel.shared.undo() }

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        undo.help = "⌘Z"
        [name, info, noMap, shift, mode, undo].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError() }

    func refresh() {
        let map = model.shownMap
        if let m = map {
            name.set(m.name)
            info.set("\(m.source ?? "") · " + CtlS.mapInfo(m.inputs.count, m.outputs?.count ?? 0))
        }
        show(name, map != nil); show(info, map != nil); show(noMap, map == nil)
        let st = model.audioOn ? model.state : nil
        show(shift, st?.shift == true)
        show(mode, st != nil)
        mode.set(st?.vinyl == true ? "VINYL" : "CDJ")
        undo.enabled = model.audioOn && !model.undoStack.isEmpty
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let w = bounds.width, mid = bounds.height / 2, pad = Tokens.s4
        var right = w - pad
        place(undo, CGRect(x: right - undo.idealWidth, y: mid - undo.idealHeight / 2, width: undo.idealWidth, height: undo.idealHeight))
        right -= undo.idealWidth + Tokens.s3
        if !mode.isHidden { right = mode.put(x: right - mode.ideal.width, midY: mid).minX - Tokens.s3 }
        if !shift.isHidden { right = shift.put(x: right - shift.ideal.width, midY: mid).minX - Tokens.s3 }
        if !noMap.isHidden { noMap.put(x: pad, midY: mid, maxWidth: right - pad) }
        if !name.isHidden {
            let h = name.ideal.height + 1 + info.ideal.height
            let top = (mid - h / 2)
            name.put(x: pad, y: top, maxWidth: right - pad)
            info.put(x: pad, y: top + name.ideal.height + 1, maxWidth: right - pad)
        }
    }
}

/// The live monitor: the last control moved, large, and the four before it.
@MainActor final class CKMonitorView: PKView {
    var model: CtlModel { CtlModel.shared }
    static let history = 4
    static let rowH: CGFloat = 15
    /// SwiftUI: a fixed frame (`CtlMonitorView.height`) plus 8 pt padding above and below.
    static var outerHeight: CGFloat { CtlMonitorView.height + 2 * Tokens.s2 }
    private let title = CK.caps(CtlS.monitor, 9.5)
    private let control = PKLabel("", font: CK.mono(15), color: PKColor.tube)
    private let value = PKLabel("", font: CK.mono(12), color: PKColor.faint)
    private let arrow = NSImageView()
    private let what = CK.text("", PKFont.body(15, .medium), PKColor.green)
    private let emptyNote = PKLabel(CtlS.monitorEmpty, font: PKFont.body(12), color: PKColor.faint)
    private var rows: [(bytes: PKLabel, what: PKLabel)] = []
    private var lastSeq: UInt64 = .max

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        arrow.image = PKFont.symbol("arrow.right", 10, .regular).map { PKDraw.tinted($0, PKColor.faint) }
        arrow.setAccessibilityElement(false)
        for _ in 0..<Self.history {
            let b = PKLabel("", font: CK.mono(10.5), color: PKColor.tube)
            let d = CK.text("", PKFont.body(10.5), PKColor.muted)
            [b, d].forEach { $0.isSelectable = true; $0.passThrough = false; addSubview($0) }
            rows.append((b, d))
        }
        [control, value, what].forEach { $0.isSelectable = true; $0.passThrough = false }
        [title, control, value, arrow, what, emptyNote].forEach(addSubview)
        rows.indices.forEach { rows[$0].bytes.uiAnchor("ctl.monitor.row.\($0)") }
    }
    required init?(coder: NSCoder) { fatalError() }

    func refresh() {
        let mon = model.monitor
        let actions = model.actions
        guard let last = mon.last else {
            lastSeq = .max
            [control, value, arrow, what].forEach { show($0, false) }
            rows.forEach { show($0.bytes, false); show($0.what, false) }
            show(emptyNote, true)
            needsLayout = true
            return
        }
        show(emptyNote, false)
        [control, value, arrow, what].forEach { show($0, true) }
        control.set(last.control)
        value.set("\(last.value)")
        what.set(Self.describe(last, actions), color: last.command == nil ? PKColor.muted : PKColor.green)
        let older = Array(mon.suffix(Self.history + 1).reversed().dropFirst())
        for (i, r) in rows.enumerated() {
            let on = i < older.count
            show(r.bytes, on); show(r.what, on)
            if on { r.bytes.set(older[i].bytes); r.what.set(Self.describe(older[i], actions)) }
        }
        lastSeq = last.seq
        needsLayout = true
    }

    static func describe(_ e: ControllerMonitorEntry, _ actions: [ControllerAction]) -> String {
        var parts: [String] = []
        if !e.label.isEmpty { parts.append(e.label) }
        if parts.isEmpty, let c = e.command, let name = CtlMonitorView.actionName(c["type"]?.string, actions) { parts.append(name) }
        if let n = e.note { parts.append(n) }
        return parts.isEmpty ? CtlS.noCommand : parts.joined(separator: " · ")
    }

    override func layout() {
        super.layout()
        let pad = Tokens.s4, w = bounds.width - 2 * pad
        let tb = title.put(x: pad, y: Tokens.s2)
        let y1 = tb.maxY + 4
        if !emptyNote.isHidden { emptyNote.put(x: pad, y: y1, maxWidth: w); return }
        // HStack(alignment: .firstTextBaseline, spacing: 10): control, value (28 wide), arrow, what
        let fBig = PKFont.body(15, .medium)
        let tops = [CK.mono(15), CK.mono(12), fBig].map { $0 }
        let base = tops.map { CK.baseline($0, top: 0) }.max()!
        let lineTop = y1, b = lineTop + base
        var x = pad
        let cb = control.put(x: x, y: CK.baselineTop(CK.mono(15), baseline: b))
        x = cb.maxX + 10
        value.put(x: x, y: CK.baselineTop(CK.mono(12), baseline: b), maxWidth: 28)
        x += 28 + 10
        let isz = arrow.image?.size ?? CGSize(width: 10, height: 9)
        place(arrow, CGRect(x: x, y: (b - CK.mono(12).capHeight / 2 - isz.height / 2).rounded(), width: isz.width, height: isz.height))
        x += isz.width + 10
        what.put(x: x, y: CK.baselineTop(fBig, baseline: b), maxWidth: pad + w - x)
        let lineH = tops.map { CK.baselineTop($0, baseline: b) + PKFont.lineHeight($0) }.max()! - lineTop
        var y = (lineTop + lineH + 4).rounded()
        for r in rows where !r.bytes.isHidden {
            r.bytes.put(x: pad, midY: y + Self.rowH / 2, maxWidth: 70)
            r.what.put(x: pad + 78, midY: y + Self.rowH / 2, maxWidth: w - 78)
            y += Self.rowH
        }
    }
}

/// Audio off: what the pane needs, and Start audio.
@MainActor final class CKAudioOffView: PKView {
    private let text = CKWrap(CtlS.needsAudio, font: PKFont.body(11.5), color: PKColor.muted)
    private let line = PKHairline(PKColor.line)
    private let start = PKFlatButton(CtlS.startAudio, icon: "power", kind: .primary) {
        PerformModel.shared.startAudio()
        CtlModel.shared.poll()
    }
    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        layer?.backgroundColor = NSTokens.panel.cgColor
        [text, start, line].forEach(addSubview)
        uiAnchor("ctl.audioOffBanner")
    }
    required init?(coder: NSCoder) { fatalError() }
    private func textWidth(_ w: CGFloat) -> CGFloat { max(40, w - 2 * Tokens.s4 - start.idealWidth - Tokens.s3) }
    func height(for w: CGFloat) -> CGFloat { max(start.idealHeight, text.height(for: textWidth(w))) + 2 * Tokens.s2 }
    override func layout() {
        super.layout()
        let tw = textWidth(bounds.width), th = text.height(for: tw), px = PKHairline.px(self)
        text.put(x: Tokens.s4, y: ((bounds.height - th) / 2).rounded(), width: tw)
        place(start, CGRect(x: bounds.width - Tokens.s4 - start.idealWidth, y: ((bounds.height - start.idealHeight) / 2).rounded(), width: start.idealWidth, height: start.idealHeight))
        place(line, CGRect(x: 0, y: bounds.height - px, width: bounds.width, height: px))
    }
}
