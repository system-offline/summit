import AppKit
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

// [akdecks] Perform's mixer column in AppKit (was PerformMixerPanel, SwiftUI): per-deck EQ / filter knobs, channel
// faders with their readouts, the master / cue meters, the crossfader, master / phones / cue mix and Blend–Split, and
// the master fidelity line. Knobs, faders, readouts and meters are frame sinks (LiveKit); this view lays them out
// once per size / deck count and re-reads only `audioOn` and the headphone mode (observed).

@MainActor final class PKMixerView: PKView {
    let model: PerformModel
    let pair: Int
    let state: PKScreenState
    var compact = false { didSet { if compact != oldValue { configure(); needsLayout = true } } }
    var deckCount = 2 { didSet { if deckCount != oldValue { configure(); attachFidelity(!isHidden && showOutputNow); needsLayout = true } } }
    /// [r36] Six decks: three low mixers. The first has the crossfader, the second master / phones / cue mix, the third
    /// the phones mode and the master line.
    private var dense: Bool { deckCount >= 6 }

    private let top = PKThrough()
    /// The padded content (SwiftUI's VStack), centred vertically in the row like the HStack placed it.
    private let inner = PKThrough()
    private var knobs: [[PKKnobCell]] = []    // [side][4]
    private var trims: [PKKnobCell] = []
    private var faders: [PKChannelFader] = []
    private let meters = PKMeters()
    private let xfader = PerformLiveFaderView(frame: .zero)
    private let xA = PKLabel(performDeckLetter(0), font: PKFont.display(9), color: PKColor.deck(0))
    private let xB = PKLabel(performDeckLetter(1), font: PKFont.display(9), color: PKColor.deck(1))
    private let xReadout = PerformLiveLabel(font: LiveFont.mono(8.5), align: .center)
    private var outKnobs: [PKKnobCell] = []
    /// [ctlview] All three; `outKnobs` is those the view shows. The channels' FILTER and COLOR knobs share a place.
    private var allOut: [PKKnobCell] = [], filters: [PKKnobCell] = [], colors: [PKKnobCell] = []
    private var phonesMode = true, table: CtlLayout?
    private func follow(_ t: CtlLayout?) {
        table = t
        let color = t?.colorKnobs == true, m = model.mixerNow
        for side in 0..<2 {
            let c = color ? colors[side] : filters[side], o = color ? filters[side] : colors[side]
            knobs[side][3] = c; show(c, true); show(o, false)
        }
        // A knob the unit has none for stays while it is off its usual place.
        let vals: [(CtlLayout.Out, Bool)] = [(.master, abs(m.master - 0.8) > 0.005), (.phones, abs(m.phones - 0.8) > 0.005), (.cueMix, abs(m.cueMix - 0.5) > 0.005)]
        outKnobs = zip(allOut, vals).filter { t?.outs.contains($1.0) != false || $1.1 }.map(\.0)
        for k in allOut where !outKnobs.contains(where: { $0 === k }) { show(k, false) }
        phonesMode = t?.outs.contains(.mode) != false || model.mixer.mode == .split
        configure()
        needsLayout = true
        superview?.needsLayout = true
    }
    private let modeTitle = PKLabel(PerfS.phonesMode.uppercased(), font: PKFont.label(9), color: PKColor.muted, kern: 1)
    private let mode = PKSegmented([PerfS.blend, PerfS.split], compact: true)
    private var fidelity: PKFidelityMaster?
    private var obs: PKObservation?

    /// [r38] `staged`: made a few controls per `buildStep()` (Prewarm: all at once is 7 ms); `finishBuild()` makes what is left.
    init(model: PerformModel, pair: Int, state: PKScreenState, staged: Bool = false) {
        self.model = model; self.pair = pair; self.state = state
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        for side in 0..<2 {
            parts += [{ [unowned self] in makeKnobs(side) }, { [unowned self] in makeColor(side) }, { [unowned self] in makeFader(side) }]
        }
        parts += [{ [unowned self] in makeCross() }, { [unowned self] in makeOutputs() }, { [unowned self] in makeMode() }]
        if !staged { finishBuild() }
    }
    private var parts: [() -> Void] = []
    /// The next few controls; false once all are there.
    func buildStep() -> Bool {
        if !parts.isEmpty { parts.removeFirst()() }
        return !parts.isEmpty
    }
    func finishBuild() { while buildStep() {} }

    private func makeKnobs(_ side: Int) {
            let m = model, d = 2 * pair + side
            let off = PerfS.filterOff
            let eqText: (Double) -> String = { PerfS.eqDB($0, isolator: AudioOutputModel.shared.eqIsolator) }
            let eqMode: () -> Double = { AudioOutputModel.shared.eqIsolator ? 1 : 0 }   // (the readout follows the mode)
            let cells = [
                PKKnobCell(label: PerfS.hi, get: { m.decks.knobs(d).peek(.eqHigh) }, set: { m.setEQ(d, .high, $0) }, def: 0.5,
                           color: PKColor.deck(d), help: PerfS.eqHelp(.high, d), format: eqText, extra: eqMode),
                PKKnobCell(label: PerfS.mid, get: { m.decks.knobs(d).peek(.eqMid) }, set: { m.setEQ(d, .mid, $0) }, def: 0.5,
                           color: PKColor.deck(d), help: PerfS.eqHelp(.mid, d), format: eqText, extra: eqMode),
                PKKnobCell(label: PerfS.low, get: { m.decks.knobs(d).peek(.eqLow) }, set: { m.setEQ(d, .low, $0) }, def: 0.5,
                           color: PKColor.deck(d), help: PerfS.eqHelp(.low, d), format: eqText, extra: eqMode),
                PKKnobCell(label: PerfS.filter, get: { m.decks.knobs(d).peek(.filter) }, set: { m.setFilter(d, $0) }, def: 0.5,
                           color: PKColor.violet, help: PerfS.filterHelp(d), format: { PerfS.filterText($0, off: off) }),
            ]
            cells[0].uiAnchor("perf.hi.\(d)")
            for c in cells.prefix(3) { c.eqMenu = true }
            for (c, k) in zip(cells, ["deck.eq_high", "deck.eq_mid", "deck.eq_low", "deck.filter"]) { c.knob.hardware = { CtlPickups.shared.hardware(k, d) } }   // [ctlview]
            cells[3].onTitle = { [weak self] v in
                guard let self else { return }
                if PKPopover.justClosed(v) { return }
                PKPopover.show(PKFilterSound(), state: self.state, from: v, below: true, width: 260)
            }
            cells[3].uiAnchor("perf.filter.\(d)")
            for c in cells { top.addSubview(c) }
            knobs.append(cells)
            filters.append(cells[3])
    }
    private func makeColor(_ side: Int) {
            let d = 2 * pair + side, fx = PerformFXModel.shared, off = PerfS.filterOff
            let col = PKKnobCell(label: CtlViewS.colorKnob, get: { fx.knob(d) }, set: { fx.turn(d, $0) }, def: 0.5,
                                 color: PKColor.cyan, help: PerformFXS.colourKnob(performDeckLetter(d)),
                                 format: { fx.state.build.knobs ? PerformFXS.buildText($0, off: off) : PerfS.filterText($0, off: off) },
                                 extra: { fx.state.build.knobs ? 1 : 0 })
            col.knob.hardware = { CtlPickups.shared.hardware("colour.param", d) }
            col.uiAnchor("perf.color.\(d)")
            col.isHidden = true
            top.addSubview(col)
            colors.append(col)
    }
    private func makeFader(_ side: Int) {
            let m = model, d = 2 * pair + side
            // The track's gain: what the automatic gain chose, plus the knob.
            // (C's and D's stand one above the other, so they say whose they are.)
            let t = PKKnobCell(label: pair >= 1 ? "\(PerfS.trim) \(performDeckLetter(d))" : PerfS.trim, get: { m.decks.knobs(d).peek(.trim) }, set: { m.setTrim(d, $0) }, def: 0.5,
                               color: PKColor.deck(d), help: PerfS.trimHelp(d),
                               format: { PerfS.gainDB(m.decks.knobs(d).peekAutoGain() + ($0 - 0.5) * 24) }, titleColor: PKColor.faint,
                               extra: { m.decks.knobs(d).peekAutoGain() })
            t.uiAnchor("perf.trim.\(d)")
            t.knob.hardware = { CtlPickups.shared.hardware("deck.trim", d) }
            inner.addSubview(t)
            trims.append(t)
            let f = PKChannelFader(d: d, model: m)
            top.addSubview(f)
            faders.append(f)
    }
    private func makeCross() {
        let m = model
        top.addSubview(meters)
        meters.model = m
        top.uiAnchor("perfmix.top.\(pair)")
        inner.addSubview(top)

        xfader.get = { m.mixerNow.crossfader }
        xfader.set = { m.setCrossfader($0) }
        xfader.defaultValue = 0.5
        xfader.reset = .notFromEnds
        xfader.vertical = false
        xfader.hardware = { CtlPickups.shared.hardware("crossfader") }
        xfader.color = PKColor.tube
        xfader.toolTip = PerfS.crossfaderHelp
        xfader.label = ""
        xReadout.model = m
        xReadout.provider = { m in (PerfS.crossfaderText(m.mixerNow.crossfader), NSTokens.faint) }
        for v in [xA, xB, xfader, xReadout] as [NSView] { inner.addSubview(v) }

    }
    private func makeOutputs() {
        let m = model
        let pct: (Double) -> String = { "\(Int(($0 * 100).rounded()))" }
        outKnobs = [
            PKKnobCell(label: PerfS.master, get: { m.mixerNow.master }, set: { m.setMaster($0) }, def: 0.8, color: PKColor.tube,
                       help: PerfS.masterHelp, format: pct, knobMetrics: true),
            PKKnobCell(label: PerfS.phones, get: { m.mixerNow.phones }, set: { m.setPhones($0) }, def: 0.8, color: PKColor.cyan,
                       help: PerfS.phonesHelp, format: pct, knobMetrics: true),
            PKKnobCell(label: PerfS.cueMix, get: { m.mixerNow.cueMix }, set: { m.setCueMix($0) }, def: 0.5, color: PKColor.cyan,
                       help: PerfS.cueMixHelp, format: PerfS.cueMixText, knobMetrics: true),
        ]
        for k in outKnobs { inner.addSubview(k) }
        for k in outKnobs.prefix(2) { k.knob.reset = .lowersOnly }   // master, phones
        allOut = outKnobs
        for (k, n) in zip(outKnobs, ["master_volume", "headphone_volume", "cue_mix"]) { k.knob.hardware = { CtlPickups.shared.hardware(n) } }
    }
    private func makeMode() {
        let m = model
        mode.toolTip = PerfS.modeHelp
        mode.setAccessibilityLabel(PerfS.phonesMode)
        mode.onPick = { k in m.setHeadphoneMode(k == 0 ? .blend : .split) }
        inner.addSubview(modeTitle)
        inner.addSubview(mode)
        addSubview(inner)
        inner.uiAnchor("perfmix.panel.\(pair)")
        configure()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// The fidelity line is in the tree only while it shows: a hidden island would still report
    /// its UI anchor.
    private func attachFidelity(_ on: Bool) {
        guard let f = fidelity else { return }
        if on, f.superview !== inner { inner.addSubview(f) } else if !on, f.superview != nil { f.removeFromSuperview() }
    }
    override var isHidden: Bool { didSet { if isHidden != oldValue { if !isHidden { makeFidelity() }; attachFidelity(!isHidden && showOutputNow) } } }
    private var showOutputNow: Bool { showMode }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
        if !isHidden { makeFidelity() }
    }
    /// [r38] A mixer put in hidden gets its line in a step of its own (`PKScreenView.warmMixers`), or when it shows.
    func makeFidelity() {
        guard window != nil, fidelity == nil else { return }
        let i = PKFidelityMaster(state: state)
        i.compact = compact || pair >= 1
        i.onResize = { [weak self] in self?.needsLayout = true }
        fidelity = i
        if !isHidden { inner.addSubview(i) }
        needsLayout = true
    }

    private func refresh() {
        let on = model.audioOn
        let a: CGFloat = on ? 1 : 0.45
        if alphaValue != a { alphaValue = a }
        mode.selected = model.mixer.mode == .split ? 1 : 0
        let t = CtlView.shared.forMixer
        if t != table || t != nil && !phonesMode && model.mixer.mode == .split { follow(t) }
        let builds = PerformFXModel.shared.state.build.knobs
        for (side, c) in colors.enumerated() {
            let n = performDeckLetter(2 * pair + side), help = builds ? PerformFXS.buildKnob(n) : PerformFXS.colourKnob(n)
            if c.toolTip != help { c.toolTip = help; c.knob.toolTip = help }
        }
        // A dynamic track's gain leans on the limiter: the trim's help says by how much.
        for (side, t) in trims.enumerated() {
            let d = 2 * pair + side
            let help = PerfS.trimHelp(d, lean: model.decks.knobs(d).leanDb)
            if t.toolTip != help { t.toolTip = help; t.knob.toolTip = help }
        }
    }

    private func configure() {
        let size: CGFloat = compact ? 22 : 30
        for k in knobs.flatMap({ $0 }) + filters + colors { k.size = size }
        for t in trims { t.size = 22; t.beside = !compact || dense && pair == 0 }
        for f in faders { f.length = compact ? 70 : 112 }
        for k in allOut { k.size = dense ? 22 : compact ? 20 : 24; k.beside = dense }
    }

    // MARK: layout

    /// Columns of the top row: knobs | fader | meters | fader | knobs.
    private var knobColW: [CGFloat] {
        // a 2×2 grid: column widths = the wider cell in each column
        knobs.map { c in [max(c[0].idealWidth, c[2].idealWidth), max(c[1].idealWidth, c[3].idealWidth)] }.flatMap { $0 }
    }
    private func gridW(_ side: Int) -> CGFloat {
        let c = knobs[side]
        return max(c[0].idealWidth, c[2].idealWidth) + 2 + max(c[1].idealWidth, c[3].idealWidth)
    }
    private func gridH(_ side: Int) -> CGFloat {
        let c = knobs[side]
        return max(c[0].idealHeight, c[1].idealHeight) + (compact ? 0 : 2) + max(c[2].idealHeight, c[3].idealHeight)
    }
    private var middleW: CGFloat { 40 }
    private var topSpacing: CGFloat { compact ? 3 : 6 }

    var topWidth: CGFloat { gridW(0) + faders[0].idealWidth + middleW + faders[1].idealWidth + gridW(1) + 4 * topSpacing }
    private var xfW: CGFloat { (compact ? 130 : 190) + 12 + xA.ideal.width + xB.ideal.width }
    private var outputW: CGFloat {
        outKnobs.reduce(0) { $0 + $1.idealWidth } + 3 * 4 + (phonesMode ? max(modeTitle.ideal.width, mode.idealWidth) : 0)
    }
    private var showOutput: Bool { pair == 1 || deckCount < 4 }
    private var showMode: Bool { dense ? pair == 2 : showOutput }
    static let sixDeckWidth: CGFloat = 300
    /// 4 decks: fixed, so both rows line up; wide enough for the master line's longest reading (PerformLayoutTests).
    static let fourDeckWidth: CGFloat = 264
    /// The width the mixer wants (2 decks: its ideal; 4 decks: the screen gives it `fourDeckWidth`).
    var idealWidth: CGFloat {
        if dense { return Self.sixDeckWidth }
        var w = topWidth
        if pair == 0 { w = max(w, xfW) }
        if showOutput { w = max(w, outputW, fidelity?.fit.width ?? 0) }
        return w + 2 * (compact ? 4 : Tokens.s2)
    }

    override func layout() {
        super.layout()
        // Squeeze the vertical gaps when the row is shorter than the content (4 decks on a short window), like the
        // SwiftUI stack's spacing did before it overflowed.
        let padV: CGFloat = compact ? 4 : Tokens.s2, gap: CGFloat = compact ? 4 : 8
        for (p, g) in [(padV, gap), (3, 3), (3, 2), (3, 1), (3, 0), (2, 0), (0, 0)] as [(CGFloat, CGFloat)] {
            let h = lay(padV: p, gap: g)
            if ProcessInfo.processInfo.environment["PK_MIXDBG"] != nil { print("[mixdbg] pair \(pair) \(p),\(g) → \(h) of \(bounds.height) fid \(fidelity?.fit ?? .zero)") }
            if h <= bounds.height + 0.5 { break }
        }
    }

    @discardableResult private func lay(padV: CGFloat, gap: CGFloat) -> CGFloat {
        let IW = max(bounds.width, idealWidth)
        let W = IW
        var y = padV
        // top row (aligned top)
        let tw = topWidth
        let gh = max(gridH(0), gridH(1)), tr = trims[0].idealHeight
        // 2 decks: TRIM in the space under each knob grid, beside the taller faders.
        let th = max(compact ? gh : gh + 2 + tr, faders[0].idealHeight, pair == 0 ? meters.idealHeight(compact) : 0)
        inner.place(top, CGRect(x: ((W - tw) / 2).rounded(), y: y, width: tw, height: th))
        var x: CGFloat = 0
        func grid(_ side: Int) {
            let c = knobs[side]
            let c0 = max(c[0].idealWidth, c[2].idealWidth), c1 = max(c[1].idealWidth, c[3].idealWidth)
            let r0 = max(c[0].idealHeight, c[1].idealHeight)
            let r1y = r0 + (compact ? 0 : 2)
            for (k, cell) in c.enumerated() {
                let colX = x + (k % 2 == 0 ? 0 : c0 + 2)
                let colW = k % 2 == 0 ? c0 : c1
                let rowY: CGFloat = k < 2 ? 0 : r1y
                let rowH = k < 2 ? r0 : max(c[2].idealHeight, c[3].idealHeight)
                top.place(cell, CGRect(x: colX + ((colW - cell.idealWidth) / 2).rounded(), y: rowY + ((rowH - cell.idealHeight) / 2).rounded(),
                                       width: cell.idealWidth, height: cell.idealHeight))
            }
            x += c0 + 2 + c1 + topSpacing
        }
        grid(0)
        top.place(faders[0], CGRect(x: x, y: 0, width: faders[0].idealWidth, height: faders[0].idealHeight)); x += faders[0].idealWidth + topSpacing
        show(meters, pair == 0)
        if pair == 0 { top.place(meters, CGRect(x: x, y: 0, width: 40, height: meters.idealHeight(compact))) }
        x += middleW + topSpacing
        top.place(faders[1], CGRect(x: x, y: 0, width: faders[1].idealWidth, height: faders[1].idealHeight)); x += faders[1].idealWidth + topSpacing
        grid(1)
        let topX = top.frame.minX
        if !compact {
            for side in 0..<2 {
                let w = trims[side].idealWidth, gx = side == 0 ? 0 : tw - gridW(1)
                inner.place(trims[side], CGRect(x: topX + gx + ((gridW(side) - w) / 2).rounded(), y: y + th - tr, width: w, height: tr))
            }
        } else if pair >= 1 {
            // C and D: one above the other between their faders (that pair has no meters).
            let mx = topX + gridW(0) + faders[0].idealWidth + 2 * topSpacing
            for side in 0..<2 {
                let w = trims[side].idealWidth
                inner.place(trims[side], CGRect(x: mx + ((middleW - w) / 2).rounded(), y: y + CGFloat(side) * (th - tr), width: w, height: tr))
            }
        }
        y += th

        // crossfader (A/B pair only)
        let showX = pair == 0
        for v in [xA, xB, xfader, xReadout] as [NSView] { show(v, showX) }
        if showX {
            y += gap
            let a = xA.ideal, b = xB.ideal
            let len: CGFloat = dense ? W - 8 - 2 * trims[0].idealWidth - a.width - b.width - 24 : compact ? 130 : 190
            let rowW = a.width + 6 + len + 6 + b.width
            // 4 decks: A's and B's TRIM at the two ends of this row, under their knobs.
            let rowH = compact ? tr : 20, xy = y + ((rowH - 20) / 2).rounded()
            if compact {
                for side in 0..<2 {
                    let w = trims[side].idealWidth
                    let end = (bounds.width / 2 - 4).rounded(.down)
                    inner.place(trims[side], CGRect(x: side == 0 ? (W / 2 - end).rounded() : (W / 2 + end).rounded() - w, y: y, width: w, height: tr))
                }
            }
            var cx = ((W - rowW) / 2).rounded()
            xA.place(in: CGRect(x: cx, y: xy + ((20 - a.height) / 2).rounded(), width: a.width, height: a.height)); cx += a.width + 6
            inner.place(xfader, CGRect(x: cx, y: xy, width: len, height: 20)); cx += len + 6
            xB.place(in: CGRect(x: cx, y: xy + ((20 - b.height) / 2).rounded(), width: b.width, height: b.height))
            // the readout overlays the row's top, 9 pt up
            let rw = PKFont.liveWidth("\(performDeckLetter(0)) 100%", LiveFont.mono(8.5)), rh = LiveFont.textHeight(8.5)
            inner.place(xReadout, CGRect(x: ((W - rw) / 2).rounded() - 2, y: xy - 9 - 2, width: rw + 4, height: rh))
            y += rowH
        }

        if dense { return finish(y + layDense(y: y, gap: gap, W: W) + padV, IW) }
        // master / phones / cue mix / phones mode
        let out = showOutput
        for v in outKnobs as [NSView] { show(v, out) }
        for v in [modeTitle, mode] as [NSView] { show(v, out && phonesMode) }
        attachFidelity(out && !isHidden)
        if out {
            if !outKnobs.isEmpty || phonesMode { y += gap }
            let ow = outputW
            var ox = ((W - ow) / 2).rounded()
            var oh: CGFloat = 0
            for k in outKnobs {
                inner.place(k, CGRect(x: ox, y: y, width: k.idealWidth, height: k.idealHeight))
                ox += k.idealWidth + 4
                oh = max(oh, k.idealHeight)
            }
            if phonesMode {
            let mt = modeTitle.ideal
            let colW = max(mt.width, mode.idealWidth)
            modeTitle.place(in: CGRect(x: ox + ((colW - mt.width) / 2).rounded(), y: y, width: mt.width, height: mt.height))
            inner.place(mode, CGRect(x: ox + ((colW - mode.idealWidth) / 2).rounded(), y: y + mt.height + 3, width: mode.idealWidth, height: mode.idealHeight))
            oh = max(oh, mt.height + 3 + mode.idealHeight)
            }
            y += oh
            if let f = fidelity {
                if f.compact != (compact || pair == 1) { f.compact = compact || pair == 1 }
                y += gap
                let fs = f.fit
                inner.place(f, CGRect(x: ((IW - fs.width) / 2).rounded(), y: y, width: fs.width, height: fs.height))
                y += fs.height
            }
        }
        return finish(y + padV, IW)
    }

    /// Six decks: what the second and the third mixer have under their channels; its height.
    private func layDense(y y0: CGFloat, gap: CGFloat, W: CGFloat) -> CGFloat {
        var y = y0
        for v in outKnobs as [NSView] { show(v, pair == 1) }
        for v in [modeTitle, mode] as [NSView] { show(v, pair == 2 && phonesMode) }
        attachFidelity(pair == 2 && !isHidden)
        if pair == 1 {
            y += gap
            let ow = outKnobs.reduce(0) { $0 + $1.idealWidth } + CGFloat(outKnobs.count - 1) * 6
            var x = ((W - ow) / 2).rounded(), h: CGFloat = 0
            for k in outKnobs {
                inner.place(k, CGRect(x: x, y: y, width: k.idealWidth, height: k.idealHeight))
                x += k.idealWidth + 6; h = max(h, k.idealHeight)
            }
            y += h
        } else if pair == 2 {
            y += gap
            let t = modeTitle.ideal, h = mode.idealHeight
            let x = ((W - t.width - 8 - mode.idealWidth) / 2).rounded()
            modeTitle.place(in: CGRect(x: x, y: y + ((h - t.height) / 2).rounded(), width: t.width, height: t.height))
            inner.place(mode, CGRect(x: x + t.width + 8, y: y, width: mode.idealWidth, height: h))
            y += h
            if let f = fidelity {
                if !f.compact { f.compact = true }
                y += gap
                let fs = f.fit
                inner.place(f, CGRect(x: ((W - fs.width) / 2).rounded(), y: y, width: fs.width, height: fs.height))
                y += fs.height
            }
        }
        return y - y0
    }

    private func finish(_ y: CGFloat, _ IW: CGFloat) -> CGFloat {
        let iy = max(((bounds.height - y) / 2).rounded(), 0)
        // content wider than the column overflows both sides, centred, like the SwiftUI frame did
        place(inner, CGRect(x: ((bounds.width - IW) / 2).rounded(), y: iy, width: IW, height: y))
        return y
    }
}

/// A container that never takes the mouse itself, only its children do: the row of channels reaches over the TRIM knobs
/// (they sit in the free space there). The window then took the empty row for the view pressed, and TRIM heard of a drag only
/// while the pointer was still over it: it turned a little and stopped.
@MainActor final class PKThrough: PKView {
    override func hitTest(_ point: NSPoint) -> NSView? { let v = super.hitTest(point); return v === self ? nil : v }
}

/// One knob with its label above (PerformKnob): label (labelStyle 9, tracking 1), dial, value readout.
@MainActor final class PKKnobCell: PKView {
    let knob = PerformKnobView()
    private let title: PKLabel
    private let labelText: String
    private let get: () -> Double, set: (Double) -> Void
    private let def: Double
    private let color: NSColor
    private let format: (Double) -> String
    let knobMetrics: Bool
    /// Label and readout beside the dial instead of above and below.
    var beside = false { didSet { if beside != oldValue { knob.beside = beside; needsLayout = true } } }
    var size: CGFloat = 30 { didSet { if size != oldValue { configureKnob(); needsLayout = true } } }

    init(label: String, get: @escaping () -> Double, set: @escaping (Double) -> Void, def: Double, color: NSColor, help: String,
         format: @escaping (Double) -> String, knobMetrics: Bool = false, titleColor: NSColor = PKColor.muted, extra: (() -> Double)? = nil) {
        labelText = label; self.get = get; self.set = set; self.def = def; self.color = color; self.format = format; self.knobMetrics = knobMetrics
        title = PKLabel(label.uppercased(), font: PKFont.label(9), color: titleColor, kern: 1)
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        if let extra { knob.extra = extra }
        addSubview(title)
        addSubview(knob)
        toolTip = help
        knob.toolTip = help
        knob.textDY = knobMetrics ? PerformKnobView.knobTextDY : 0
        configureKnob()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// A click on the knob's name (FILTER: its sound).
    var onTitle: ((NSView) -> Void)? { didSet { window?.invalidateCursorRects(for: self) } }
    override func resetCursorRects() { if onTitle != nil { addCursorRect(title.frame, cursor: .pointingHand) } }
    override func mouseDown(with e: NSEvent) {
        guard let onTitle, title.frame.insetBy(dx: -4, dy: -3).contains(convert(e.locationInWindow, from: nil)) else { return super.mouseDown(with: e) }
        onTitle(title)
    }

    /// HI, MID, LOW: right-click chooses what all the way down does.
    var eqMenu = false
    override func menu(for event: NSEvent) -> NSMenu? {
        guard eqMenu else { return super.menu(for: event) }
        let m = AudioOutputModel.shared, menu = NSMenu()
        for (on, title) in [(false, AudioOutS.eqMode), (true, AudioOutS.isolatorMode)] {
            let i = PKMenuItem(title) { m.eqIsolator = on }
            i.state = m.eqIsolator == on ? .on : .off
            menu.addItem(i)
        }
        return menu
    }

    private func configureKnob() {
        knob.configure(label: labelText, get: get, set: set, defaultValue: def, size: size, color: color, format: format)
    }

    /// Measured once per size (the readout's default text doesn't change).
    private var knobWCache: (CGFloat, CGFloat)?
    private var knobW: CGFloat {
        if let c = knobWCache, c.0 == size { return c.1 }
        let w = PerformKnobView.width(size: size, format: format, defaultValue: def)
        knobWCache = (size, w)
        return w
    }
    private var knobH: CGFloat { size + 3 + (knobMetrics ? PerformKnobView.knobTextH : PerformKnobView.textH) }
    private var besideW: CGFloat { max(46, title.ideal.width) }   // "−12.1 dB"
    var idealWidth: CGFloat { beside ? size + 4 + besideW : max(labelText.isEmpty ? 0 : title.ideal.width, knobW) }
    var idealHeight: CGFloat { beside ? size : (labelText.isEmpty ? 0 : title.ideal.height + 3) + knobH }

    override func layout() {
        super.layout()
        if beside {
            title.place(in: CGRect(x: size + 4, y: -1, width: title.ideal.width, height: title.ideal.height))
            place(knob, bounds)
            return
        }
        var y: CGFloat = 0
        if !labelText.isEmpty {
            let t = title.ideal
            title.place(in: CGRect(x: ((bounds.width - t.width) / 2).rounded(), y: 0, width: t.width, height: t.height))
            y = t.height + 3
        }
        place(knob, CGRect(x: ((bounds.width - knobW) / 2).rounded(), y: y, width: knobW, height: knobH))
    }
}

/// A channel: deck letter, volume fader, its value (PerformMixerPanel.fader).
@MainActor final class PKChannelFader: PKView {
    let d: Int
    private let letter: PKLabel
    private let fader = PerformLiveFaderView(frame: .zero)
    private let readout = PerformLiveLabel(font: PKFont.mono(9), align: .center)
    var length: CGFloat = 112 { didSet { if length != oldValue { needsLayout = true } } }

    init(d: Int, model m: PerformModel) {
        self.d = d
        letter = PKLabel(performDeckLetter(d), font: PKFont.display(10), color: PKColor.deck(d))
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        fader.get = { m.decks.knobs(d).peek(.volume) }
        fader.set = { m.setVolume(d, $0) }
        fader.defaultValue = 0.8
        fader.reset = .lowersOnly
        fader.color = PKColor.deck(d)
        fader.hardware = { CtlPickups.shared.hardware("deck.volume", d) }
        fader.toolTip = PerfS.volumeHelp(d)
        readout.model = m
        readout.provider = { m in ("\(Int((m.decks.knobs(d).peek(.volume) * 100).rounded()))", NSTokens.muted) }
        for v in [letter, fader, readout] as [NSView] { addSubview(v) }
    }
    required init?(coder: NSCoder) { fatalError() }

    private static var rwCache: CGFloat?
    private var rw: CGFloat { if let w = Self.rwCache { return w }; let w = PKFont.liveWidth("100", PKFont.mono(9)); Self.rwCache = w; return w }
    var idealWidth: CGFloat { max(26, letter.ideal.width, rw) }
    var idealHeight: CGFloat { letter.ideal.height + 3 + length + 3 + LiveFont.textHeight(9) }

    override func layout() {
        super.layout()
        let W = bounds.width
        let l = letter.ideal
        letter.place(in: CGRect(x: ((W - l.width) / 2).rounded(), y: 0, width: l.width, height: l.height))
        var y = l.height + 3
        place(fader, CGRect(x: ((W - 26) / 2).rounded(), y: y, width: 26, height: length))
        y += length + 3
        place(readout, CGRect(x: ((W - rw) / 2).rounded() - 2, y: y - 2, width: rw + 4, height: LiveFont.textHeight(9)))
    }
}

/// Master and cue meters with MIX / CUE under them.
@MainActor final class PKMeters: PKView {
    weak var model: PerformModel? { didSet { master.model = model; cue.model = model } }
    private let master = PerformLevelMeterView(frame: .zero)
    private let cue = PerformLevelMeterView(frame: .zero)
    private let mix = PKLabel(PerfS.mixShort, font: PKFont.label(7.5), color: PKColor.faint)
    private let cueL = PKLabel(PerfS.cueShort, font: PKFont.label(7.5), color: PKColor.faint)
    private var compact = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        layerContentsRedrawPolicy = .never
        cue.cue = true
        master.toolTip = PerfS.masterMeterHelp
        cue.toolTip = PerfS.cueMeterHelp
        mix.toolTip = PerfS.masterMeterHelp
        cueL.toolTip = PerfS.cueMeterHelp
        for v in [master, cue, mix, cueL] as [NSView] { addSubview(v) }
    }
    required init?(coder: NSCoder) { fatalError() }

    func idealHeight(_ compact: Bool) -> CGFloat {
        self.compact = compact
        return 2 + (compact ? 80 : 128) + 3 + mix.ideal.height
    }

    override func layout() {
        super.layout()
        let mh: CGFloat = compact ? 80 : 128
        place(master, CGRect(x: 5.5, y: 2, width: 9, height: mh))
        place(cue, CGRect(x: 20 + 5.5, y: 2, width: 9, height: mh))
        let a = mix.ideal, b = cueL.ideal
        mix.place(in: CGRect(x: ((20 - a.width) / 2).rounded(), y: 2 + mh + 3, width: a.width, height: a.height))
        cueL.place(in: CGRect(x: 20 + ((20 - b.width) / 2).rounded(), y: 2 + mh + 3, width: b.width, height: b.height))
    }
}

