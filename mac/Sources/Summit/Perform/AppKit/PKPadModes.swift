import AppKit
import PerformEngine
import SummitUI

// [ctlview] The eight pads of a deck as the unit has them now: its pad mode (HOT CUE, PAD FX, BEAT JUMP …) is followed
// from its own messages and can be looked at on screen too (the label at the left is a menu). Each pad says what it does
// and does it on a click; SHIFT is the second layer, as on the unit. FULL keeps its eight hot cues.

enum PadMode: String, CaseIterable, Sendable {
    case hotCue = "hot_cue", padFX1 = "pad_fx1", padFX2 = "pad_fx2", beatJump = "beat_jump", beatLoop = "beat_loop", sampler, stems, keyShift = "key_shift"
}

/// What the pads do, as in the engine (`rekordbox.rs` PAD_FX1 …, `xdjaz_map.rs` PAD_STEMS; `pads.table`, compared by a test).
enum PadTable {
    static let fx1: [(String, Double)] = [("echo", 0.25), ("echo", 0.5), ("echo", 0.75), ("echo", 1), ("roll", 0.125), ("roll", 0.25), ("roll", 0.5), ("roll", 1),
        ("trans", 0.125), ("trans", 0.25), ("flanger", 4), ("phaser", 4), ("spiral", 0.5), ("reverb", 4), ("vinyl_brake", 1), ("helix", 0.5)]
    static let fx2: [(String, Double)] = [("roll", 0.0625), ("roll", 0.125), ("roll", 0.25), ("roll", 0.5), ("roll", 1), ("roll", 2), ("roll", 4), ("triplet_roll", 1.0 / 3),
        ("mobius", 16), ("trans", 0.125), ("trans", 0.25), ("trans", 0.5), ("trans", 1), ("filter", 4), ("noise", 4), ("ping_pong", 0.5)]
    static let jump: [Double] = [-1, 1, -2, 2, -4, 4, -8, 8]
    static let loop: [Double] = [0.25, 0.5, 1, 2, 4, 8, 16, 32]
    static let key: [Double] = [1, 2, 3, 4, -1, -2, -3, -4]
    /// DDJ-FLX10, DDJ-FLX4: pads 5–8 of the stems (KEYBOARD) mode, an effect on one stem.
    static let stemFX: [(String, Double, StemKind)] = [("echo", 0.5, .vocals), ("roll", 0.25, .drums), ("reverb", 4, .vocals), ("trans", 0.125, .drums)]
    /// XDJ-AZ: the stem of each pad; pad 4 = SOLO, pad 5 = all back.
    static let azStems: [StemKind?] = [.vocals, .inst, .drums, nil, nil, .bass, nil, nil]
    static let azSolo = 3, azAll = 4
}

@MainActor @Observable final class CtlPads {
    static let shared = CtlPads()
    private(set) var mode = [PadMode](repeating: .hotCue, count: PerformModel.maxDecks)
    /// XDJ-AZ: its stems pads solo instead of mute (on-screen clicks only; the unit keeps its own).
    var azSolo = Set<Int>()
    /// The sampler strip was closed by hand while the pads are on the sampler.
    private var closed = false
    @ObservationIgnored private var azWas: [String] = []

    /// `d` in range or ignored; an unknown mode (the XDJ-AZ's KEYBOARD, which plays nothing here) shows the hot cues.
    func set(_ d: Int, _ m: PadMode) {
        guard mode.indices.contains(d) else { return }
        if m == .sampler { closed = false }
        if mode[d] != m { mode[d] = m }
    }
    func follow(az: [String]) {
        guard az != azWas else { return }
        for (d, s) in az.enumerated() where !azWas.indices.contains(d) || azWas[d] != s {
            // Its PAD FX button is one mode with two pages: the page looked at stays.
            if s == "pad_fx" { if mode.indices.contains(d), mode[d] != .padFX2 { set(d, .padFX1) } } else { set(d, PadMode(rawValue: s) ?? .hotCue) }
        }
        azWas = az
    }
    func reset() { mode = mode.map { _ in .hotCue }; azSolo = []; closed = false; azWas = [] }

    private var onPads: Bool { (0..<PerformModel.shared.deckCount).contains { CtlView.shared.forDeck[$0].table != nil && mode[$0] == .sampler } }
    /// The sampler strip: opened by hand, or the unit's pads play it.
    var strip: Bool { PKPrefs.shared.sampler || (onPads && !closed) }
    func toggleStrip() { let on = strip; closed = on; PKPrefs.shared.sampler = !on }
}

@MainActor enum PadS {
    static func name(_ m: PadMode) -> String {
        switch m {
        case .hotCue: return L("perform.pads.hotCue", en: "HOT CUE")
        case .padFX1: return L("perform.pads.fx1", en: "PAD FX1")
        case .padFX2: return L("perform.pads.fx2", en: "PAD FX2")
        case .beatJump: return L("perform.pads.jump", en: "BEAT JUMP")
        case .beatLoop: return L("perform.pads.loop", en: "BEAT LOOP")
        case .sampler: return L("perform.pads.sampler", en: "SAMPLER")
        case .stems: return L("perform.pads.stems", en: "STEMS")
        case .keyShift: return L("perform.pads.key", en: "KEY SHIFT")
        }
    }
    /// The button that chooses it on the unit, where its name isn't the mode's.
    static func button(_ m: PadMode, _ l: CtlLayout) -> String? {
        guard l.id != CtlLayout.xdjaz.id else { return nil }
        switch m {
        case .stems: return "KEYBOARD (SHIFT + HOT CUE)"
        case .padFX2: return "SHIFT + PAD FX"
        case .beatLoop: return "SHIFT + BEAT JUMP"
        case .keyShift: return "SHIFT + SAMPLER"
        case .padFX1: return "PAD FX"
        default: return nil
        }
    }
    static func menu(_ m: PadMode, _ l: CtlLayout) -> String { button(m, l).map { L("perform.pads.item", en: "{m}: {b}", ["m": name(m), "b": $0]) } ?? name(m) }
    static func help(_ l: CtlLayout) -> String { L("perform.pads.h", en: "What the pads do. Follows the pad mode on your {n}; choosing here changes only the screen.", ["n": l.name]) }
    static func jump(_ b: Double) -> String { L("perform.pads.jumpH", en: "Jump {n} beats", ["n": (b > 0 ? "+" : "−") + beats(abs(b))]) }
    static func loop(_ b: Double) -> String { L("perform.pads.loopH", en: "Loop {n} beats; again to leave it", ["n": beats(b)]) }
    static func key(_ s: Double) -> String { L("perform.pads.keyH", en: "Key {n} semitones; again to put it back", ["n": signed(s)]) }
    static func fx(_ k: String, _ b: Double, _ stem: StemKind? = nil) -> String {
        L("perform.pads.fxH", en: "Hold: {e} {b} beat on {w}", ["e": PerformFXS.name(k).capitalized, "b": beats(b), "w": stem.map { StemS.name($0).lowercased() } ?? L("perform.pads.deck", en: "this deck")])
    }
    static func shift(_ s: String) -> String { L("perform.pads.shift", en: "SHIFT: {s}", ["s": s]) }
    static var needStems: String { L("perform.pads.need", en: "Prepare the stems of this track first") }
    static var empty: String { L("perform.pads.empty", en: "Nothing on this pad. Drop a sound on it in the sampler.") }
    static var none: String { L("perform.pads.none", en: "This pad does nothing here") }
    static var solo: String { L("perform.pads.solo", en: "Stem pads solo instead of mute; again: mute") }
    static var stop: String { L("perform.pads.stop", en: "stop it") }
    static var clear: String { L("perform.pads.clear", en: "clear it") }

    static func signed(_ s: Double) -> String { (s > 0 ? "+" : "−") + String(Int(abs(s))) }
    static func beats(_ b: Double) -> String {
        switch b {
        case 0.0625: return "1/16"
        case 0.125: return "⅛"
        case 0.25: return "¼"
        case 0.5: return "½"
        case 0.75: return "¾"
        default: return abs(b - 1.0 / 3) < 1e-6 ? "⅓" : String(Int(b))
        }
    }
    static func short(_ k: String) -> String {
        switch k {
        case "vinyl_brake": return "BRAKE"
        case "triplet_roll": return "ROLL"
        case "ping_pong": return "PING"
        default: return k.uppercased()
        }
    }
}

/// What one pad does in a mode.
@MainActor struct PadJob {
    var text = "", help = PadS.none
    var color = PKColor.sign
    var reason: String?
    var lit = false
    /// Goes down (true) and, for held ones, up (false).
    var run: ((Bool) -> Void)?
    var held = false

    static func of(_ l: CtlLayout, _ mode: PadMode, _ d: Int, _ i: Int, shift: Bool, _ m: PerformModel, keyShift: Double) -> PadJob {
        let deck = m.decks[d], fx = PerformFXModel.shared
        func once(_ f: @escaping () -> Void) -> (Bool) -> Void { { if $0 { f() } } }
        func effect(_ k: String, _ b: Double, _ stem: StemKind?) -> PadJob {
            let s = fx.state.units.count > 2 ? fx.unit(2) : .off, part = stem.map { 1 << $0.rawValue } ?? 0
            return PadJob(text: "\(PadS.short(k)) \(PadS.beats(b))", help: PadS.fx(k, b, stem), color: stem.map { PKStemsRow.colors[$0.rawValue] } ?? PKColor.violet,
                          lit: s.on && s.channel == d && s.kind == k && abs(s.beats - b) < 1e-6 && s.part == part,
                          run: { m.padFX(d, k, b, part: part, down: $0) }, held: true)
        }
        func stem(_ k: StemKind, solo: Bool) -> PadJob {
            let s = PerformStemsModel.shared.deck[d]
            return PadJob(text: StemS.name(k).uppercased(), help: solo ? StemS.solo(k) : StemS.padHelp(k), color: PKStemsRow.colors[k.rawValue],
                          reason: s.ready ? nil : PadS.needStems, lit: s.ready && s.on.indices.contains(k.rawValue) && s.on[k.rawValue],
                          run: once { solo ? PerformStemsModel.shared.solo(d, k) : PerformStemsModel.shared.toggle(d, k) })
        }
        let none = PadJob()
        switch mode {
        case .hotCue: return none
        case .padFX1, .padFX2:
            let (k, b) = (mode == .padFX1 ? PadTable.fx1 : PadTable.fx2)[i + (shift ? 8 : 0)]
            return effect(k, b, nil)
        case .beatJump:
            let b = PadTable.jump[i]
            return PadJob(text: (b > 0 ? "+" : "−") + PadS.beats(abs(b)), help: PadS.jump(b), color: PKColor.cyan, reason: deck.bpm == nil ? PerfS.loopNoBPM : nil, run: once { m.padJump(d, b) })
        case .beatLoop:
            let b = PadTable.loop[i]
            return PadJob(text: PadS.beats(b), help: PadS.loop(b), color: PKColor.green, reason: deck.bpm == nil ? PerfS.loopNoBPM : nil, lit: deck.isLooping(b), run: once { m.loop(d, beats: b) })
        case .keyShift:
            let s = PadTable.key[i], on = abs(keyShift - s) < 1e-6
            return PadJob(text: PadS.signed(s), help: PadS.key(s), color: PKColor.violet, lit: on, run: once { m.padKey(d, on ? 0 : s) })
        case .sampler:
            let sm = SamplerModel.shared, slot = sm.bank * SamplerModel.perBank + (d % 2) * 8 + i
            guard let p = sm.pads[slot] else { return PadJob(text: "\(slot % SamplerModel.perBank + 1)", help: PadS.empty, color: PKColor.faint, reason: PadS.empty) }
            return PadJob(text: p.name, help: p.name, color: PKColor.green, run: { shift ? ($0 ? sm.stop(slot) : ()) : sm.press(slot, $0) }, held: !shift)
        case .stems where l.id == CtlLayout.xdjaz.id:
            let ready = PerformStemsModel.shared.deck[d].ready ? nil : PadS.needStems, solo = CtlPads.shared.azSolo.contains(d)
            if let k = PadTable.azStems[i] { return stem(k, solo: solo || shift) }
            if i == PadTable.azSolo { return PadJob(text: "SOLO", help: PadS.solo, reason: ready, lit: solo, run: once { CtlPads.shared.azSolo.formSymmetricDifference([d]) }) }
            if i == PadTable.azAll { return PadJob(text: StemS.allTitle.uppercased(), help: StemS.allHelp, reason: ready, run: once { PerformStemsModel.shared.reset(d) }) }
            return none
        case .stems:
            if i < 4 { return stem(StemKind.allCases[i], solo: shift) }
            if shift { return i == 4 ? PadJob(text: StemS.allTitle.uppercased(), help: StemS.allHelp, run: once { PerformStemsModel.shared.reset(d) }) : none }
            let (k, b, s) = PadTable.stemFX[i - 4]
            var j = effect(k, b, s)
            j.reason = PerformStemsModel.shared.deck[d].ready ? nil : PadS.needStems
            return j
        }
    }
}

/// The eight pads in any mode but HOT CUE.
@MainActor final class PKModePads: PKView, PerformFrameSink {
    let d: Int
    private unowned let model: PerformModel
    private(set) var pads: [PKModePad] = []
    private let border = CALayer()
    var mode = PadMode.hotCue { didSet { if mode != oldValue { refresh() } } }
    var table: CtlLayout? { didSet { if table != oldValue { refresh() } } }
    /// Why the deck can't take anything now.
    var reason: String? { didSet { if reason != oldValue { refresh() } } }
    private var key = 0.0
    private var last = 0

    init(d: Int, model: PerformModel) {
        self.d = d; self.model = model
        super.init(frame: .zero)
        layer?.cornerRadius = Tokens.radius
        layer?.masksToBounds = true
        border.borderWidth = 1
        border.borderColor = PKColor.railBorder.cgColor
        border.cornerRadius = Tokens.radius
        border.actions = ["bounds": NSNull(), "position": NSNull()]
        pads = (0..<8).map { PKModePad(d: d, i: $0, owner: self) }
        pads.forEach(addSubview)
        layer?.addSublayer(border)
        border.zPosition = 5
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { model.addSink(self) } else { model.removeSink(self); pads.forEach { $0.letGo() } }
    }
    func job(_ i: Int, shift: Bool) -> PadJob? { table.map { PadJob.of($0, mode, d, i, shift: shift, model, keyShift: key) } }
    func refuse(_ r: String) { model.refuse(d, r) }
    func refresh() {
        guard mode != .hotCue, table != nil else { return }
        for p in pads {
            guard let j = job(p.i, shift: false), let s = job(p.i, shift: true) else { continue }
            p.set(j, second: mode == .beatJump || mode == .beatLoop || mode == .keyShift || s.run == nil ? nil : mode == .sampler ? PadS.stop : s.help, off: reason ?? j.reason)
        }
    }
    /// Lights only, ten times a second: what the pads show also changes from the unit.
    func render(_ m: PerformModel) {
        guard !isHidden else { return }
        last += 1
        let k = m.frame.map { $0.deck(d).keyShift } ?? 0
        guard k != key || last % 12 == 0 else { return }
        key = k
        refresh()
    }
    override func layout() {
        super.layout()
        let w = bounds.width / 8
        for (i, p) in pads.enumerated() {
            let x = (CGFloat(i) * w).rounded()
            place(p, CGRect(x: x, y: 0, width: (CGFloat(i + 1) * w).rounded() - x, height: bounds.height))
        }
        CATransaction.begin(); CATransaction.setDisableActions(true); border.frame = bounds; CATransaction.commit()
    }
}

@MainActor final class PKModePad: PKView {
    let i: Int
    private weak var owner: PKModePads?
    private(set) var text = "", lit = false, reason: String?
    private var color = PKColor.sign, tip = ""
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var up: ((Bool) -> Void)?
    private var down = false { didSet { if down != oldValue { needsDisplay = true } } }

    init(d: Int, i: Int, owner: PKModePads) {
        self.i = i; self.owner = owner
        super.init(frame: .zero)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        uiAnchor("perf.mpad.\(d).\(i)")
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(_ j: PadJob, second: String?, off: String?) {
        let t = j.help + (second.map { "\n" + PadS.shift($0) } ?? "") + (off.map { "\n" + $0 } ?? "")
        if t != tip { tip = t; toolTip = t; setAccessibilityLabel("\(i + 1): \(j.help)"); setAccessibilityHelp(t) }
        guard j.text != text || j.lit != lit || off != reason || j.color != color else { return }
        text = j.text; lit = j.lit; reason = off; color = j.color
        alphaValue = off == nil ? 1 : 0.45
        setAccessibilityValue(lit ? "on" : "off")
        needsDisplay = true
    }
    override func draw(_ r: NSRect) {
        let b = bounds, on = lit || down
        if on { color.withAlphaComponent(0.82).setFill(); b.fill() } else if hover, reason == nil { color.withAlphaComponent(0.12).setFill(); b.fill() }
        if !on { color.withAlphaComponent(0.55).setFill(); CGRect(x: 0, y: 0, width: b.width, height: 2).fill() }
        if i > 0 { PKColor.railDivider.setFill(); CGRect(x: 0, y: 0, width: 1, height: b.height).fill() }
        // The whole words: smaller before cut.
        var f = PKFont.label(9.5), s = text
        for z in [9.0, 8.5, 8, 7.5] where PKFont.width(s, f) > b.width - 5 { f = PKFont.label(z) }
        while s.count > 2, PKFont.width(s, f) > b.width - 5 { s = String(s.dropLast(s.hasSuffix("…") ? 2 : 1)) + "…" }
        PKDraw.text(s, f, color: on ? PKContrast.on(color, alpha: 0.82) : PKColor.text, x: (b.midX - PKFont.width(s, f) / 2).rounded(), midY: b.midY)
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { press(shift: e.modifierFlags.contains(.shift)) }
    private func press(shift: Bool) {
        letGo()
        guard let o = owner, let j = o.job(i, shift: shift), let run = j.run else { return }
        if let why = o.reason ?? j.reason { o.refuse(why); return }
        down = true
        if j.held { up = run }
        run(true)
    }
    /// What a held pad started ends with the hand, whatever mode the pads are in by then.
    func letGo() { down = false; let f = up; up = nil; f?(false) }
    override func mouseUp(with e: NSEvent) { letGo() }
    override func accessibilityPerformPress() -> Bool { press(shift: false); letGo(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// The mode's name at the left of the pads: a menu of the unit's modes.
@MainActor final class PKPadModeKey: PKView {
    let d: Int
    var mode = PadMode.hotCue { didSet { if mode != oldValue { needsDisplay = true; setAccessibilityValue(PadS.name(mode)) } } }
    var table: CtlLayout? { didSet { if let t = table, t != oldValue { toolTip = PadS.help(t); setAccessibilityLabel(PadS.help(t)) } } }
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    static let twoLines: CGFloat = 40, oneLine: CGFloat = 70

    init(d: Int) {
        self.d = d
        super.init(frame: .zero)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
        uiAnchor("perf.padmode.\(d)")
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }
    func menuNow() -> NSMenu {
        let m = NSMenu()
        m.autoenablesItems = false
        guard let t = table else { return m }
        let d = d
        for k in t.padModes {
            let i = PKMenuItem(PadS.menu(k, t)) { CtlPads.shared.set(d, k); PerformModel.shared.wake() }
            i.state = k == mode ? .on : .off
            m.addItem(i)
        }
        return m
    }
    override func draw(_ r: NSRect) {
        let c = hover ? PKColor.hi : PKColor.sign, b = bounds
        let words = PadS.name(mode).split(separator: " ").map(String.init)
        let lines = b.height >= 22 ? words : [words.joined(separator: " ")]
        var f = PKFont.label(9)
        let below = b.height >= 22 && words.count == 1   // one word: the arrow under it, not on it
        let room = b.width - (below ? 2 : 9)
        for z in [8.5, 8, 7.5] where lines.contains(where: { PKFont.width($0, f) > room }) { f = PKFont.label(z) }
        let h = PKFont.box(f)
        var y = below ? b.midY - 4 : b.midY - h * CGFloat(lines.count - 1) / 2
        for l in lines { PKDraw.text(l, f, color: c, x: 0, midY: y); y += h }
        PKDraw.symbol("chevron.down", 6.5, .bold, color: c, center: below ? CGPoint(x: 5, y: b.midY + 7) : CGPoint(x: b.maxX - 5, y: b.midY))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    private func open() { menuNow().popUp(positioning: nil, at: CGPoint(x: 0, y: bounds.maxY + 4), in: self) }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}
