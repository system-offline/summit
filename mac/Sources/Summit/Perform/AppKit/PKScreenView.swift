import AppKit
import SummitObjC
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] Perform's screen in AppKit: header · alert · zoomed waveforms · deck rows (deck | mixer | deck per pair) ·
// FX strip · browser area, laid out by hand once per size and deck count. A 2 ⇄ 4 deck switch shows / hides kept
// views and moves frames: nothing is rebuilt or re-measured. Seams (SwiftUI islands, `PKIsland`): the header, the
// alert, the zoom buttons, and the FX strip and the browser area (agent aklower replaces those two: `fxSlot`,
// `lowerSlot`). Deck count isn't hard-coded: rows = ⌈deckCount / 2⌉, views made for whichever decks are shown.

@MainActor final class PKScreenView: PKView {
    /// [r33] Hidden (veiled): no clicks. AppKit offers one the shown screen didn't take to the views behind it, one by one.
    override func hitTest(_ point: NSPoint) -> NSView? { NSView.isVeiled(self) ? nil : super.hitTest(point) }
    let model: PerformModel
    let state: PKScreenState
    let ui: PerformScreenUI
    let browser: PerformBrowserState

    private var header: PKHeaderView!
    private var alert: PKAlertView!
    private var zoomButtons: PKZoomButtons!
    /// [akdecks] Seams for agent aklower: the FX strip and the browser area (sidebar · browser · controller panel).
    var fxSlot: NSView! { didSet { if let o = oldValue, o !== fxSlot { o.removeFromSuperview() }; if let f = fxSlot, f.superview !== self { addSubview(f) }; needsLayout = true } }
    var lowerSlot: NSView! { didSet { if let o = oldValue, o !== lowerSlot { o.removeFromSuperview() }; if let f = lowerSlot, f.superview !== self { addSubview(f) }; needsLayout = true } }
    /// The FX slot's height (an island reports its fitting height; an AppKit replacement sets this).
    var fxHeight: (() -> CGFloat)?

    /// [sampler] Under the FX strip, made with the screen (its frame poll keeps what a controller changes).
    let sampler = PKSamplerView()
    private var samplerOpen = false

    private var lanes: [PKZoomLane] = []
    /// [swcpu] Draws every zoomed lane, under them, in one Metal layer.
    let waves: PerformWaveLanesView
    private var decks: [PKDeckView] = []
    private var mixers: [PKMixerView] = []
    private var rows: [PKView] = []
    private var lines: [PKHairline] = []
    private var lineIndex = 0
    private let displayHost = PerformDisplayLinkHost.HostView()
    private var obs: PKObservation?
    private var deckCount = 2
    private var alertShown = false
    /// [rig] The lights lost their output: one line above the browser (the decks never move).
    private lazy var lightNotice: LightOutputNotice = {
        let n = LightOutputNotice(frame: .zero)
        n.uiAnchor("perform.lightNotice", fit: false)
        n.onChange = { [weak self] in self?.needsLayout = true }
        addSubview(n)
        return n
    }()

    /// [ctlview] A controller just connected has something to offer: one quiet line in the same place.
    private lazy var unitNotice: PKUnitNotice = {
        let n = PKUnitNotice(model: model, state: state)
        n.uiAnchor("perform.unitNotice", fit: false)
        n.onChange = { [weak self] in self?.needsLayout = true }
        addSubview(n)
        return n
    }()

    /// [warmups] `sliced`: only the header, alert and zoom buttons now; the rest (FX strip, browser pane, each deck +
    /// lane, the rows) one `buildNext()` per call, so the shell can build Perform behind the loading screen in short
    /// run-loop turns (the whole build was 24 ms in one block). Anything that needs the parts finishes them first.
    init(model: PerformModel, browser: PerformBrowserState, ui: PerformScreenUI, state: PKScreenState, sliced: Bool = false) {
        self.model = model; self.browser = browser; self.ui = ui; self.state = state
        waves = PerformWaveLanesView(model: model)
        super.init(frame: .zero)
        layer?.backgroundColor = PKColor.bg.cgColor
        layerContentsRedrawPolicy = .never
        displayHost.model = model
        displayHost.frame = CGRect(x: 0, y: 0, width: 1, height: 1)
        addSubview(displayHost)
        addSubview(waves)
        sampler.isHidden = true
        addSubview(sampler)
        SamplerModel.shared.open(data: state.app?.core.paths?.db.deletingLastPathComponent())
        zoomButtons = PKZoomButtons(model: model, state: state)
        addSubview(zoomButtons)
        // Same subview order as the one-block build: header, alert, FX, lower, lanes, zoom buttons, decks; rows below all.
        // [r31] Header and alert in slices of their own (with the lanes' Metal layer in one: 4.2-5 ms).
        parts = [{ [unowned self] in self.header = PKHeaderView(model: model, ui: ui, state: state); self.addSubview(self.header, positioned: .below, relativeTo: self.zoomButtons) },
                 { [unowned self] in self.alert = PKAlertView(model: model); self.addSubview(self.alert, positioned: .below, relativeTo: self.zoomButtons) },
                 { [unowned self] in self.makeFX(sliced: sliced) }]
        if sliced { parts += [{ [unowned self] in self.fxStrip?.addUnit() }, { [unowned self] in self.fxStrip?.addUnit() },
                            { [unowned self] in self.fxStrip?.warmUnit(0) }, { [unowned self] in self.fxStrip?.warmUnit(1) },
                            { [unowned self] in self.fxStrip?.refresh() }] }   // [margins] its units, then its first refresh (4 ms cold), not on insert
        parts.append { [unowned self] in self.makeLower(sliced: sliced) }
        if sliced {
            // The pane's table in slices of its own (see PerformBrowserPaneView.makeTable).
            parts += [{ [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.prepareTable() },
                      { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.makeTable() },
                      { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.warmTable(force: false) },
                      { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.warmTable() },
                { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.warmHeader(0) }, { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.warmHeader(1) },
                { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.warmHeader(2) },
                { [unowned self] in (self.lowerSlot as? PerformBrowserPaneView)?.refresh() },   // [margins] its first refresh's cold costs (header, footer) ahead of the window's (2.7-4.1 ms)
                { PKDeckView.warmParts() }]   // [margins]
        }
        // Every deck the engine has, made once (hidden until shown): a 2 → 4 switch builds nothing. Sliced: one slice
        // each for a deck's overview, the deck, putting it in, and its lane (the first deck: 5 ms cold).
        for d in 0..<PerformModel.maxDecks {
            if sliced {
                parts.append { [unowned self] in self.overviews[d] = PerformWaveView(kind: .overview, deck: d) }
                parts.append { [unowned self] in self.premade[d] = PKDeckView(d: d, model: self.model, state: self.state, overview: self.overviews.removeValue(forKey: d)) }
                if d == 0 {   // [r31] the first deck's cold costs ahead of the window's (4.4-4.7 ms on insert)
                    parts.append { [unowned self] in self.premade[d]?.makeLight() }
                    parts.append { [unowned self] in self.premade[d]?.refresh() }
                }
                parts.append { [unowned self] in self.show(self.deck(d), false) }
                parts.append { [unowned self] in self.show(self.lane(d), false) }
            } else {   // the one-block build, exactly as before
                parts.append { [unowned self] in self.show(self.deck(d), false); self.show(self.lane(d), false) }
            }
        }
        // Mixers are made when their row shows (a hidden one's SwiftUI fidelity line would still report its anchor).
        parts.append { [unowned self] in for p in 0..<(PerformModel.maxDecks + 1) / 2 { _ = self.row(p) } }
        if !sliced { finishBuild() }
    }
    private var parts: [() -> Void] = []

    private var partIndex = 0
    /// The part `buildNext` made last (launch log): its number in the build order (see init).
    var lastPart: String { "\(partIndex)" }
    private var premade: [Int: PKDeckView] = [:]
    private var overviews: [Int: PerformWaveView] = [:]
    /// The next part of a sliced build; false when there was none left.
    @discardableResult func buildNext() -> Bool {
        guard !parts.isEmpty else { return false }
        partIndex += 1
        parts.removeFirst()()
        return true
    }
    var isBuilt: Bool { parts.isEmpty }
    func finishBuild() { while buildNext() {} }

    private func makeFX(sliced: Bool) {
        // [aklower] the FX strip is AppKit (PerformFXStripView); open / why line set from here.
        let fx: NSView
        if PerformFXStrip.legacy {
            let i = state.island(PerformFXSlot(model: model, ui: ui))
            i.onResize = { [weak self] in self?.needsLayout = true }
            fxHeight = { [weak i] in i?.fit.height ?? 0 }
            fx = i
        } else {
            PerformFXStripView.nextUnitsLater = sliced
            let v = PerformFXStripView()
            v.uiAnchor("perf.fx")
            v.onToggleOpen = { [weak ui] in
                if let o = ui?.fxOverride { ui?.fxOverride = !o } else { PKPrefs.shared.fxOpen.toggle() }
            }
            fxStrip = v
            fxHeight = { [weak self] in self?.fxStripHeight ?? 0 }
            fx = v
        }
        addSubview(fx, positioned: .below, relativeTo: zoomButtons)   // before the didSet: it then adds nothing
        fxSlot = fx
    }
    private func makeLower(sliced: Bool) {
        // [aklower] the browser area is AppKit (PerformBrowserPaneView: playlists · header · table · footer, and the
        // Controller panel, a SwiftUI island made only while it's open).
        let lower: NSView
        if PerformSidebar.legacy {
            let l = state.island(PerformLowerArea(model: model, browser: browser, ui: ui))
            l.sizingOptions = []    // placed by frame: a 2 ⇄ 4 switch only resizes it
            lower = l
        } else {
            let pane = PerformBrowserPaneView(model: model, state: browser, deferTable: sliced)
            pane.launchLabel = "perform pane"
            pane.ui = ui
            pane.app = state.app; pane.library = state.app?.library; pane.playlists = state.app?.playlists
            lower = pane
        }
        addSubview(lower, positioned: .below, relativeTo: zoomButtons)
        lowerSlot = lower
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { finishBuild() }
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
        displayHost.follow()
    }

    /// Shown / hidden (KeepAlive): the frame driver and every frame sink of this screen, the islands' included. No
    /// observed state changes (the islands' `screenActive` stays true: see PKScreenState), so nothing re-renders.
    func setActive(_ on: Bool) {
        finishBuild()
        if UIAnchors.enabled, state.anchorsOff == on { state.anchorsOff = !on }
        if state.shown != on { state.shown = on }
        model.screenShown = on
        fxStrip?.active = on
        if displayHost.active != on { displayHost.active = on; displayHost.follow() }
        suspendSinks(self, !on)
        suspendLanes()   // [mixfocus] hidden lanes stay off
        if !on { PerformWaveClock.shared.release() }
        // The islands' sinks: held suspended while hidden (their own `setSink(suspended: !screenActive)` can't lift it).
        // Collected at idle after a show (walking the islands' views on the switch cost a frame), held / released here.
        if islandSinks == nil { islandSinks = collectIslandSinks() }
        model.holdSinks(islandSinks ?? [], suspended: !on)
        if on {
            (lowerSlot as? PerformBrowserPaneView)?.takeController()   // [sw-bugs]
            Prewarm.idle("perform island sinks") { [weak self] in
                guard let self, self.state.shown else { return false }
                let fresh = self.collectIslandSinks()
                self.islandSinks = fresh
                return false
            }
        }
    }
    private var islandSinks: [PerformFrameSink]?
    private func collectIslandSinks() -> [PerformFrameSink] {
        var out: [PerformFrameSink] = []
        for v in islands() { collectSinks(v, into: &out, intoIslands: true) }
        return out
    }
    private func islands() -> [NSView] {
        var out: [NSView] = []
        func walk(_ v: NSView) { if v is NSHostingView<AnyView> { out.append(v); return }; v.subviews.forEach(walk) }
        walk(self)
        return out
    }
    /// The frame sinks under this view, collected once after the views are built (a screen switch walked ~1,000 views
    /// with a protocol cast each: 3-4 ms). Rebuilt when a deck, lane or mixer is made.
    private var sinkCache: [PerformFrameSink]?
    private static var sinkClasses: [ObjectIdentifier: Bool] = [:]
    private func collectSinks(_ v: NSView, into out: inout [PerformFrameSink], intoIslands: Bool = false) {
        let c = ObjectIdentifier(type(of: v))
        let isSink = Self.sinkClasses[c] ?? { let b = v is PerformFrameSink; Self.sinkClasses[c] = b; return b }()
        if isSink, let s = v as? PerformFrameSink { out.append(s) }
        if !intoIslands, v is NSHostingView<AnyView> { return }   // islands: held separately (setActive)
        for c in v.subviews { collectSinks(c, into: &out, intoIslands: intoIslands) }
    }
    private func suspendSinks(_ v: NSView, _ off: Bool) {
        if v === self {
            if sinkCache == nil { var out: [PerformFrameSink] = []; collectSinks(self, into: &out); sinkCache = out }
            for s in sinkCache! { model.setSink(s, suspended: off) }
            return
        }
        var out: [PerformFrameSink] = []
        collectSinks(v, into: &out)
        for s in out { model.setSink(s, suspended: off) }
    }
    override func didAddSubview(_ v: NSView) {
        super.didAddSubview(v)
        sinkCache = nil
    }
    func sinksChanged() { sinkCache = nil }

    private(set) var fxStrip: PerformFXStripView?
    private var fxStripHeight: CGFloat = 0
    private var fxWasOpen: Bool?
    private var shownTable: CtlLayout?
    /// [ctlview] The music runs through the XDJ-AZ's own mixer: the decks get this one's room.
    private var mixerIsOwn = false
    /// [mixfocus] The controls a controller has are folded away / Mix focus / full-height Browse Expand; what the folded FX strip gave up.
    private var slim = false, focus = false, browse = false, fxSaved: CGFloat = 0
    /// [mixfocus] The scrolling lanes show. Off: no lane views, no lane drawing (their frame sinks are suspended).
    private var lanesOn = true
    private func suspendLanes() {
        let off = !lanesOn || !state.shown || browse
        model.setSink(waves, suspended: off)
        for l in lanes { model.setSink(l.wave, suspended: off) }
        if off { PerformWaveClock.shared.release() }
    }
    /// [mixfocus] With the mixer folded away: the master level as one thin line at the right of the BEAT FX line, with
    /// the true peak / loudness reading (clipping stays in sight). Made when first needed.
    private(set) lazy var masterThin: PKMasterThin = {
        let v = PKMasterThin(model: model, state: state)
        v.isHidden = true
        v.onResize = { [weak self] in self?.needsLayout = true }
        addSubview(v)
        return v
    }()
    private var masterThinMade = false
    /// The last layout's lane height and list height (tests).
    private(set) var laneHeightNow: CGFloat = 0, listHeightNow: CGFloat = 0
    private var animateFX = false

    /// Slides `v` from where its layer was to where it is now (`Tokens.smooth`: spring, response 0.28, damping 0.9).
    /// The top edge moves from `oldTop` (view coordinates) to where it is; the size is already the new one.
    private func slide(_ v: NSView, fromTop oldTop: CGFloat?) {
        guard let l = v.layer, let oldTop, oldTop != v.frame.minY else { return }
        // layer y runs with the view's (flipped) y or against it
        let sign: CGFloat = abs(l.frame.minY - v.frame.minY) < 0.5 ? 1 : -1
        let old = CGPoint(x: l.position.x, y: l.position.y - sign * (v.frame.minY - oldTop))
        let a = CASpringAnimation(keyPath: "position")
        let stiffness = pow(2 * .pi / 0.28, 2)
        a.mass = 1; a.stiffness = stiffness; a.damping = 2 * 0.9 * stiffness.squareRoot()
        a.fromValue = NSValue(point: old); a.toValue = NSValue(point: l.position)
        a.duration = a.settlingDuration
        l.add(a, forKey: "pk.fxslide")
    }

    private func refresh() {
        if let v = fxStrip {
            // [mixfocus] Folded controls: the strip shows its one-line summary (what is on, on which deck).
            let pf = PerformFocus.shared
            let fold = pf.controlsHidden
            let wanted = ui.fxOverride ?? PKPrefs.shared.fxOpen
            let open = wanted && !fold
            // [mixfocus] The help sentence is the strip's tooltip; only a warning (an effect that needs stems) takes a line.
            let room = model.deckCount < 4 && ui.height >= 860   // [fixperf] else the browser needs the room
            let why = open && room && v.whyIsCaution
            v.open = open; v.whyLine = why
            let table = CtlView.shared.now   // [ctlview]
            let h = PerformFXStripView.height(open: open, whyLine: why, unit: table)
            let full = PerformFXStripView.height(open: wanted, whyLine: wanted && room && v.whyIsCaution, unit: table)
            if full - h != fxSaved { fxSaved = full - h; needsLayout = true }
            if table != shownTable { shownTable = table; v.scheduleRefresh(); needsLayout = true }
            if h != fxStripHeight {
                // opening / closing slides what is under the strip (Core Animation: runs in the render server)
                if let o = fxWasOpen, o != open, window != nil, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion { animateFX = true }
                fxStripHeight = h; needsLayout = true
            }
            fxWasOpen = open
        }
        if CtlPads.shared.strip != samplerOpen {   // [sampler]
            samplerOpen.toggle()
            if window != nil, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion { animateFX = true }
            needsLayout = true
        }
        let pf = PerformFocus.shared   // [mixfocus]
        let sl = pf.controlsHidden, fo = pf.mixOn, lo = pf.lanesOn, br = pf.browseOn
        if lo != lanesOn { lanesOn = lo; suspendLanes(); needsLayout = true }
        if sl != slim || fo != focus || br != browse { slim = sl; focus = fo; browse = br; needsLayout = true }
        CtlView.shared.fit()
        let own = CtlView.shared.mixerIsOwn
        if own != mixerIsOwn { mixerIsOwn = own; needsLayout = true }
        let n = max(model.deckCount, 1)
        if n != deckCount { deckCount = n; startStages(); needsLayout = true }
        let a = PerformAlertBar.alert(model)
        if alert.set(a?.0) || (a != nil) != alertShown { alertShown = a != nil; needsLayout = true }
    }

    /// [r32] A 2 ⇄ 4 switch, one part per frame (all in one frame it was 15-25 ms): 0 = the screen's new layout, deck A
    /// and the lanes, and what goes away; 1 = the mixer (and deck B, or C and D go); 2 = decks C and D with their mixer (or deck B).
    private var stage = 99
    /// [r34] 0: the waveforms, the browser, and deck A moved as it is; 1: deck A anew; 2: its mixer; 3: the rest.
    /// [r36] …and 4: deck E and the third mixer. [r37] 5: deck F.
    private var allStages: Int { deckCount >= 6 ? 5 : 3 }
    private var stageTimer: Timer?
    private var pairMixerWidth: [Bool: CGFloat] = [:]
    private func startStages() {
        guard RowStage.live, window != nil, !lanes.isEmpty, !isHiddenOrVeiled else { return }
        stage = 0
        SummitVeilActing(0.35)
        stageTimer?.invalidate()
        let t = Timer(timeInterval: 1.0 / 110, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.stage += 1
                if self.stage >= self.allStages { self.stageTimer?.invalidate(); self.stageTimer = nil }
                self.needsLayout = true
            }
        }
        stageTimer = t
        RunLoop.main.add(t, forMode: .common)
    }

    private func deck(_ d: Int) -> PKDeckView {
        while decks.count <= d {
            let v = premade.removeValue(forKey: decks.count) ?? PKDeckView(d: decks.count, model: model, state: state)
            decks.append(v)
            addSubview(v)
            if !state.shown { suspendSinks(v, true) }
        }
        return decks[d]
    }
    private func lane(_ d: Int) -> PKZoomLane {
        while lanes.count <= d {
            let v = PKZoomLane(d: lanes.count, model: model, ui: ui)
            lanes.append(v)
            addSubview(v, positioned: .below, relativeTo: zoomButtons)
            if !state.shown { suspendSinks(v, true) }
            if !lanesOn { model.setSink(v.wave, suspended: true) }   // [mixfocus]
        }
        return lanes[d]
    }
    private var premadeMixers: [Int: PKMixerView] = [:]
    private func mixer(_ p: Int) -> PKMixerView {
        while mixers.count <= p {
            let v = premadeMixers.removeValue(forKey: mixers.count) ?? PKMixerView(model: model, pair: mixers.count, state: state)
            v.finishBuild()
            mixers.append(v)
            addSubview(v)
            if !state.shown { suspendSinks(v, true) }
        }
        return mixers[p]
    }
    private func row(_ p: Int) -> PKView {
        while rows.count <= p {
            let v = PKView()
            v.uiAnchor("perfrow.decks.\(rows.count)")
            rows.append(v)
            addSubview(v, positioned: .below, relativeTo: nil)
        }
        return rows[p]
    }
    /// Hairlines are pooled: each layout takes them in order.
    private func line(_ r: CGRect, soft: Bool = false) {
        if lineIndex == lines.count { let l = PKHairline(); lines.append(l); addSubview(l) }
        let l = lines[lineIndex]
        lineIndex += 1
        let c = soft ? PKColor.lineSoft : PKColor.line
        if l.color != c { l.color = c }
        show(l, true)
        place(l, r)
    }

    /// Six decks side by side with their times beside the transport keys (1440 pt wide beside the side bar: 1239).
    static let denseWidth: CGFloat = 1230
    /// Zoomed lanes give way first on short full-screen sizes so the browser keeps ≥ 6 rows (PerformScreen.zoomLaneHeight).
    static func laneHeight(decks: Int, height: CGFloat, compact: Bool) -> CGFloat {
        PerformScreen.zoomLaneHeight(decks: decks, height: height, compact: compact)
    }

    override func layout() {
        super.layout()
        finishBuild()
        let t0 = CACurrentMediaTime()
        defer { PKScreenView.lastLayoutMs = (CACurrentMediaTime() - t0) * 1000 }
        let W = bounds.width, H = bounds.height
        guard W > 0, H > 0 else { return }
        let px = PKHairline.px(self)
        lineIndex = 0
        let n = deckCount
        let four = n >= 4, six = n >= 6
        let compact = H < 640 || W < 900
        if ui.width != W { ui.width = W }
        if ui.height != H { ui.height = H }
        var y: CGFloat = 0
        place(header, CGRect(x: 0, y: 0, width: W, height: 38)); y = 38
        line(CGRect(x: 0, y: y, width: W, height: px)); y += px
        let ah = alertShown ? alert.height(width: W) : 0
        show(alert, alertShown)
        if alertShown {
            place(alert, CGRect(x: 0, y: y, width: W, height: ah)); y += ah
            line(CGRect(x: 0, y: y, width: W, height: px)); y += px
        }
        if browse {   // Rekordbox Spacebar Browse Expand: full-height track list directly under header
            show(waves, false); show(zoomButtons, false)
            suspendLanes()
            for l in lanes { show(l, false) }
            for r in rows { show(r, false) }
            for mx in mixers { show(mx, false) }
            for dk in decks { show(dk, false) }
            show(fxSlot, false); show(sampler, false)
            if masterThinMade { show(masterThin, false) }
            laneHeightNow = 0
            if lightNotice.shown { place(lightNotice, CGRect(x: 0, y: y, width: W, height: LightOutputNotice.height)); y += LightOutputNotice.height }
            if unitNotice.shown { place(unitNotice, CGRect(x: 0, y: y, width: W, height: PKUnitNotice.height)); y += PKUnitNotice.height }
            place(lowerSlot, CGRect(x: 0, y: y, width: W, height: max(H - y, 0)))
            listHeightNow = max(H - y, 0)
            for k in lineIndex..<lines.count { show(lines[k], false) }
            return
        }
        show(fxSlot, true)
        suspendLanes()
        // zoom strip
        var lh = Self.laneHeight(decks: n, height: H, compact: compact)
        let lanesOn = self.lanesOn
        if six {   // a low window: the lanes give way until the list keeps its header and two tracks
            let rows: CGFloat = W >= Self.denseWidth ? 3 * 146 : 3 * 170
            let strips: CGFloat = (fxHeight?() ?? 0) + (samplerOpen ? PKSamplerView.low : 0)
            let rest: CGFloat = H - y - rows - strips - 7
            for l in [lh, 12, 10] where rest - 6 * lh < 120 { lh = min(lh, l) }
        }
        // [mixfocus] What folding the controls frees, and in Mix focus all but a few rows of the list, goes to the lanes.
        let pairs = (n + 1) / 2
        let tight = four && (six || H < 860)
        let dense = six && W >= Self.denseWidth && !slim   // [r36] six on a full screen: the times stand beside the transport keys
        // No lanes: the whole-track waveform is twice as tall, and the row grows by that (plus a little air).
        let taller: CGFloat = lanesOn ? 0 : PKDeckView.overviewHeight(four: four, compact: compact, tall: false) + (four ? 4 : 8)
        let rhBase: CGFloat = six && W >= Self.denseWidth ? 146 : four ? (tight ? 182 : 192) : compact ? 178 : 268
        let rhFull = rhBase + taller
        let rhSlimBase: CGFloat = six ? min(rhBase, 160) : four ? (tight ? 180 : 186) : compact ? 188 : 210
        let rh: CGFloat = slim ? (rhSlimBase + taller) : rhFull
        let noMixer = mixerIsOwn || slim
        if lanesOn {
            var gain: CGFloat = slim ? CGFloat(pairs) * (rhFull - rh) + fxSaved : 0
            // In non-Focus mode, cap scrolling waveform lane growth so lanes stay proportional and the track browser keeps 7–8+ rows.
            if four && !focus && !six {
                let target: CGFloat = slim ? 38 : 42
                lh = min(lh, target)
                let cap = max(target - lh, 0) * CGFloat(n)
                gain = min(gain, cap)
            } else if slim && !focus && !six {
                let target: CGFloat = 72
                let cap = max(target - lh, 0) * CGFloat(n)
                gain = min(gain, cap)
            }
            if focus {
                let fxH = fxHeight?() ?? 0
                let notices = (lightNotice.shown ? LightOutputNotice.height : 0) + (unitNotice.shown ? PKUnitNotice.height : 0)
                let fixed = y + CGFloat(n - 1) * px + px + CGFloat(pairs) * rh + CGFloat(pairs - 1) * px + px + fxH
                    + (samplerOpen ? px + PKSamplerView.full : 0) + px + notices
                gain = max(gain, H - fixed - PerformFocus.listHeight - CGFloat(n) * lh)
            }
            if gain > 0 { lh += (gain / CGFloat(n)).rounded(.down) }
            // Hard post-gain proportional ceiling (even in Mix Focus, never allow comically giant 215 pt lanes):
            // 2-deck ≤ 72/80 pt (non-Focus) or ≤ 96 pt (Focus); 4-deck ≤ 38/42 pt (non-Focus) or ≤ 48 pt (Focus).
            if !six {
                let ceiling: CGFloat = focus
                    ? (four ? 48 : 96)
                    : (four ? (slim ? 38 : 42) : (slim ? 72 : 80))
                lh = min(lh, ceiling)
            }
        }
        if !lanesOn { lh = 0 }
        laneHeightNow = lh
        let z0 = y
        for d in 0..<max(n, lanes.count) {
            let on = d < n && lanesOn
            if on {
                if d > 0 { line(CGRect(x: 0, y: y, width: W, height: px), soft: true); y += px }
                let l = lane(d)
                show(l, true)
                l.laneHeight = lh
                place(l, CGRect(x: 0, y: y, width: W, height: lh))
                y += lh
            } else if d < lanes.count { show(lanes[d], false) }
        }
        show(zoomButtons, lanesOn); show(waves, lanesOn)
        if lanesOn {
            let zb = zoomButtons.ideal
            place(zoomButtons, CGRect(x: W - zb.width, y: y - zb.height, width: zb.width, height: zb.height))
            place(waves, CGRect(x: PKZoomLane.letterWidth, y: z0, width: max(W - PKZoomLane.letterWidth, 0), height: y - z0))
            waves.set(lanes.prefix(n).map { ($0.wave, $0.frame.minY - z0, $0.frame.height) })
            line(CGRect(x: 0, y: y, width: W, height: px)); y += px
        }
        // deck rows
        for p in 0..<max(pairs, rows.count) {
            let on = p < pairs
            if !on {
                if stage < 1 { continue }   // [r32] C and D go in the next frame
                if p < rows.count { show(rows[p], false) }
                if p < mixers.count { show(mixers[p], false) }
                for d in [2 * p, 2 * p + 1] where d < decks.count { show(decks[d], false) }
                continue
            }
            if p > 0 { line(CGRect(x: 0, y: y, width: W, height: px)); y += px }
            let r = row(p)
            show(r, true)
            place(r, CGRect(x: 0, y: y, width: W, height: rh))
            let mx = mixer(p), now = stage >= 2 + p
            let known = pairMixerWidth[compact]   // two decks: the mixer's own width places deck A's edge
            if now || (!four && known == nil) {
                mx.compact = compact || four
                mx.deckCount = n
            }
            if now { show(mx, !noMixer) }
            let mw = noMixer ? 0 : six ? PKMixerView.sixDeckWidth : four ? PKMixerView.fourDeckWidth : now ? mx.idealWidth : known ?? mx.idealWidth
            if !four, p == 0, !noMixer { pairMixerWidth[compact] = mw }
            let sepW: CGFloat = noMixer ? px : 2 * px
            let dw = ((W - mw - sepW) / 2).rounded(.down)
            if p == 0, stage < 1, let a = decks.first, a.frame.height > 0 {
                place(a, CGRect(origin: CGPoint(x: 0, y: y), size: a.frame.size))
            } else if p == 0 || now {
                let a = deck(2 * p)
                a.compact = compact || four; a.four = four; a.dense = dense; a.features = !tight; a.slim = slim; a.tallOverview = !lanesOn
                show(a, true)
                place(a, CGRect(x: 0, y: y, width: dw, height: rh))
            }
            line(CGRect(x: dw, y: y, width: px, height: rh))
            if now, !noMixer { place(mx, CGRect(x: dw + px, y: y, width: mw, height: rh)) }
            if !noMixer { line(CGRect(x: dw + px + mw, y: y, width: px, height: rh)) }
            let bx = dw + sepW + mw
            if 2 * p + 1 < n, four ? stage < (p == 2 ? 5 : 2 + p) : stage < allStages {} else if 2 * p + 1 < n {
                let b = deck(2 * p + 1)
                b.compact = compact || four; b.four = four; b.dense = dense; b.features = !tight; b.slim = slim; b.tallOverview = !lanesOn
                show(b, true)
                place(b, CGRect(x: bx, y: y, width: W - bx, height: rh))
            } else if 2 * p + 1 < decks.count { show(decks[2 * p + 1], false) }
            y += rh
        }
        line(CGRect(x: 0, y: y, width: W, height: px)); y += px
        // FX strip
        let fh = fxHeight?() ?? 0
        place(fxSlot, CGRect(x: 0, y: y, width: W, height: fh))
        // [mixfocus] The folded strip's line is 24 pt: its right side is free.
        let thin = slim && !mixerIsOwn && fh >= 24 && fh < 30
        if thin || masterThinMade {
            masterThinMade = true
            show(masterThin, thin)
            if thin { let mw = min(masterThin.idealWidth, W * 0.5); place(masterThin, CGRect(x: W - Tokens.s3 - mw, y: y, width: mw, height: 24)) }
        }
        y += fh
        show(sampler, samplerOpen)   // [sampler]
        if samplerOpen {
            line(CGRect(x: 0, y: y, width: W, height: px)); y += px
            let sh = PKSamplerView.height(room: H - y)
            place(sampler, CGRect(x: 0, y: y, width: W, height: sh)); y += sh
        }
        let anim = animateFX
        animateFX = false
        let lineBelow = lineIndex < lines.count ? lines[lineIndex] : nil
        let oldLine = anim ? lineBelow?.frame.minY : nil, oldLower = anim ? lowerSlot.frame.minY : nil
        line(CGRect(x: 0, y: y, width: W, height: px)); y += px
        // browser area
        if lightNotice.shown { place(lightNotice, CGRect(x: 0, y: y, width: W, height: LightOutputNotice.height)); y += LightOutputNotice.height }
        if unitNotice.shown { place(unitNotice, CGRect(x: 0, y: y, width: W, height: PKUnitNotice.height)); y += PKUnitNotice.height }
        place(lowerSlot, CGRect(x: 0, y: y, width: W, height: max(H - y, 0)))
        listHeightNow = max(H - y, 0)
        if anim {
            if let l = lineBelow { slide(l, fromTop: oldLine) }
            slide(lowerSlot, fromTop: oldLower)
        }
        for k in lineIndex..<lines.count { show(lines[k], false) }
        if !otherWarmed, stage >= allStages { otherWarmed = true; warmMixers(W: W, H: H, n: n); warmOtherLayout(W: W, H: H, n: n) }
    }
    private var otherWarmed = false
    /// [r37] The mixers not shown yet, made, laid out and drawn at idle: the third one's making was in the first frame
    /// that showed six decks (with deck E's and F's: 16 ms). [r38] A few controls at a time (one mixer is 7 ms to make).
    private func warmMixers(W: CGFloat, H: CGFloat, n: Int) {
        guard Prewarm.enabled else { return }
        var steps: [(PKScreenView) -> Bool] = []   // true: the same one again
        for p in (n + 1) / 2..<(PerformModel.maxDecks + 1) / 2 {
            steps.append { s in
                guard s.mixers.count <= p else { return false }
                let v = s.premadeMixers[p] ?? PKMixerView(model: s.model, pair: p, state: s.state, staged: true)
                s.premadeMixers[p] = v
                return v.buildStep()
            }
            steps.append { s in
                guard s.mixers.count == p else { return false }
                s.premadeMixers[p]?.isHidden = true   // before it goes in: its master line comes in the next step
                s.show(s.mixer(p), false)
                return false
            }
            steps.append { s in
                if p < s.mixers.count { s.mixers[p].makeFidelity() }
                return false
            }
            guard p == 2 else { continue }
            var draw: UnseenDrawing?
            steps.append { s in
                guard p < s.mixers.count, s.mixers[p].isHidden else { return false }
                let mx = s.mixers[p]
                mx.compact = true; mx.deckCount = PerformModel.maxDecks
                mx.frame.size = CGSize(width: PKMixerView.sixDeckWidth, height: W >= Self.denseWidth ? 146 : 170)
                mx.layoutSubtreeIfNeeded()
                draw = UnseenDrawing(mx)
                return false
            }
            steps.append { _ in draw?.step() ?? false }
        }
        run("perform more mixers", steps, n: n)
    }
    private func run(_ name: String, _ list: [(PKScreenView) -> Bool], n: Int) {
        var steps = list
        Prewarm.idle(name) { [weak self] in
            guard let self, self.stage >= self.allStages, self.deckCount == n, self.window != nil, !steps.isEmpty else { return false }
            if !steps[0](self) { steps.removeFirst() }
            return !steps.isEmpty
        }
    }
    /// [r32] The layout for the other deck count, once per deck and mixer at an idle moment and straight back (one
    /// run-loop turn: never on screen). Its first use made the layers and texts of every part only it shows: 18 ms.
    /// [r38] First on a hidden mixer and deck, which can stay in that layout from step to step: they take the costs of
    /// the first use (fonts, symbols, sizes) a part at a time. The shown ones then only change over and back.
    private func warmOtherLayout(W: CGFloat, H: CGFloat, n: Int) {
        guard Prewarm.enabled else { return }
        let four = n < 4, small = H < 640 || W < 900, tight = four && H < 860   // the other one's
        let rh: CGFloat = four ? (tight ? 170 : 184) : small ? 178 : 290
        func set(_ mx: PKMixerView) {
            mx.compact = small || four; mx.deckCount = four ? 4 : 2
            mx.frame.size = CGSize(width: four ? PKMixerView.fourDeckWidth : mx.idealWidth, height: rh)
        }
        func set(_ v: PKDeckView) { v.compact = small || four; v.four = four; v.features = !tight; v.frame.size.height = rh }
        var steps: [(PKScreenView) -> Bool] = []
        let hiddenMixer = (n + 1) / 2, hiddenDeck = n
        var draw: UnseenDrawing?
        steps.append { s in
            guard hiddenMixer < s.mixers.count, s.mixers[hiddenMixer].isHidden else { return false }
            let mx = s.mixers[hiddenMixer]
            set(mx); mx.layoutSubtreeIfNeeded()
            draw = UnseenDrawing(mx)
            return false
        }
        steps.append { _ in draw?.step() ?? false }
        steps.append { s in
            guard let mx = s.mixers.first else { return false }
            let old = (mx.frame, mx.compact, mx.deckCount)
            set(mx)
            if !four { s.pairMixerWidth[small] = mx.frame.width }
            mx.layoutSubtreeIfNeeded()
            mx.compact = old.1; mx.deckCount = old.2; mx.frame = old.0; mx.needsLayout = true
            return false
        }
        run("perform other mixer", steps, n: n)

        steps = []
        var part = 0, deckDraw: UnseenDrawing?
        steps.append { s in
            guard hiddenDeck < s.decks.count, s.decks[hiddenDeck].isHidden, let a = s.decks.first else { return false }
            let v = s.decks[hiddenDeck]
            v.frame.size.width = a.frame.width
            set(v)
            part += 1
            v.layoutParts = part; v.needsLayout = true
            v.layoutSubtreeIfNeeded()
            v.layoutParts = 4
            if part < 4 { return true }
            deckDraw = UnseenDrawing(v)
            return false
        }
        steps.append { _ in deckDraw?.step() ?? false }
        for d in 0..<2 {
            var part = 0
            steps.append { s in
                guard d < s.decks.count else { return false }
                part += 1
                let v = s.decks[d], old = (v.frame, v.compact, v.four, v.features)
                set(v)
                v.layoutParts = part; v.layoutSubtreeIfNeeded(); v.layoutParts = 4
                v.compact = old.1; v.four = old.2; v.features = old.3; v.frame = old.0; v.needsLayout = true   // back in place before this turn is drawn
                return part < 4
            }
        }
        run("perform other deck", steps, n: n)
    }
    /// [r34] Draws the view's small pieces (keys, pads, icons, labels) into a picture nobody sees, [r38] as many per
    /// `step()` as fit in 1.5 ms.
    @MainActor private final class UnseenDrawing {
        private var left: [NSView] = []
        init(_ root: NSView) {
            func walk(_ v: NSView) {
                for s in v.subviews where !s.isHidden && !s.bounds.isEmpty {
                    if s.subviews.isEmpty { if s.bounds.width < 400, s.bounds.height < 60, !(s.layer is CAMetalLayer) { left.append(s) } } else { walk(s) }
                }
            }
            walk(root)
        }
        func step() -> Bool {
            let end = CACurrentMediaTime() + 0.0015
            while let v = left.popLast() {
                if let pk = v as? PKView, pk.keepsContents {
                    if pk.keptDirty {
                        pk.updateLayer()
                        pk.needsDisplay = false
                    }
                } else if let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                    v.cacheDisplay(in: v.bounds, to: rep)
                    if v.isHiddenOrHasHiddenAncestor { v.needsDisplay = true }
                }
                if CACurrentMediaTime() > end { break }
            }
            return !left.isEmpty
        }
    }

    /// The last layout's cost (tests).
    static var lastLayoutMs = 0.0
}

/// A zoomed waveform lane: deck letter, the Metal lane, its message (audio off / loading / error / empty / drop) and
/// the drop target.
@MainActor final class PKZoomLane: PKView {
    static let letterWidth: CGFloat = 22
    let d: Int
    let model: PerformModel
    let ui: PerformScreenUI
    private let letter: PKLabel
    let wave: PerformWaveView
    private let message = PKLabel("", font: PKFont.body(12), color: PKColor.muted, align: .center)
    private let spinner = NSProgressIndicator()
    private let border = CALayer()
    private let messageBack = CALayer()
    private var obs: PKObservation?
    var laneHeight: CGFloat = 76 { didSet { if laneHeight != oldValue { letter.set(letter.stringValue, font: PKFont.display(laneHeight < 14 ? 8 : laneHeight < 24 ? 10 : 12)); needsLayout = true } } }
    private var targeted = false { didSet { if targeted != oldValue { ui.zoomTarget[d] = targeted; refresh() } } }
    private var msgKind = 0

    init(d: Int, model: PerformModel, ui: PerformScreenUI) {
        self.d = d; self.model = model; self.ui = ui
        letter = PKLabel(performDeckLetter(d), font: PKFont.display(12), color: PKColor.deck(d), align: .center)
        wave = PerformWaveView(kind: .zoom, deck: d)
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        wave.model = model
        wave.toolTip = PerfS.zoomHelp2
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        message.passThrough = true
        for v in [letter, wave, message, spinner] as [NSView] { addSubview(v) }
        border.borderColor = PKColor.deck(d).cgColor
        border.borderWidth = 2
        border.actions = ["bounds": NSNull(), "position": NSNull(), "hidden": NSNull()]
        border.isHidden = true
        border.zPosition = 10
        messageBack.backgroundColor = PKColor.bg.withAlphaComponent(0.85).cgColor
        messageBack.actions = border.actions
        messageBack.isHidden = true
        registerForDraggedTypes([TrackDrag.pasteboardType])
        NoteObservers.of(self).on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
    }

    private func refresh() {
        let m = model
        let deck = m.decks[d]
        let target = targeted || (m.demoDrag && d == 0)
        if target {
            msgKind = 1
            message.set(PerfS.dropToLoad(d), color: PKColor.deck(d), font: PKFont.label(11))
            message.setKern(1.4)
        } else {
            message.setKern(0)
            if !m.audioOn { msgKind = 2; message.set(PerfS.audioOffLane, color: PKColor.muted, font: PKFont.body(12)) }
            else if let e = m.deckErrors[d], deck.status == .error { msgKind = 2; message.set(PerfS.wouldntPlay(e), color: PKColor.danger, font: PKFont.body(12)) }
            else if m.loadingIDs[d] != nil || deck.status == .loading { msgKind = 3; message.set(PerfS.loading, color: PKColor.muted, font: PKFont.body(12)) }
            else if deck.status == .empty { msgKind = 2; message.set(PerfS.emptyDeckHint, color: PKColor.muted, font: PKFont.body(12)) }
            else if PracticeMode.shared.enabled { msgKind = 2; message.set("Scrolling waveforms hidden (Practice Mode)", color: PKColor.faint, font: PKFont.body(11)) }
            else { msgKind = 0 }
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if border.superlayer == nil { layer?.addSublayer(border) }
        border.isHidden = !target
        CATransaction.commit()
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let H = bounds.height
        let l = letter.ideal
        letter.place(in: CGRect(x: ((22 - l.width) / 2).rounded(), y: ((H - l.height) / 2).rounded(), width: l.width, height: l.height))
        let wr = CGRect(x: Self.letterWidth, y: 0, width: max(bounds.width - Self.letterWidth, 0), height: H)
        place(wave, wr)
        show(message, msgKind != 0)
        if msgKind == 3 { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
        let ms = message.ideal
        var total = ms.width
        if msgKind == 3 { total += 16 + 8 }
        var x = (wr.midX - total / 2).rounded()
        if msgKind == 3 { place(spinner, CGRect(x: x, y: ((H - 16) / 2).rounded(), width: 16, height: 16)); x += 24 }
        let mb = CGRect(x: x, y: ((H - ms.height) / 2).rounded(), width: min(ms.width, wr.width), height: ms.height)
        message.place(in: mb)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        border.frame = wr
        if msgKind == 1 {
            if messageBack.superlayer == nil { layer?.insertSublayer(messageBack, below: message.layer) }
            messageBack.frame = mb.insetBy(dx: -10, dy: -4)
            messageBack.isHidden = false
        } else { messageBack.isHidden = true }
        CATransaction.commit()
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard !TrackDrag.ids(from: sender.draggingPasteboard).isEmpty else { return [] }
        targeted = true
        return .copy
    }
    override func draggingExited(_ sender: NSDraggingInfo?) { targeted = false }
    override func draggingEnded(_ sender: NSDraggingInfo) { targeted = false }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        targeted = false
        guard let id = TrackDrag.ids(from: sender.draggingPasteboard).first else { return false }
        model.load(id, deck: d)
        return true
    }

    // Over the deck letter and the messages (the waveform itself takes its own).
    override func scrollWheel(with e: NSEvent) { PerformWaveZoom.scroll(e) }
    override func magnify(with e: NSEvent) { PerformWaveZoom.pinch(e) }
}
