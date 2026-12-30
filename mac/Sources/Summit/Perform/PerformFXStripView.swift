import AppKit
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

// [aklower] The FX strip in AppKit (was a SwiftUI body with a ViewThatFits over three candidate rows): Beat FX units
// FX1 / FX2 (type pull-down = native NSMenu built at open, beat ◀ value ▶ MS, LEVEL knob, ON, A–D / M routing, stem
// part chips), colour FX (type + one knob per channel), PAD FX badge and the "why" line. Same look and behaviour.
// One fixed layout per width: which row fits is arithmetic over fixed widths (cached text widths), no measuring; a
// value change (tab, ON, a pick) restyles the keys it touches and moves frames inside this view only, so it never
// lays out the window. Model reads go through withObservationTracking (re-armed on change, applied next run loop
// turn), never through SwiftUI.

/// Stem part chips: bit, short label, colour (PerformFX's `fxParts`).
private let fxPartsNS: [(Int, String, NSColor)] = [(1, "V", NSColor(Color(hex: 0xFF6FB5))), (2, "D", NSColor(Color(hex: 0xFFB13B))),
                                                  (4, "B", NSColor(Color(hex: 0x6FFFE0))), (8, "I", NSColor(Color(hex: 0x7CC8FF)))]

@MainActor
final class PerformFXStripView: RailBox {
    // MARK: inputs (set by the host)

    var open = true { didSet { if open != oldValue { scheduleRefresh() } } }
    var whyLine = true { didSet { if whyLine != oldValue { scheduleRefresh() } } }
    var onToggleOpen: () -> Void = {}
    /// Poll the engine while on screen (KeepAlive: not while the screen is hidden).
    var active = false {
        didSet {
            guard active != oldValue else { return }
            if active { fx.appear() } else { fx.disappear() }
        }
    }

    /// Strip height for a state (the host gives the strip a fixed frame).
    /// [ctlview] `unit`: the controller view's table: no second row (a DDJ has no X-PAD, second knob or ranges), no strip
    /// at all where the effects are the unit's own.
    static func height(open: Bool, whyLine: Bool, unit: CtlLayout? = nil) -> CGFloat {
        if let unit { return unit.fxNames.isEmpty ? 0 : open ? 5 + rowHeight + (whyLine ? 4 + whyTextHeight + 5 : 5) : 24 }
        return open ? 5 + rowHeight + rowGap + padHeight + (whyLine ? 4 + whyTextHeight + 5 : 5) : 24
    }
    /// Under the row: what is played (X-PAD, the second knob, LOW / MID / HI).
    static let padHeight: CGFloat = 24, rowGap: CGFloat = 2
    private static var padY: CGFloat { 5 + rowHeight + rowGap }
    static var rowHeight: CGFloat { max(36, knobHeight) }
    static var knobHeight: CGFloat { 22 + 3 + LiveFont.textHeight(10) }
    private static var whyH: CGFloat?
    static var whyTextHeight: CGFloat {
        if let h = whyH { return h }
        let h = NSHostingView(rootView: Text("Ag").font(Typo.label(10.5, .regular))).fittingSize.height
        whyH = h
        return h
    }

    // MARK: tests

    /// Refreshes applied (tests: a tab switch costs one).
    private(set) var refreshes = 0
    /// The row mode in use: 0 both units full, 1 short effect names, 2 the stems in a menu too, 3 one unit with FX1 / FX2 tabs.
    private(set) var mode = 0
    static weak var current: PerformFXStripView?

    // MARK: model

    private let fx = PerformFXModel.shared
    private var model: PerformModel { PerformModel.shared }
    private var stems: PerformStemsModel { PerformStemsModel.shared }
    private var tab: Int { PerformFXTab.value }

    /// [ctlview] The controller view's table (nil: the full strip), as of this refresh.
    private var table: CtlLayout?

    // MARK: views

    private let toggle = FXToggle()
    private let tabs = RailGroup()
    /// QUANTIZE, TAP, AUTO: for both units.
    private let clock = RailGroup()
    private var units: [FXUnitViews] = []
    private let colourLabel = RailLabel()   // (never shown: it marks where the color row starts in the view order)
    /// [build] What the knobs play: COLOR or BUILD; and DROP, in PARAM's place.
    private let jobs = RailGroup()
    private let drop = RailKey()
    private let colourMenu = RailPullDownKey()
    private let colourParam = PerformKnobView()
    private var colourKnobs: [PerformKnobView] = []
    private let padDot = CALayer()
    private let padLabel = RailLabel()
    private var hairlines: [RailHairline] = []
    private let why = RailLabel()
    private var collapsed: [(dot: CALayer, label: RailLabel, target: RailLabel)] = []

    override init(frame: NSRect) {
        unitsLater = Self.nextUnitsLater
        Self.nextUnitsLater = false
        super.init(frame: frame)
        layer?.masksToBounds = true
        toggle.action = { [weak self] in self?.onToggleOpen() }
        addSubview(toggle)
        tabs.setCount(2)
        for u in 0..<2 {
            let k = tabs.keys[u]
            k.action = { [weak self] in PerformFXTab.set(u); self?.refresh() }
            k.help = PerformFXS.tabHelp(u)
        }
        addSubview(tabs)
        clock.setCount(3)
        for (k, h) in zip(clock.keys, [PerformFXS.quantizeHelp, PerformFXS.tapHelp, PerformFXS.autoHelp]) { k.help = h }
        clock.keys[0].action = { PerformFXModel.shared.quantize.toggle() }
        clock.keys[1].onPress = true
        clock.keys[1].action = { PerformFXModel.shared.tap() }
        clock.keys[2].action = { PerformFXModel.shared.autoTempo() }
        addSubview(clock)
        addSubview(colourLabel)
        if !unitsLater { while addUnit() {} }
        colourMenu.help = PerformFXS.colourPick
        colourMenu.build = { [weak self] m in self?.buildColourMenu(m) }
        addSubview(colourMenu)
        for d in 0..<PerformModel.maxDecks {
            let k = PerformKnobView()
            let fx = self.fx
            k.configure(label: "", get: { fx.knob(d) }, set: { fx.turn(d, $0) }, defaultValue: 0.5, size: 22, color: NSTokens.faint, format: { _ in performDeckLetter(d) })
            k.textDY = PerformKnobView.knobTextDY
            colourKnobs.append(k); addSubview(k)
        }
        let fx = self.fx
        configureColourParam("filter")
        colourParam.textDY = PerformKnobView.knobTextDY
        addSubview(colourParam)
        jobs.setCount(2)
        jobs.keys[0].help = PerformFXS.colourHelp
        jobs.keys[0].action = { fx.buildKnobs(false) }
        jobs.keys[1].help = PerformFXS.buildHelp
        jobs.keys[1].action = { fx.buildKnobs(true) }
        jobs.uiAnchor("fx.knobs")
        addSubview(jobs)
        drop.help = PerformFXS.dropHelp
        drop.onPress = true
        drop.action = { fx.letGo() }
        drop.uiAnchor("fx.drop")
        addSubview(drop)
        padDot.cornerRadius = 2.5
        padDot.backgroundColor = NSTokens.sign.cgColor
        layer?.addSublayer(padDot)
        addSubview(padLabel)
        for _ in 0..<4 { let h = RailHairline(); hairlines.append(h); addSubview(h) }
        addSubview(why)
        for _ in 0..<3 {
            let dot = CALayer(); dot.cornerRadius = 2.5; layer?.addSublayer(dot)
            let l = RailLabel(), t = RailLabel()
            addSubview(l); addSubview(t)
            collapsed.append((dot, l, t))
        }
        setAccessibilityElement(false)
        NotificationCenter.default.addObserver(self, selector: #selector(defaultsChanged), name: UserDefaults.didChangeNotification, object: UserDefaults.standard)
        Self.current = self
    }
    /// [margins] A sliced build (Perform's) makes the two Beat FX units in slices of their own (2.4 ms of the
    /// strip's 3.6): set before `init`; `addUnit()` until false. Anything that needs them makes the rest first.
    static var nextUnitsLater = false
    private let unitsLater: Bool
    @discardableResult func addUnit() -> Bool {
        guard units.count < 2 else { return false }
        units.append(FXUnitViews(units.count, in: self))
        return units.count < 2
    }
    private func ensureUnits() { while addUnit() {} }
    /// [r31] One unit's first texts and symbols, ahead of the first refresh (sliced build; all in one: 4 ms).
    func warmUnit(_ u: Int) {
        guard open, units.indices.contains(u) else { return }
        units[u].configure(fx.unit(u), deckCount: model.deckCount, trackIDs: model.trackIDs,
                           ready: (0..<PerformModel.maxDecks).map { stems.deck[$0].ready },
                           busy: (0..<PerformModel.maxDecks).map { ["queued", "running"].contains(stems.track[$0].state) })
    }
    required init?(coder: NSCoder) { fatalError() }

    private var shownTab = -1
    /// Posted on whatever thread wrote the defaults (some stores save off the main thread).
    @objc nonisolated private func defaultsChanged() {
        let apply: @Sendable () -> Void = { [weak self] in
            MainActor.assumeIsolated { guard let self else { return }; PerformFXTab.adoptStandard(); if self.tab != self.shownTab, self.window != nil || self.shownTab >= 0 { self.refresh() } }   // [margins] its first refresh: when it is in a window (a defaults write elsewhere was 5 ms here)
        }
        if Thread.isMainThread { apply() } else { DispatchQueue.main.async(execute: apply) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { refresh() }
    }

    private let decksFollow = DecksFollow()
    private var laidWidth: CGFloat = -1
    override func layout() {
        ensureUnits()
        super.layout()
        if bounds.width != laidWidth { refresh() }
    }

    private var scheduled = false
    func scheduleRefresh() {
        guard !scheduled else { return }
        scheduled = true
        onMainLoop { [weak self] in self?.refresh() }
    }

    /// Applies the model to the views, tracking what it read: any change schedules the next refresh.
    func refresh() {
        ensureUnits()
        scheduled = false
        withObservationTracking { apply() } onChange: { [weak self] in
            onMainLoop { self?.scheduleRefresh() }
        }
    }

    // MARK: apply

    fileprivate struct Item { let view: NSView?; let w: CGFloat; let h: CGFloat; var layerDot: CALayer? = nil; var gap: CGFloat? = nil }

    private func apply() {
        refreshes += 1
        table = CtlView.shared.now
        if table?.fxNames.isEmpty == true { for v in subviews where !v.isHidden { v.isHidden = true }; return }
        laidWidth = bounds.width
        shownTab = tab
        let st = fx.state
        let anyOn = st.units.contains { $0.on } || st.colour.kind != "off" && st.colour.active.contains(true) || st.build.active.contains(true)
        toggle.set(open: open, lit: anyOn)
        let deckCount = decksFollow.value(model.deckCount, after: model.deckCount >= 6 ? 0.06 : 0.03) { [weak self] in self?.refresh() }
        let trackIDs = model.trackIDs
        let deckReady = (0..<PerformModel.maxDecks).map { stems.deck[$0].ready }
        let deckBusy = (0..<PerformModel.maxDecks).map { ["queued", "running"].contains(stems.track[$0].state) }

        var all = Set<ObjectIdentifier>()   // views placed this pass; the rest hide
        var allLayers: [CALayer] = []
        func show(_ v: NSView, _ r: CGRect) {
            all.insert(ObjectIdentifier(v))
            let rr = r.integral == r ? r : CGRect(x: r.minX.rounded(), y: r.minY.rounded(), width: r.width, height: r.height)
            if v.frame != rr { v.frame = rr }
            if v.isHidden { v.isHidden = false }
        }

        if !open {
            layoutCollapsed(st, show: show, layers: &allLayers)
        } else {
            for (u, uv) in units.enumerated() {
                uv.configure(fx.unit(u), deckCount: deckCount, trackIDs: trackIDs, ready: deckReady, busy: deckBusy)
            }
            configureColour(st.colour, st.build, deckCount: deckCount)
            let avail = bounds.width - 2 * Tokens.s3
            var chosen = 3
            if table != nil { chosen = 2 }
            for m in 0..<3 where rowWidth(mode: m, deckCount: deckCount) <= avail { chosen = m; break }
            mode = chosen
            layoutRow(mode: chosen, deckCount: deckCount, spare: max(avail - rowWidth(mode: chosen, deckCount: deckCount), 0), show: show, layers: &allLayers)
            if whyLine {
                let (text, caution) = whyText()
                why.set(RailText.attr(text, RailText.labelRegular(10.5), caution ? NSColor(PerformDeckInk.caution) : NSTokens.muted))
                show(why, CGRect(x: Tokens.s3 - 2, y: table != nil ? 5 + Self.rowHeight + 4 : Self.padY + Self.padHeight + 4, width: bounds.width - 2 * Tokens.s3 + 4, height: Self.whyTextHeight + 4))   // [swperf] + 4 of the 5 below: the text cell cut the tails of g, p, y
            }
            toolTip = whyLine ? nil : whyText().0
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for sub in subviews where !all.contains(ObjectIdentifier(sub)) && !sub.isHidden { sub.isHidden = true }
        for l in [padDot] + collapsed.map(\.dot) { l.isHidden = !allLayers.contains { $0 === l } }
        CATransaction.commit()
    }

    // MARK: row (`mode`)

    private func unitIndices(_ mode: Int) -> [Int] { if let t = table { return Array(t.fxNames.indices) }; return mode == 3 ? [tab] : [0, 1] }

    private func groups(mode: Int, deckCount: Int) -> [[Item]] {
        let compact = mode != 0
        styleClock(roomy: mode < 2)
        clock.keys[0].isHidden = table != nil
        var g: [[Item]] = [[Item(view: toggle, w: table != nil ? toggle.width : max(toggle.width, clock.groupWidth), h: 14)]]
        if table?.tapTempo == true { g[0].append(Item(view: clock, w: clock.groupWidth, h: 22, gap: 12)) }
        if mode == 3 {
            for (u, k) in tabs.keys.enumerated() {
                k.face = RailKey.Face(title: PerformFXS.unitName(u), lit: tab == u, badge: fx.unit(u).on ? "circle.fill" : nil, height: 24)
            }
            tabs.needsLayout = true
            g.append([Item(view: tabs, w: tabs.groupWidth, h: 24)])
        }
        let us = unitIndices(mode)
        for (i, u) in us.enumerated() {
            if i > 0 { g.append([Item(view: hairlines[0], w: 1, h: 36)]) }
            g.append(units[u].items(compact: compact, chips: mode < 2 || mode == 3, inlineBuses: mode == 0 || mode == 3 || table != nil, label: us.count > 1))
        }
        if let t = table, t.colors.isEmpty { return g }
        g.append([Item(view: hairlines[1], w: 1, h: 36)])
        g.append(colourItems(compact: compact, deckCount: deckCount))
        return g
    }

    private func rowWidth(mode: Int, deckCount: Int) -> CGFloat {
        let g = groups(mode: mode, deckCount: deckCount)
        let spacing: CGFloat = mode == 2 ? 6 : 10
        return g.reduce(0) { acc, items in
            let inner: CGFloat = items.first?.layerDot != nil ? 4 : 6
            return acc + items.enumerated().reduce(0) { $0 + $1.element.w + ($1.offset > 0 ? $1.element.gap ?? inner : 0) }
        } + CGFloat(max(g.count - 1, 0)) * spacing
    }

    private func layoutRow(mode: Int, deckCount: Int, spare: CGFloat, show: (NSView, CGRect) -> Void, layers: inout [CALayer]) {
        let g = groups(mode: mode, deckCount: deckCount)
        let spacing: CGFloat = mode == 2 ? 6 : 10
        let midY = 5 + Self.rowHeight / 2
        let us = unitIndices(mode), first = us.count > 1 ? 1 : 2   // the units' groups, a hairline between
        // [build] Under the knobs: COLOR | BUILD, then the PAD FX held; the last group gets the room for it first.
        let last = g[g.count - 1], lastW = last.enumerated().reduce(0) { $0 + $1.element.w + ($1.offset > 0 ? $1.element.gap ?? 6 : 0) }
        let spare = spare - min(spare, max(jobs.groupWidth + 154 - lastW, 0))
        let wider = (min(spare, 220 * CGFloat(us.count)) / CGFloat(us.count)).rounded(.down)
        var x = Tokens.s3
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for (gi, items) in g.enumerated() {
            if gi > 0 { x += spacing }
            let x0 = x
            let inner: CGFloat = items.first?.layerDot != nil ? 4 : 6
            for (i, it) in items.enumerated() {
                if i > 0 { x += it.gap ?? inner }
                let r = CGRect(x: x, y: (midY - it.h / 2).rounded(), width: it.w, height: it.h)
                // A label's text sits 2 pt inside its field and keeps its trailing tracking: give it that room.
                if let v = it.view { show(v, v is RailLabel ? CGRect(x: r.minX - 2, y: r.minY, width: r.width + 6, height: r.height) : r) }
                if let l = it.layerDot { l.frame = r; layers.append(l) }
                x += it.w
            }
            if table != nil { continue }
            if gi == 0 {
                show(clock, CGRect(x: x0, y: Self.padY + 1, width: clock.groupWidth, height: 22))
            } else if let i = us.indices.first(where: { first + 2 * $0 == gi }) {
                x += wider   // the X-PAD takes what room is left
                units[us[i]].layoutPad(CGRect(x: x0, y: Self.padY, width: x - x0, height: Self.padHeight), label: us.count > 1, show: show)
            } else if gi == g.count - 1 {   // under the color knobs, so nothing moves when a pad is hit
                show(jobs, CGRect(x: x0, y: Self.padY + 1, width: jobs.groupWidth, height: 22))
                guard fx.unit(2).on else { continue }
                let x0 = x0 + jobs.groupWidth + 8
                let s = fx.unit(2), f = RailText.label(9.5)
                padLabel.set(RailText.attr("\(PerformFXS.pad) \(PerformFXS.name(s.kind)) \(PerformFXS.beatLabel(s.beats)) → \(channelLabel(s.channel))", f, NSTokens.text, tracking: 0.8, upper: true))
                padDot.frame = CGRect(x: x0, y: Self.padY + Self.padHeight / 2 - 2.5, width: 5, height: 5); layers.append(padDot)
                show(padLabel, CGRect(x: x0 + 7, y: Self.padY + (Self.padHeight - 14) / 2, width: max(bounds.width - x0 - 7, 0), height: 14))
            }
        }
        CATransaction.commit()
    }

    private func styleClock(roomy: Bool) {
        let t = fx.tempo
        clock.keys[0].face = RailKey.Face(title: roomy ? PerformFXS.quantize : "Q", lit: fx.quantize, height: 22)
        clock.keys[1].face = RailKey.Face(title: t > 0 ? String(format: "%.0f", t) : PerformFXS.tap, lit: t > 0, width: 34, height: 22)
        clock.keys[2].face = RailKey.Face(title: PerformFXS.auto, lit: t == 0, width: 42, height: 22)
        clock.needsLayout = true
    }

    // MARK: colour FX

    private var paramKind = ""
    /// PARAM: its name under the dial, its value while it is in the hand.
    private func configureColourParam(_ kind: String) {
        guard kind != paramKind else { return }
        paramKind = kind
        let fx = self.fx
        colourParam.configure(label: "", get: { fx.colourParam }, set: { fx.colourParam = $0 }, defaultValue: PerformFXModel.colourParamDefault(kind), size: 22,
                              color: NSTokens.faint, format: { [weak colourParam] in colourParam?.isHeld == true ? "\(Int(($0 * 100).rounded()))" : PerformFXS.param })
    }

    private var knobsBuild: Bool?
    private func configureColour(_ c: FXColourState, _ b: FXBuildState, deckCount: Int) {
        // A dot: the job not shown is still at work.
        let decks = 0..<deckCount, colouring = c.kind != "off" && decks.contains { $0 < c.active.count && c.active[$0] }, building = decks.contains { $0 < b.active.count && b.active[$0] }   // the states can be shorter than the deck count at launch (crash, build 1430)
        jobs.keys[0].face = RailKey.Face(title: table.map { !$0.colorKnobs } == true ? PerformFXS.colourName("filter") : PerformFXS.colourFX, lit: !b.knobs, titleColor: b.knobs && colouring ? NSColor(Tokens.cyan) : nil)
        jobs.keys[1].face = RailKey.Face(title: PerformFXS.build, lit: b.knobs, titleColor: !b.knobs && building ? NSTokens.sign : nil)
        for k in jobs.keys { k.face.height = 22 }
        jobs.needsLayout = true
        if knobsBuild != b.knobs {
            knobsBuild = b.knobs
            for (d, k) in colourKnobs.enumerated() {
                let h = b.knobs ? PerformFXS.buildKnob(performDeckLetter(d)) : PerformFXS.colourKnob(performDeckLetter(d))
                k.toolTip = h; k.setAccessibilityLabel(h)
            }
            colourMenu.help = b.knobs ? PerformFXS.buildPick : PerformFXS.colourPick
        }
        if b.knobs {
            colourMenu.title = RailText.attr(PerformFXS.buildName(b.kind), RailText.label(10.5), NSTokens.text)
            let waiting = decks.contains { $0 < b.waiting.count && b.waiting[$0] }, up = building || decks.contains { $0 < b.value.count && b.value[$0] != 0.5 }
            drop.face = RailKey.Face(title: PerformFXS.drop, lit: waiting, color: NSColor(PerformDeckInk.caution), enabled: up, width: 50, height: 24)
            for (d, k) in colourKnobs.enumerated() {
                k.setColor(d < b.waiting.count && b.waiting[d] ? NSColor(PerformDeckInk.caution) : d < b.active.count && b.active[d] ? NSTokens.sign : NSTokens.faint)
                if !k.knobEnabled { k.alphaValue = 1; k.knobEnabled = true }
            }
            return
        }
        colourMenu.title = RailText.attr(PerformFXS.colourName(c.kind), RailText.label(10.5), c.kind == "off" ? NSTokens.faint : NSTokens.text)
        let par = PerformFXS.colourParam(c.kind)
        configureColourParam(c.kind)
        colourParam.setAccessibilityLabel(par ?? PerformFXS.param)
        colourParam.knobEnabled = par != nil
        colourParam.alphaValue = par == nil ? 0.45 : 1
        colourParam.toolTip = par
        colourParam.setColor(par == nil ? NSTokens.faint : NSColor(Tokens.cyan))
        for (d, k) in colourKnobs.enumerated() {
            let on = c.active.indices.contains(d) && c.active[d]
            k.setColor(on ? NSColor(Tokens.cyan) : NSTokens.faint)
            let off = c.kind == "off"
            if k.knobEnabled == off { k.alphaValue = off ? 0.45 : 1; k.knobEnabled = !off }
        }
    }

    private func colourItems(compact: Bool, deckCount: Int) -> [Item] {
        var items: [Item] = []
        let build = fx.state.build.knobs
        if let t = table {   // [ctlview] one row: the job first; the knobs are in the mixer (the FLX4's filter there can't show Build)
            items.append(Item(view: jobs, w: jobs.groupWidth, h: 22))
            if t.colorKnobs || build { items.append(Item(view: colourMenu, w: build ? 56 : compact ? 76 : 96, h: 20)) }
            if build {
                if !t.colorKnobs { for d in 0..<deckCount { items.append(Item(view: colourKnobs[d], w: 22, h: Self.knobHeight)) } }
                items.append(Item(view: drop, w: 50, h: 24, gap: 8))
            }
            return items
        }
        // The same width for both jobs: nothing moves when they change.
        items.append(Item(view: colourMenu, w: (compact ? 76 : 96) - (build ? 20 : 0), h: 20))
        for d in 0..<deckCount { items.append(Item(view: colourKnobs[d], w: 22, h: Self.knobHeight)) }
        items.append(build ? Item(view: drop, w: 50, h: 24, gap: 8) : Item(view: colourParam, w: 30, h: Self.knobHeight, gap: 8))
        return items
    }

    private func buildColourMenu(_ m: NSMenu) {
        if fx.state.build.knobs {
            for k in PerformFXS.builds {
                let i = RailMenuItem(PerformFXS.buildName(k), checked: k == fx.state.build.kind) { [fx] in fx.buildSelect(k) }
                i.toolTip = PerformFXS.buildWhy(k)
                m.addItem(i)
            }
            return
        }
        let kind = fx.state.colour.kind
        for k in table?.colors ?? PerformFXS.colours {
            let i = RailMenuItem(PerformFXS.colourName(k), checked: k == kind) { [fx] in fx.colourSelect(k) }
            i.toolTip = PerformFXS.colourWhy(k)
            m.addItem(i)
        }
        m.addItem(.separator())
        m.addItem(RailMenuItem(PerformFXS.colourName("off")) { [fx] in fx.colourSelect("off") })
    }

    // MARK: collapsed

    private func layoutCollapsed(_ st: FXState, show: (NSView, CGRect) -> Void, layers: inout [CALayer]) {
        var x = Tokens.s3
        let midY: CGFloat = 12
        show(toggle, CGRect(x: x, y: midY - 7, width: toggle.width, height: 14))
        x += toggle.width
        let f = RailText.label(9.5), mf = LiveFont.mono(9.5)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for u in 0..<3 {
            let s = fx.unit(u)
            guard s.on || u < 2 else { continue }
            let c = collapsed[u]
            x += Tokens.s3
            c.dot.backgroundColor = (s.on ? NSTokens.sign : NSTokens.faint.withAlphaComponent(0.5)).cgColor
            c.dot.frame = CGRect(x: x, y: midY - 2.5, width: 5, height: 5); layers.append(c.dot)
            x += 9
            let t = "\(PerformFXS.unitName(u)) \(PerformFXS.name(s.kind)) \(PerformFXS.beatLabel(s.beats))"   // [mixfocus] with its beat value
            let w = RailText.width(t, f, tracking: 1, upper: true)
            c.label.set(RailText.attr(t, f, s.on ? NSTokens.text : NSTokens.faint, tracking: 1, upper: true))
            show(c.label, CGRect(x: x - 2, y: midY - 7, width: w + 6, height: 14))
            x += w
            if s.on {
                let tt = "→ \(channelLabel(s.channel))\(s.part != 0 ? " · " + partsShort(s.part) : "")"
                let tw = RailText.width(tt, mf)
                x += 4
                c.target.set(RailText.attr(tt, mf, NSTokens.muted))
                show(c.target, CGRect(x: x - 2, y: midY - 7, width: tw + 6, height: 14))
                x += tw
            }
        }
        CATransaction.commit()
    }

    // MARK: why

    /// [mixfocus] The line under the strip would be a warning (an effect that can't work yet), not the help sentence.
    var whyIsCaution: Bool { table?.fxNames.isEmpty == true ? false : whyText().1 }   // a unit with its own effects has no strip
    private func whyText() -> (String, Bool) {
        let at = table.map { min(fx.focus, $0.fxNames.count - 1) } ?? fx.focus, s = fx.unit(at)
        let unit = table?.fxNames[at] ?? PerformFXS.unitName(at)
        if fx.focusColour, fx.state.build.knobs {
            return ("\(PerformFXS.build) \(PerformFXS.buildName(fx.state.build.kind)): \(PerformFXS.buildWhy(fx.state.build.kind)) \(PerformFXS.buildHow)", false)
        } else if fx.focusColour {
            let k = fx.state.colour.kind
            return ("\(PerformFXS.colourFX) \(PerformFXS.colourName(k)): \(PerformFXS.colourWhy(k))", false)
        } else if s.needs_stems && s.channel >= 0 && s.channel < PerformModel.maxDecks {
            return (PerformFXS.needsStems(performDeckLetter(s.channel)), true)
        }
        let target = s.part != 0 && s.channel >= 0 && s.channel < PerformModel.maxDecks ? "\(channelLabel(s.channel)) · \(partsLong(s.part))" : channelLabel(s.channel)
        let named = table?.pick(s)?.name ?? ""
        return ("\(unit) \(named.isEmpty ? PerformFXS.name(s.kind) : named) → \(target) · \(PerformFXS.clock(s)). \(PerformFXS.why(s.kind))", false)
    }

    func channelLabel(_ c: Int) -> String {
        switch c {
        case FXChannel.cfA: return PerformFXS.cfA
        case FXChannel.cfB: return PerformFXS.cfB
        case FXChannel.sampler: return PerformFXS.samplerLong
        case FXChannel.master: return L("perform.fx.masterLong", en: "MASTER")
        default: return FXChannel.isDeck(c) ? performDeckLetter(c) : L("perform.fx.masterLong", en: "MASTER")
        }
    }
    func partsShort(_ p: Int) -> String { fxPartsNS.filter { p & $0.0 != 0 }.map(\.1).joined(separator: "·") }
    func partsLong(_ p: Int) -> String { fxPartsNS.filter { p & $0.0 != 0 }.map { fxPartNameNS($0.0) }.joined(separator: " + ") }

    // MARK: one Beat FX unit's views

    @MainActor
    fileprivate final class FXUnitViews {
        let u: Int
        let label = RailLabel()
        let picker = RailPullDownKey()
        let beat = RailGroup()
        let knob = PerformKnobView()
        let on = RailKey()
        /// The second row: X-PAD, the effect's second knob, LOW / MID / HI.
        let padName = RailLabel()
        let pad: FXPadView
        /// [full] The step gate: its steps stand where the X-PAD is, its patterns behind the name; the reverb: FREEZE.
        let steps: FXStepsView
        let patterns = RailPullDownKey()
        let freeze: FXFreezeView
        let param = PerformKnobView()
        let bands = RailGroup()
        private var paramKind = ""
        let channels = RailGroup()
        let busMenu = RailPullDownKey()
        let parts = RailGroup()
        let partsMenu = RailPullDownKey()
        let prep = RailKey()
        let prepX = RailKey()
        private var s = FXUnitState.off
        private var deckCount = 4
        private var unitName = ""
        private var prepping = false
        private var fx: PerformFXModel { PerformFXModel.shared }

        init(_ u: Int, in strip: PerformFXStripView) {
            self.u = u
            pad = FXPadView(u)
            steps = FXStepsView(u)
            freeze = FXFreezeView(u)
            // Below the colour label: the order the strip's init had (its units, then the colour row), also when a
            // unit comes later ([margins] sliced build).
            for v in [label, picker, beat, knob, on, channels, busMenu, parts, partsMenu, padName, patterns, pad, steps, freeze, param, bands, prep, prepX] as [NSView] {
                if strip.colourLabel.superview === strip { strip.addSubview(v, positioned: .below, relativeTo: strip.colourLabel) } else { strip.addSubview(v) }
            }
            picker.build = { [weak self] m in self?.buildPicker(m) }
            beat.setCount(4)
            beat.keys[0].face = RailKey.Face(icon: "chevron.left", width: 20, height: 24)
            beat.keys[0].help = PerformFXS.beatDownHelp
            beat.keys[0].onPress = true
            beat.keys[0].action = { [weak self] in self?.step(-1) }
            beat.keys[1].action = { [weak self] in if CtlView.shared.now == nil || (self?.s.ms ?? 0) > 0 { self?.toggleMs() } }
            beat.keys[2].face = RailKey.Face(icon: "chevron.right", width: 20, height: 24)
            beat.keys[2].help = PerformFXS.beatUpHelp
            beat.keys[2].onPress = true
            beat.keys[2].action = { [weak self] in self?.step(1) }
            beat.keys[3].help = PerformFXS.msHelp
            beat.keys[3].action = { [weak self] in self?.toggleMs() }
            bands.setCount(3)
            for (k, bit) in zip(bands.keys, [1, 2, 4]) { k.help = PerformFXS.bandsHelp; k.onPress = true; k.action = { PerformFXModel.shared.toggleBand(u, bit) } }
            param.beside = true
            patterns.title = RailText.attr(PerformFXS.steps, RailText.label(9), NSTokens.muted, tracking: 0.6)
            patterns.help = PerformFXS.patternsHelp
            patterns.build = { [weak self] m in
                for p in PerformFXS.patterns {
                    m.addItem(RailMenuItem(p.name, checked: PerformFXModel.shared.steps[u] == p.bits) { self?.steps.set(p.bits) })
                }
            }
            padName.set(RailText.attr(PerformFXS.xpad, RailText.label(9), NSTokens.faint, tracking: 0.6))
            let fx = PerformFXModel.shared
            knob.configure(label: "", get: { fx.unit(u).depth }, set: { fx.setDepth(u, $0) }, defaultValue: 0.5, size: 22,
                           color: NSTokens.faint, format: { "\(Int(($0 * 100).rounded()))" })
            knob.textDY = PerformKnobView.knobTextDY
            knob.toolTip = PerformFXS.depthHelp
            knob.setAccessibilityLabel(PerformFXS.depthHelp)
            on.help = PerformFXS.onHelp(u)
            on.onPress = true
            on.action = { fx.toggle(u) }
            busMenu.help = PerformFXS.masterHelp
            busMenu.build = { [weak self] m in self?.buildBusMenu(m) }
            partsMenu.help = PerformFXS.allHelp
            partsMenu.indicator = false
            partsMenu.build = { [weak self] m in self?.buildParts(m) }
            prep.help = ""
            prepX.face = RailKey.Face(icon: "xmark", width: 20, height: 24)
            prepX.help = PerformFXS.allHelp
            prepX.action = { fx.part(u, 0) }
        }

        private func step(_ dir: Int) {
            let opt = NSEvent.modifierFlags.contains(.option)
            if s.ms > 0 {
                fx.setMs(u, dir < 0 ? max(1, opt ? s.ms - 10 : s.ms / 2) : min(PerformFXS.maxMs(s.kind), opt ? s.ms + 10 : s.ms * 2))
            } else { fx.beatStep(u, dir) }
        }
        private func toggleMs() { if s.ms > 0 { fx.setBeats(u, s.beats) } else { fx.setMs(u, PerformFXModel.freeMs(s)) } }

        private func buildPicker(_ m: NSMenu) {
            let kind = fx.unit(u).kind
            if let t = CtlView.shared.now {   // [ctlview] the unit's own positions, in its order
                let now = t.pick(fx.unit(u))
                for p in t.picks {
                    let i = RailMenuItem(p.name.isEmpty ? PerformFXS.name(p.kind) : p.name, checked: p == now) { [u] in PerformFXModel.shared.pick(u, p) }
                    i.toolTip = PerformFXS.why(p.kind)
                    m.addItem(i)
                }
                return
            }
            for k in PerformFXS.kinds {
                let i = RailMenuItem(PerformFXS.name(k), checked: k == kind) { [u] in PerformFXModel.shared.select(u, k) }
                i.toolTip = PerformFXS.why(k)
                m.addItem(i)
            }
        }
        private func buildBusMenu(_ m: NSMenu) {
            let ch = fx.unit(u).channel, u = self.u
            let items: [(Int, String, String)] = [
                (FXChannel.master, L("perform.fx.masterLong", en: "MASTER"), PerformFXS.masterHelp),
                (FXChannel.cfA, PerformFXS.cfA, PerformFXS.cfAHelp),
                (FXChannel.cfB, PerformFXS.cfB, PerformFXS.cfBHelp),
                (FXChannel.sampler, PerformFXS.samplerLong, PerformFXS.samplerHelp),
            ]
            for (target, title, help) in items {
                let i = RailMenuItem(title, checked: ch == target) { PerformFXModel.shared.channel(u, target) }
                i.toolTip = help
                m.addItem(i)
            }
        }
        private func buildParts(_ m: NSMenu) {
            let part = fx.unit(u).part, u = self.u
            m.addItem(RailMenuItem(PerformFXS.all) { PerformFXModel.shared.part(u, 0) })
            for p in fxPartsNS {
                m.addItem(RailMenuItem(fxPartNameNS(p.0), checked: part & p.0 != 0) { PerformFXModel.shared.part(u, part ^ p.0) })
            }
        }

        func configure(_ s: FXUnitState, deckCount: Int, trackIDs: [String?], ready: [Bool], busy: [Bool]) {
            self.s = s; self.deckCount = deckCount
            let lab = RailText.label(9.5)
            let table = CtlView.shared.now
            unitName = table.flatMap { $0.fxNames.indices.contains(self.u) ? $0.fxNames[self.u] : nil } ?? PerformFXS.unitName(self.u)
            label.set(RailText.attr(unitName, lab, s.on ? NSTokens.sign : NSTokens.faint, tracking: 1, upper: true))
            let pickName = table?.pick(s)?.name ?? ""
            picker.title = RailText.attr(pickName.isEmpty ? PerformFXS.name(s.kind) : pickName, RailText.label(10.5), NSTokens.text, tracking: 0.8)
            picker.help = "\(PerformFXS.why(s.kind))\n\(PerformFXS.pickHelp)"
            let msMode = s.ms > 0
            beat.keys[1].face = RailKey.Face(title: msMode ? "\(Int(s.ms.rounded()))" : PerformFXS.beatLabel(s.beats), width: 38, height: 24,
                                             titleColor: msMode ? NSColor(PerformDeckInk.caution) : s.on ? NSTokens.hi : NSTokens.text, mono: 10.5)
            beat.keys[1].help = PerformFXS.clock(s) + "\n" + PerformFXS.msHelp
            beat.keys[3].face = RailKey.Face(title: PerformFXS.ms, lit: msMode, width: 28, height: 24)
            knob.setColor(s.on ? NSTokens.sign : NSTokens.faint)
            on.face = RailKey.Face(title: PerformFXS.on, lit: s.on, width: 34, height: 24)
            configurePad(s)
            // An effect left on a deck that is no longer shown: that deck's letter stays, lit, until another is chosen.
            // Bus targets follow the decks: CF.A, CF.B, SMP, M.
            let shown = Array(0..<deckCount) + (FXChannel.isDeck(s.channel) && s.channel >= deckCount ? [s.channel] : [])
            let buses: [(Int, String, String, CGFloat?)] = [
                (FXChannel.cfA, PerformFXS.cfA, PerformFXS.cfAHelp, nil),
                (FXChannel.cfB, PerformFXS.cfB, PerformFXS.cfBHelp, nil),
                (FXChannel.sampler, PerformFXS.sampler, PerformFXS.samplerHelp, nil),
                (FXChannel.master, PerformFXS.master, PerformFXS.masterHelp, 24),
            ]
            let away = shown.count > deckCount
            let deckRoom = CGFloat(28 * deckCount)
            let slim = (deckRoom / CGFloat(max(shown.count, 1)) * 2).rounded(.down) / 2
            channels.setCount(shown.count + buses.count)
            for (i, k) in channels.keys.enumerated() {
                let u = self.u
                if i < shown.count {
                    let d = shown[i]
                    k.face = RailKey.Face(title: performDeckLetter(d), lit: s.channel == d, width: 22, height: 24)
                    k.squeezed = away ? slim : nil
                    k.help = d >= deckCount ? PerformFXS.channelAway(performDeckLetter(d)) : PerformFXS.channelHelp(performDeckLetter(d))
                    k.action = { PerformFXModel.shared.channel(u, d) }
                } else {
                    let (ch, title, help, w) = buses[i - shown.count]
                    k.face = RailKey.Face(title: title, lit: s.channel == ch, width: w, height: 24)
                    k.squeezed = nil
                    k.help = help
                    k.action = { PerformFXModel.shared.channel(u, ch) }
                }
            }
            channels.needsLayout = true
            // Bus pull-down (used when both FX1 and FX2 are side-by-side so channels + buses fit cleanly).
            let busOn = !FXChannel.isDeck(s.channel)
            let busTitle: String = switch s.channel {
            case FXChannel.cfA: PerformFXS.cfA
            case FXChannel.cfB: PerformFXS.cfB
            case FXChannel.sampler: PerformFXS.sampler
            default: PerformFXS.master
            }
            busMenu.title = RailText.attr(busTitle, RailText.label(10), busOn ? NSTokens.hi : NSTokens.muted)
            busMenu.help = switch s.channel {
            case FXChannel.cfA: PerformFXS.cfAHelp
            case FXChannel.cfB: PerformFXS.cfBHelp
            case FXChannel.sampler: PerformFXS.samplerHelp
            default: "\(PerformFXS.masterHelp)\nChoose MASTER, CF.A, CF.B or SAMPLER"
            }
            // Stem FX target.
            let d = s.channel
            let deckCh = d >= 0 && d < PerformModel.maxDecks
            let isReady = deckCh && ready[d]
            let refuse: String? = deckCh ? nil : PerformFXS.partMasterReason
            prepping = s.part != 0 && deckCh && !isReady
            if prepping {
                let empty = trackIDs.indices.contains(d) && trackIDs[d] == nil
                let reason = empty ? PerformFXS.noTrack(performDeckLetter(d)) : nil
                prep.face = RailKey.Face(title: busy[d] ? PerformFXS.preparing : PerformFXS.prepare, color: NSColor(PerformDeckInk.caution),
                                         enabled: reason == nil, height: 24)
                let h = PerformFXS.needsStems(performDeckLetter(d))
                prep.help = reason.map { "\(h)\n\($0)" } ?? h
                prep.action = { PerformStemsModel.shared.prepareDeck(d) }
            }
            let bits = table.map { t in fxPartsNS.compactMap { p in t.fxParts.first { $0 & p.0 != 0 && $0 & (p.0 - 1) == 0 }.map { ($0, $0 == 12 ? "I" : p.1, p.2) } } } ?? fxPartsNS
            parts.setCount(bits.count + 1)
            parts.keys[0].face = RailKey.Face(title: PerformFXS.all, lit: s.part == 0, width: 32, height: 24)
            parts.keys[0].help = PerformFXS.allHelp
            let u = self.u
            parts.keys[0].action = { PerformFXModel.shared.part(u, 0) }
            for (i, p) in bits.enumerated() {
                let k = parts.keys[i + 1]
                k.face = RailKey.Face(title: p.1, lit: s.part & p.0 != 0, color: p.2, enabled: refuse == nil, width: 20, height: 24)
                let h = PerformFXS.partHelp(p.0 == 12 ? CtlViewS.inst : fxPartNameNS(p.0))
                k.help = refuse.map { "\(h)\n\($0)" } ?? h
                let part = s.part
                k.action = { PerformFXModel.shared.part(u, part ^ p.0) }
            }
            parts.needsLayout = true
            partsMenu.title = RailText.attr(s.part == 0 ? PerformFXS.all : partsShortNS(s.part), RailText.label(10), s.part == 0 ? NSTokens.muted : NSTokens.hi)
            partsMenu.enabled = deckCh
            partsMenu.help = refuse ?? PerformFXS.allHelp
        }

        func items(compact: Bool, chips: Bool, inlineBuses: Bool, label showLabel: Bool) -> [Item] {
            var r: [Item] = []
            if showLabel {
                let f = RailText.label(9.5)
                r.append(Item(view: label, w: RailText.width(unitName, f, tracking: 1, upper: true), h: 14))
            }
            let table = CtlView.shared.now
            r.append(Item(view: picker, w: !compact ? 104 : chips ? 84 : 78, h: 20))
            let noMs = compact || CtlView.shared.now != nil   // [ctlview] no unit has free time
            if beat.keys[3].isHidden != noMs { beat.keys[3].isHidden = noMs }
            beat.needsLayout = true
            r.append(Item(view: beat, w: beat.groupWidth, h: 24))
            r.append(Item(view: knob, w: 22, h: PerformFXStripView.knobHeight))
            r.append(Item(view: on, w: on.keyWidth, h: 24))
            if table?.fxChannels != false {
                let busStart = channels.keys.count - 4
                for idx in max(0, busStart)..<channels.keys.count {
                    if channels.keys[idx].isHidden == inlineBuses { channels.keys[idx].isHidden = !inlineBuses }
                }
                channels.needsLayout = true
                r.append(Item(view: channels, w: channels.groupWidth, h: 24))
                if !inlineBuses { r.append(Item(view: busMenu, w: 46, h: 20, gap: 4)) }
            }
            if let table {
                if !table.fxParts.isEmpty { r.append(Item(view: parts, w: parts.groupWidth, h: 24)) }
                if prepping { r.append(Item(view: prep, w: prep.keyWidth, h: 24)); r.append(Item(view: prepX, w: prepX.keyWidth, h: 24)) }
                return r
            }
            if chips { r.append(Item(view: parts, w: parts.groupWidth, h: 24)) } else { r.append(Item(view: partsMenu, w: 36, h: 20)) }
            return r
        }

        private func configurePad(_ s: FXUnitState) {
            var f = FXPadView.Face(on: s.on)
            if s.kind == "pitch" {
                f.labels = PerformFXS.pitches.map { $0 > 0 ? "+\($0)" : $0 < 0 ? "−\(-$0)" : "0" }
                let at = (s.depth - 0.5) * 24
                f.at = PerformFXS.pitches.firstIndex { abs(Double($0) - at) < 0.05 }
            } else {
                let l = PerformFXS.beatList(s.kind)
                f.labels = l.map(PerformFXS.beatLabel)
                f.at = s.ms > 0 ? nil : l.firstIndex { abs($0 - s.beats) < 1e-6 }
            }
            pad.face = f
            for (k, (name, bit)) in zip(bands.keys, [(PerformFXS.low, 1), (PerformFXS.mid, 2), (PerformFXS.hi, 4)]) {
                k.face = RailKey.Face(title: name, lit: s.bands & bit != 0, height: 24)
            }
            bands.needsLayout = true
            let p = PerformFXS.param(s.kind)
            if paramKind != s.kind {
                paramKind = s.kind
                let fx = self.fx, u = self.u, name = p?.name ?? ""
                param.configure(label: name, get: { fx.unit(u).param }, set: { fx.setParam(u, $0) }, defaultValue: PerformFXModel.defaultParam(s.kind), size: 22, color: NSTokens.sign,
                                format: { [weak param, jet = s.kind == "flanger"] in   // [build] the flanger's last quarter goes through zero
                                    jet && $0 >= 0.75 ? PerformFXS.jet : param?.isHeld == true ? "\(Int((($0 - 0.5) * 200).rounded()))" : name
                                })
                param.toolTip = p?.help
            }
            param.setColor(s.on ? NSTokens.sign : NSTokens.faint)
        }

        /// The second row, in `r`: X-PAD first and widest, the ranges always at the end.
        func layoutPad(_ r: CGRect, label: Bool, show: (NSView, CGRect) -> Void) {
            let y = r.minY + (r.height - 24) / 2
            var x1 = r.maxX - bands.groupWidth
            show(bands, CGRect(x: x1, y: y, width: bands.groupWidth, height: 24))
            x1 -= 6
            if prepping {
                for k in [prepX, prep] { x1 -= k.keyWidth; show(k, CGRect(x: x1, y: y, width: k.keyWidth, height: 24)); x1 -= k === prepX ? 4 : 6 }
            }
            if let p = PerformFXS.param(s.kind) {
                let w = 22 + 4 + max(RailText.width(p.name, PerformKnobView.font), 24) + 2
                x1 -= w
                show(param, CGRect(x: x1, y: r.minY, width: w, height: 22))
                x1 -= 6
            }
            if s.kind == "gate" {
                let w = RailText.width(PerformFXS.steps, RailText.label(9), tracking: 0.6) + 18
                show(patterns, CGRect(x: r.minX - 2, y: r.minY + (r.height - 20) / 2, width: w, height: 20))
                show(steps, CGRect(x: r.minX + w + 2, y: r.minY, width: max(x1 - r.minX - w - 2, 0), height: r.height))
                return
            }
            if PerformFXS.freezes.contains(s.kind) {
                // A snowflake where the word would squeeze the X-PAD.
                freeze.compact = x1 - r.minX - FXFreezeView.width < 240
                let w = freeze.compact ? 24 : FXFreezeView.width
                x1 -= w
                show(freeze, CGRect(x: x1, y: y, width: w, height: 24))
                x1 -= 6
            }
            let name = RailText.width(PerformFXS.xpad, RailText.label(9), tracking: 0.6)
            show(padName, CGRect(x: r.minX - 2, y: r.minY + (r.height - 14) / 2 + 1, width: name + 6, height: 14))
            let x0 = r.minX + name + 6
            show(pad, CGRect(x: x0, y: r.minY, width: max(x1 - x0, 0), height: r.height))
        }
    }
}

/// [aklower] Remembered UI state written on a hot path goes to a defaults suite of its own: any write to
/// `UserDefaults.standard` re-evaluates every `@AppStorage` view in the window (measured: 20 SwiftUI bodies + 2
/// whole-window layouts per write, whatever the key), a suite write costs nothing.
@MainActor enum FastPrefs {
    /// [aklight] The app's bundle id; a bare build (no bundle: snapshots, the launch gate) its process name, so a
    /// binary run under its own name doesn't share "summit.fastprefs" with every other agent's bare run.
    nonisolated static let suite = (Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName.lowercased()) + ".fastprefs"
    static let store = UserDefaults(suiteName: FastPrefs.suite) ?? .standard
    /// A value from FastPrefs, else the old standard key (read once: where it lived before).
    nonisolated static func read<T>(_ key: String) -> T? {
        let s = UserDefaults(suiteName: FastPrefs.suite)
        return (s?.object(forKey: key) as? T) ?? (UserDefaults.standard.object(forKey: key) as? T)
    }
    /// Tests (UIQAState.reset): forget everything.
    static func reset() {
        for k in store.dictionaryRepresentation().keys where k.hasPrefix("perform.") || k.hasPrefix("library.") || k.hasPrefix("tracks.") || k.hasPrefix("tagPanel.") || k.hasPrefix("summit.pl.") { store.removeObject(forKey: k) }   // [akplaylists] the Playlists tree width
        PerformFXTab.reload()
        PKPrefs.shared.reload()
        CtlView.shared.reload(); CtlUnits.shared.reload()   // [ctlview]
        PerformColumnWeights.reset()   // [aklower]
        PerformFocus.shared.reload()   // [mixfocus]
        TagPanelPrefs.state.reload()
    }
}

/// The FX strip's FX1 / FX2 tab (narrow rows). Clicks write `FastPrefs`; a write of the old key
/// (`UserDefaults.standard` "perform.fx.tab": tests, UILint states) still switches it.
@MainActor enum PerformFXTab {
    private static let key = "perform.fx.tab"
    private static var lastStandard = UserDefaults.standard.object(forKey: key) as? Int
    private(set) static var value = initial()
    private static func initial() -> Int {
        let v = (FastPrefs.store.object(forKey: key) as? Int) ?? UserDefaults.standard.integer(forKey: key)
        return min(max(v, 0), 1)
    }
    static func reload() { lastStandard = UserDefaults.standard.object(forKey: key) as? Int; value = initial() }
    static func set(_ t: Int) { value = min(max(t, 0), 1); FastPrefs.store.set(value, forKey: key) }
    /// The standard key changed (someone wrote it): it wins.
    static func adoptStandard() {
        let s = UserDefaults.standard.object(forKey: key) as? Int
        guard s != lastStandard else { return }
        lastStandard = s
        set(s ?? 0)
    }
}

/// The FX1 / FX2 strip's "BEAT FX" toggle: chevron + label.
@MainActor
final class FXToggle: RailBox {
    var action: () -> Void = {}
    private let chevron = NSImageView()
    private let label = RailLabel()
    private var isOpen = true
    private(set) var width: CGFloat = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(chevron); addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(open: Bool, lit: Bool) {
        isOpen = open
        let f = RailText.label(10)
        let c = lit ? NSTokens.hi : NSTokens.muted
        chevron.image = RailKey.symbol(open ? "chevron.down" : "chevron.right", 8, .bold)
        chevron.contentTintColor = c
        label.set(RailText.attr(PerformFXS.beatFX, f, c, tracking: 1.6, upper: true))
        let cw = chevron.image?.size.width ?? 8
        width = cw + 5 + RailText.width(PerformFXS.beatFX, f, tracking: 1.6, upper: true)
        toolTip = open ? PerformFXS.collapse : PerformFXS.expand
        setAccessibilityLabel(PerformFXS.beatFX)
        setAccessibilityHelp(toolTip)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let s = chevron.image?.size ?? .zero
        chevron.frame = CGRect(x: 0, y: ((bounds.height - s.height) / 2).rounded(), width: s.width, height: s.height)
        label.frame = CGRect(x: s.width + 5 - 2, y: 0, width: bounds.width - s.width + 4, height: bounds.height)
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { action() } }
    override func mouseDown(with e: NSEvent) {}
    override func accessibilityPerformPress() -> Bool { action(); return true }
}

@MainActor private func fxPartNameNS(_ bit: Int) -> String {
    switch bit {
    case 1: return L("perform.fx.pVocal", en: "vocals")
    case 2: return L("perform.fx.pDrums", en: "drums")
    case 4: return L("perform.fx.pBass", en: "bass")
    default: return L("perform.fx.pInst", en: "instruments")
    }
}
private func partsShortNS(_ p: Int) -> String { fxPartsNS.filter { p & $0.0 != 0 }.map(\.1).joined(separator: "·") }

/// SwiftUI host of the AppKit strip (until PerformScreen's lower slots are AppKit): a fixed frame per state, so
/// nothing inside it lays out the window.
struct PerformFXStripHost: NSViewRepresentable {
    let open: Bool
    let whyLine: Bool
    let toggle: () -> Void
    func makeNSView(context: Context) -> PerformFXStripView {
        let v = PerformFXStripView()
        v.uiAnchor("perf.fx")
        return v
    }
    func updateNSView(_ v: PerformFXStripView, context: Context) {
        v.open = open
        v.whyLine = whyLine
        v.onToggleOpen = toggle
        v.active = context.environment.screenActive
    }
    static func dismantleNSView(_ v: PerformFXStripView, coordinator: ()) { v.active = false }
}

extension PerformFXStripView {
    /// Tests: what a click on the FX1 / FX2 key does.
    func clickTab(_ u: Int) { PerformFXTab.set(u); refresh() }
    /// Tests: Beat FX unit's ON key.
    func fxOnKey(_ u: Int) -> RailKey? { units.indices.contains(u) ? units[u].on : nil }
}
