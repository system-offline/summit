import AppKit
import PerformEngine
import SummitUI

// [ctlview] Perform's two views. FULL shows everything; the controller view shows only what the connected DDJ-FLX10,
// XDJ-AZ or DDJ-FLX4 has a control for, under the unit's own names. One layout driven by one table (`CtlLayout.all`).
// Switching changes what is shown, never what is heard: anything hidden that still sounds is named in one line above the
// browser with a button to turn it off (`CtlView.stillOn`), and a deck key the unit lacks stays while it is on.

struct CtlLayout: Equatable, Sendable {
    /// One position of the unit's BEAT FX selector: the name printed there and the effect Summit plays for it.
    struct Pick: Equatable, Sendable { let name: String, kind: String; var bands = 7; var param: Double? }
    enum DeckKey: Sendable { case slip, quantize, keylock, grid }
    enum Out: Int, CaseIterable, Sendable { case master, phones, cueMix, mode }

    let id: String, name: String, short: String
    /// Part of the MIDI port's name.
    let port: String
    /// Decks the unit can play, as choices.
    let decks: [Int]
    /// Beat FX units on screen and what they are called; none: the unit's effects are its own.
    let fxNames: [String]
    let picks: [Pick]
    /// The unit has a channel switch for the effect that Summit follows (else the unit's name says the channel).
    let fxChannels: Bool
    /// PART buttons of the effect section (bits, letter).
    let fxParts: [Int]
    let tapTempo: Bool
    let colors: [String]
    /// Its color knobs stand in the mixer where FULL has FILTER.
    let colorKnobs: Bool
    let missing: Set<DeckKey>
    let outs: Set<Out>
    /// The unit's pad modes, in the order of its buttons (the SHIFT ones after).
    var padModes: [PadMode] = [.hotCue, .padFX1, .beatJump, .sampler, .stems, .padFX2, .beatLoop, .keyShift]
    /// Sampler controls besides the pads.
    enum SamplerKey: Sendable { case bank, level, cue }
    var sampler: Set<SamplerKey> = []
    /// What its TEMPO RANGE button steps through (`xdjaz_map.rs` TEMPO_RANGES).
    var ranges: [Double] = [6, 10, 16, 100]

    static let all: [CtlLayout] = [flx10, xdjaz, flx4]
    static let flx10 = CtlLayout(
        id: "flx10", name: "DDJ-FLX10", short: "FLX10", port: "FLX10", decks: [2, 4], fxNames: ["BEAT FX"],
        picks: [Pick(name: "LOW CUT ECHO", kind: "echo", bands: 6), Pick(name: "ECHO", kind: "echo"), Pick(name: "MT DELAY", kind: "ping_pong"),
                Pick(name: "SPIRAL", kind: "spiral"), Pick(name: "REVERB", kind: "reverb"), Pick(name: "TRANS", kind: "trans"),
                Pick(name: "ENIGMA JET", kind: "endless_phaser"), Pick(name: "FLANGER", kind: "flanger"), Pick(name: "PHASER", kind: "phaser"),
                Pick(name: "STRETCH", kind: "vinyl_brake"), Pick(name: "SLIP ROLL", kind: "roll"), Pick(name: "ROLL", kind: "roll"),
                Pick(name: "MOBIUS SAW", kind: "mobius", param: 0.8), Pick(name: "MOBIUS TRI", kind: "mobius", param: 0.2)],
        fxChannels: true, fxParts: [1, 2, 12], tapTempo: true,
        colors: ["space", "dub_echo", "crush", "pitch", "noise", "filter"], colorKnobs: true, missing: [.grid], outs: [], sampler: [.bank, .level, .cue])
    static let xdjaz = CtlLayout(
        id: "xdjaz", name: "XDJ-AZ", short: "XDJ-AZ", port: "XDJ-AZ", decks: [2, 4], fxNames: [], picks: [], fxChannels: false, fxParts: [],
        tapTempo: false, colors: [], colorKnobs: false, missing: [.grid], outs: [],
        padModes: [.hotCue, .beatLoop, .padFX1, .padFX2, .beatJump, .stems, .keyShift, .sampler])
    static let flx4 = CtlLayout(
        id: "flx4", name: "DDJ-FLX4", short: "FLX4", port: "FLX4", decks: [2], fxNames: ["CH 1", "CH 2"],
        // The engine's order for its one SELECT button (runner.rs FX_CYCLE).
        picks: ["echo", "reverb", "ping_pong", "delay", "spiral", "trans", "roll", "flanger", "phaser", "filter", "vinyl_brake", "mobius"]
            .map { Pick(name: "", kind: $0) },
        fxChannels: false, fxParts: [], tapTempo: true, colors: ["filter"], colorKnobs: false, missing: [.slip, .quantize, .keylock, .grid],
        outs: [.master, .phones, .cueMix])

    static func of(port: String) -> CtlLayout? { all.first { port.uppercased().contains($0.port) } }
    func pick(_ s: FXUnitState) -> Pick? {
        let k = picks.filter { $0.kind == s.kind }
        return k.first { $0.bands == s.bands && $0.param.map { ($0 > 0.5) == (s.param > 0.5) } ?? true } ?? k.first { $0.bands == 7 }
    }
}

@MainActor @Observable final class CtlView {
    static let shared = CtlView()
    static let onKey = "perform.ctlview", unitKey = "perform.ctlview.unit", hintKey = "perform.ctlview.hint"

    /// The controller view is on (off: FULL).
    private(set) var on: Bool = FastPrefs.read(CtlView.onKey) ?? false
    /// The unit it shows while none is connected (the last one, or the one picked in the menu).
    private(set) var chosen: String = FastPrefs.read(CtlView.unitKey) ?? CtlLayout.flx10.id
    /// The line that offers the view was answered or closed.
    private(set) var hinted: Bool = FastPrefs.read(CtlView.hintKey) ?? false
    @ObservationIgnored private var fitted: String?
    /// What the mixer and each deck follow: a switch reaches them one after the other, a frame apart (all in one took several).
    private(set) var forMixer: CtlLayout?
    let forDeck = (0..<PerformModel.maxDecks).map { _ in Step() }
    @Observable final class Step { fileprivate(set) var table: CtlLayout? }
    @ObservationIgnored private var steps: [() -> Void] = []
    @ObservationIgnored private var stepper: Timer?
    @ObservationIgnored private var sent: CtlLayout?
    private func spread() {
        let t = now
        guard t != sent else { return }
        sent = t
        steps = [{ self.forMixer = t }] + forDeck.map { s in { s.table = t } }
        guard RowStage.live else { while !steps.isEmpty { steps.removeFirst()() }; return }
        guard stepper == nil else { return }
        let timer = Timer(timeInterval: 1.0 / 110, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if !self.steps.isEmpty { self.steps.removeFirst()() }
                if self.steps.isEmpty { self.stepper?.invalidate(); self.stepper = nil }
            }
        }
        stepper = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    func reload() {
        on = FastPrefs.read(Self.onKey) ?? false; chosen = FastPrefs.read(Self.unitKey) ?? CtlLayout.flx10.id
        hinted = FastPrefs.read(Self.hintKey) ?? false; fitted = nil
        spread()
    }

    /// Tests and snapshots: a port name as if that unit were plugged in.
    var pretend: String?
    /// Tests and pictures: the XDJ-AZ mixes.
    var pretendMixer = false
    var port: String? { let m = PerformModel.shared.midi; return pretend ?? (m.connected ? m.port : nil) }
    /// The unit that is plugged in now.
    var connected: CtlLayout? {
        let m = PerformModel.shared
        let port = self.port.flatMap(CtlLayout.of(port:))
        if m.az?.live == true, port == nil || chosen == CtlLayout.xdjaz.id { return .xdjaz }
        return port
    }
    var layout: CtlLayout { connected ?? CtlLayout.all.first { $0.id == chosen } ?? .flx10 }
    /// The table the screen follows; nil: FULL.
    var now: CtlLayout? { on ? layout : nil }
    /// The music goes through the XDJ-AZ's own mixer: Summit's isn't in the way of the sound.
    var mixerIsOwn: Bool { on && layout.id == CtlLayout.xdjaz.id && (pretendMixer || PerformModel.shared.az.map { $0.live && $0.audio } == true) }

    func set(_ v: Bool) {
        if v { hint() }
        guard v != on else { return }
        on = v
        FastPrefs.store.set(v, forKey: Self.onKey)
        fitted = nil
        fit()
        spread()
    }
    func choose(_ id: String) {
        if id != chosen { chosen = id; FastPrefs.store.set(id, forKey: Self.unitKey) }
        set(true)
        fit()
    }
    func hint() { if !hinted { hinted = true; FastPrefs.store.set(true, forKey: Self.hintKey) } }

    /// Once per unit: no more decks than it has. Decks that play stay (never cut, never refused aloud).
    func fit() {
        spread()
        guard let l = now, fitted != l.id else { return }
        fitted = l.id
        if connected != nil, l.id != chosen { chosen = l.id; FastPrefs.store.set(l.id, forKey: Self.unitKey) }
        let m = PerformModel.shared, most = l.decks.last ?? 2
        guard m.deckCount > most, !(most..<PerformModel.maxDecks).contains(where: { m.decks[$0].playing }) else { return }
        m.setDeckCount(most)
    }

    /// What the view hides but is still heard: its name and how to turn it off.
    var stillOn: [(String, () -> Void)] {
        guard let l = now else { return [] }
        let fx = PerformFXModel.shared, m = PerformModel.shared, n = m.deckCount
        var out: [(String, () -> Void)] = []
        for u in 0..<2 where u >= l.fxNames.count && fx.unit(u).on {
            out.append(("\(PerformFXS.unitName(u)) \(PerformFXS.name(fx.unit(u).kind))", { fx.setOn(u, false) }))
        }
        let c = fx.state.colour
        if !l.colors.contains(c.kind) || !l.colorKnobs, c.kind != "off", c.active.contains(true) {
            out.append(("\(PerformFXS.colourFX) \(PerformFXS.colourName(c.kind))", { for d in c.value.indices { fx.colour(d, 0.5) } }))
        }
        if l.colorKnobs || l.colors.isEmpty {   // its knob is the color effect's, or its own mixer's
            for d in 0..<n where m.decks.knobs(d).filterOn { out.append(("\(PerfS.filter) \(performDeckLetter(d))", { m.setFilter(d, 0.5) })) }
        }
        if !l.tapTempo, fx.tempo > 0, fx.state.units.contains(where: { $0.on }) { out.append((CtlViewS.tapped, { fx.autoTempo() })) }
        for d in n..<PerformModel.maxDecks where m.decks[d].playing { out.append((CtlViewS.deck(performDeckLetter(d)), { m.togglePlay(d) })) }
        return out
    }
    /// A deck key the unit lacks: shown while it does something.
    func hides(_ d: Int, _ k: CtlLayout.DeckKey, active: Bool) -> Bool { !active && forDeck[d].table?.missing.contains(k) == true }
}

@MainActor enum CtlViewS {
    static var full: String { L("perform.view.full", en: "Full") }
    static var help: String { L("perform.view.h", en: "Two views: only what your controller can reach, under its own names, or everything Summit has. Switching never changes the sound.") }
    static var pick: String { L("perform.view.pick", en: "Which controller. The one that is plugged in is picked by itself.") }
    static func plugged(_ n: String) -> String { L("perform.view.plugged", en: "{n} (connected)", ["n": n]) }
    static func suggest(_ n: String, _ s: String) -> String { L("perform.view.suggest", en: "{n} is connected. The {s} view shows just what it can control.", ["n": n, "s": s]) }
    static func show(_ s: String) -> String { L("perform.view.show", en: "Show {s} view", ["s": s]) }
    static var closeSuggest: String { L("perform.view.close", en: "Close. The switch stays at the top.") }
    static func still(_ l: [String]) -> String { L("perform.view.still", en: "Still on, not on your controller: {l}", ["l": l.joined(separator: ", ")]) }
    static var off: String { L("perform.view.off", en: "Turn off") }
    static var tapped: String { L("perform.view.tapped", en: "tapped effect tempo") }
    static func deck(_ d: String) -> String { L("perform.view.deck", en: "deck {d}", ["d": d]) }
    static var inst: String { L("perform.view.inst", en: "Inst") }
    static var colorKnob: String { L("perform.view.color", en: "Color") }
}

/// FLX10 | FULL, with the choice of unit behind the arrow.
@MainActor final class PKViewSwitch: PKView {
    private let seg = PKSegmented(["", ""], compact: true)
    private let arrow: PKIconButton
    private var obs: PKObservation?

    init() {
        arrow = PKIconButton("chevron.down", size: 9, help: CtlViewS.pick) { }
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        seg.toolTip = CtlViewS.help
        seg.setAccessibilityLabel(CtlViewS.help)
        seg.onPick = { k in CtlView.shared.set(k == 0) }
        seg.uiAnchor("perform.view"); arrow.uiAnchor("perform.view.unit")
        arrow.action = { [weak self] in
            guard let self else { return }
            self.menuNow().popUp(positioning: nil, at: CGPoint(x: 0, y: self.arrow.bounds.maxY + 4), in: self.arrow)
        }
        addSubview(seg); addSubview(arrow)
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }
    func menuNow() -> NSMenu {
        let v = CtlView.shared, menu = NSMenu(), c = v.connected
        menu.autoenablesItems = false
        for l in CtlLayout.all {
            let i = PKMenuItem(l == c ? CtlViewS.plugged(l.name) : l.name, enabled: c == nil || l == c) { CtlView.shared.choose(l.id) }
            i.state = v.layout == l ? .on : .off
            menu.addItem(i)
        }
        return menu
    }
    private func refresh() {
        let v = CtlView.shared, o = [v.layout.short, CtlViewS.full]
        if seg.options != o { seg.options = o; superview?.needsLayout = true; needsLayout = true }
        seg.selected = v.on ? 0 : 1
    }
    var idealWidth: CGFloat { seg.idealWidth + 2 + arrow.ideal.width }
    var idealHeight: CGFloat { max(seg.idealHeight, arrow.ideal.height) }
    override func layout() {
        super.layout()
        let H = bounds.height, a = arrow.ideal
        place(seg, CGRect(x: 0, y: ((H - seg.idealHeight) / 2).rounded(), width: seg.idealWidth, height: seg.idealHeight))
        place(arrow, CGRect(x: seg.idealWidth + 2, y: ((H - a.height) / 2).rounded(), width: a.width, height: a.height))
    }
}

/// One quiet line above the browser: what the view hides but still sounds, else what a newly connected controller offers.
@MainActor final class PKUnitNotice: PKView {
    static let height: CGFloat = 30
    private enum Say: Equatable { case still([String]), view(CtlLayout), jog(String) }
    private let text = PKLabel("", font: PKFont.body(12), color: PKColor.text)
    private let act: PKFlatButton, close: PKFlatButton
    private let line = PKHairline()
    private var obs: PKObservation?
    private let model: PerformModel, state: PKScreenState
    private var say: Say?
    var onChange: (() -> Void)?
    var shown: Bool { say != nil }

    init(model: PerformModel, state: PKScreenState) {
        self.model = model; self.state = state
        act = PKFlatButton(CtlUnitS.setNow, kind: .outline) { }
        close = PKFlatButton("", icon: "xmark", kind: .ghost) { }
        super.init(frame: .zero)
        layer?.backgroundColor = PKColor.bg.cgColor
        text.truncates = true
        act.uiAnchor("perform.unit.act"); close.uiAnchor("perform.unit.close")
        act.action = { [weak self] in self?.pressed() }
        close.action = { [weak self] in
            switch self?.say {
            case .view: CtlView.shared.hint()
            case .jog(let p): CtlUnits.shared.change(p) { $0.jogAsked = true }
            default: break
            }
        }
        for v in [text, act, close, line] as [NSView] { addSubview(v) }
        isHidden = true
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func pressed() {
        switch say {
        case .still: for (_, off) in CtlView.shared.stillOn { off() }
        case .view: CtlView.shared.set(true)
        case .jog(let p): JogTurnView.open(p, state: state, from: act, below: false)
        case nil: break
        }
    }
    private func next() -> Say? {
        let v = CtlView.shared, still = v.stillOn.map(\.0)
        if !still.isEmpty { return .still(still) }
        if !v.on, !v.hinted, let c = v.connected { return .view(c) }
        let p = v.port ?? "", u = CtlUnits.shared.of(p)
        return CtlUnits.wantsJog(p) && u.jogTicks == nil && u.jogAsked != true ? .jog(p) : nil
    }
    private func refresh() {
        let n = next()
        guard n != say else { return }
        let was = shown
        say = n
        switch n {
        case .still(let l): text.set(CtlViewS.still(l), color: PKColor.hi); act.title = CtlViewS.off
        case .view(let c): text.set(CtlViewS.suggest(c.name, c.short), color: PKColor.text); act.title = CtlViewS.show(c.short); close.help = CtlViewS.closeSuggest
        case .jog(let p): text.set(CtlUnitS.offer(p), color: PKColor.text); act.title = CtlUnitS.setNow; close.help = CtlUnitS.close
        case nil: break
        }
        if case .still = n { close.isHidden = true } else { close.isHidden = false }
        needsLayout = true
        if was != shown { isHidden = !shown; onChange?() }
    }
    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height
        place(line, CGRect(x: 0, y: 0, width: W, height: PKHairline.px(self)))
        let bh = act.idealHeight, by = ((H - bh) / 2).rounded(), cw = close.idealWidth, aw = act.idealWidth
        place(close, CGRect(x: W - Tokens.s3 - cw, y: by, width: cw, height: bh))
        // The button right behind the words, so the line reads as one.
        let tw = min(text.ideal.width, max(0, W - Tokens.s4 - 2 * Tokens.s3 - cw - aw - Tokens.s3))
        text.place(in: CGRect(x: Tokens.s4, y: 0, width: tw, height: H))
        place(act, CGRect(x: Tokens.s4 + tw + Tokens.s3, y: by, width: aw, height: bh))
    }
}
