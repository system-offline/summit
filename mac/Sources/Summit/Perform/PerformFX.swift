import AppKit
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

// [fx] The FX strip under the decks: Beat FX units FX1 and FX2 (effect, beat ◀ ▶ / ms, LEVEL/DEPTH, ON, channel
// select A–D / MASTER, stem part chips), colour FX (type + one knob per channel), and a "why" line for the effect
// last touched. Flat Rail style, no cards; collapses to one line (remembered). Engine: perform/engine/src/fx.

/// Beat FX / colour FX state, polled from the engine while the strip is on screen.
@MainActor @Observable
final class PerformFXModel {
    static let shared = PerformFXModel()

    private(set) var state = FXState.empty
    /// The unit whose effect the "why" line explains (last touched); 2 = PAD FX.
    var focus = 0
    var focusColour = false
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var users = 0

    private var engine: Engine? { PerformModel.shared.engine }

    func appear() {
        users += 1
        guard timer == nil else { return }
        poll()
        let t = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.poll() } } // ADR-0004
        t.tolerance = 0.02   // [swcpu] wake with the other pollers
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func disappear() {
        users = max(0, users - 1)
        if users == 0 { timer?.invalidate(); timer = nil }
    }

    func poll() {
        guard let e = engine else {   // no audio: nothing plays, what was chosen stays
            if state.units.contains(where: { $0.on || $0.active }) { for u in state.units.indices { state.units[u].on = false; state.units[u].active = false } }
            return
        }
        if e !== told { restore(e) }
        guard CACurrentMediaTime() >= quietUntil else { return }
        var s = e.fxState()
        if CACurrentMediaTime() < turning, s.colour.value.count == state.colour.value.count {   // a knob in the hand is ahead of the engine: it doesn't twitch back
            for u in s.units.indices where s.units[u].kind == state.units[u].kind { s.units[u].depth = state.units[u].depth; s.units[u].param = state.units[u].param }
            s.colour.value = state.colour.value
            s.build.value = state.build.value
            if s.colour.kind == state.colour.kind, s.colour.kind != "filter" { s.colour.param = state.colour.param }
        }
        follow(s, e)
        if Self.shown(s) != Self.shown(state) { state = s }
    }

    // MARK: [xdjaz] one truth: the engine's

    /// The engine that has our settings. A new one (audio stopped and started) starts at its defaults and gets them again.
    @ObservationIgnored private weak var told: Engine?
    /// Second knobs, "unit kind" → value, and color PARAMETERs: what each effect had last. The engine keeps them while it runs.
    @ObservationIgnored private var params: [String: Double] = [:]
    /// Where an effect's second knob starts (`FxKind::default_param` in the engine).
    static func defaultParam(_ kind: String) -> Double { kind == "reverb" ? 0.6 : 0.5 }
    @ObservationIgnored private var asked: Set<String> = []
    @ObservationIgnored private var colourParams: [String: Double] = [:]
    /// What we just sent isn't in the engine's state yet: no polling back over it.
    @ObservationIgnored private var quietUntil = 0.0
    @ObservationIgnored private var turning = 0.0
    private func turned() { turning = CACurrentMediaTime() + 0.05 }
    @ObservationIgnored private var resonance: (app: Double, synced: Bool) = (-1, false)
    @ObservationIgnored private var known = false

    private func restore(_ e: Engine) {
        told = e
        asked = []
        resonance = (-1, false)
        for (k, v) in colourParams where k != "filter" { e.fx("colour_param", ["kind": k, "value": v]) }
        guard known else { return }   // the first engine: its own defaults
        for u in 0..<2 {
            let s = unit(u)
            e.fx("fx_select", ["unit": u, "kind": s.kind])
            e.fx("fx_beats", ["unit": u, "beats": s.beats])
            if s.ms > 0 { e.fx("fx_time", ["unit": u, "ms": s.ms]) }
            e.fx("fx_depth", ["unit": u, "value": s.depth])
            e.fx("fx_param", ["unit": u, "value": s.param])
            e.fx("fx_channel", ["unit": u, "channel": s.channel])
            e.fx("fx_part", ["unit": u, "part": s.part])
            e.fx("fx_bands", ["unit": u, "bands": s.bands])
        }
        e.fx("fx_quantize", ["on": quantize])
        e.fx("fx_tempo", ["bpm": tempo])
        e.fx("colour_select", ["kind": state.colour.kind])
        e.fx("build_select", ["kind": state.build.kind])
        e.fx("build_knobs", ["on": state.build.knobs])
        settle()
    }

    /// Remembers what the engine says, whoever changed it (a controller, the screen).
    private func follow(_ s: FXState, _ e: Engine) {
        known = true
        for u in 0..<min(2, s.units.count) {
            let k = "\(u) \(s.units[u].kind)"
            if asked.insert(k).inserted, let v = params[k], abs(v - s.units[u].param) > 1e-6 {
                e.fx("fx_param", ["unit": u, "value": v])   // first time this engine has that effect: as it was left
            } else { params[k] = s.units[u].param }
        }
        guard s.colour.kind == "filter" else { colourParams[s.colour.kind] = s.colour.param; return }
        // The Filter's PARAMETER is its resonance, kept with the filter's sound: a controller's turn goes there.
        let app = AudioOutputModel.shared.filterShape.resonance
        if app != resonance.app { resonance = (app, false) }
        if abs(app - s.colour.param) < 1e-9 { resonance.synced = true }
        else if resonance.synced {
            resonance.app = s.colour.param
            AudioOutputModel.shared.filterShape.resonance = s.colour.param
        }
    }

    /// What was just sent is on screen at once; the engine's word counts again when it has had time to run it.
    private func settle() {
        quietUntil = CACurrentMediaTime() + 0.05
        let t = Timer(timeInterval: 0.06, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.poll() } } // ADR-0004
        RunLoop.main.add(t, forMode: .common)
    }

    /// The unit as the engine has it now, not as it was at the last poll.
    func fresh(_ u: Int) -> FXUnitState {
        if CACurrentMediaTime() >= quietUntil { poll() }
        return unit(u)
    }

    /// [livelayer] What the strip draws from the state: the clock (BPM and the beat's ms) drifts with a synced or
    /// pitched deck on every 100 ms poll, which re-evaluated the whole strip (its knobs, keys and menus) ~10 times a
    /// second while playing. They only feed help texts and the ms ⇄ beats toggle's start value, so they publish when
    /// they move by a whole BPM / ms.
    static func shown(_ s: FXState) -> FXState {
        var q = s
        for i in q.units.indices {
            q.units[i].bpm = q.units[i].bpm.rounded()
            q.units[i].time_ms = q.units[i].time_ms.rounded()
        }
        return q
    }

    func unit(_ u: Int) -> FXUnitState { state.units.indices.contains(u) ? state.units[u] : .off }

    /// `now`: the change as it will be, shown at once.
    private func send(_ type: String, _ f: [String: Any], unit u: Int, _ now: (inout FXUnitState) -> Void = { _ in }) {
        focus = u; focusColour = false
        if state.units.indices.contains(u) { var s = state.units[u]; now(&s); if s != state.units[u] { state.units[u] = s } }
        engine?.fx(type, f)
        settle()
    }

    func select(_ u: Int, _ kind: String) {
        guard kind != unit(u).kind else { focus = u; focusColour = false; return }
        send("fx_select", ["unit": u, "kind": kind], unit: u) { [params] in $0.kind = kind; $0.param = params["\(u) \(kind)"] ?? Self.defaultParam(kind) }
    }
    func beatStep(_ u: Int, _ dir: Int) {
        let s = unit(u), l = PerformFXS.beatList(s.kind)
        guard let i = l.firstIndex(where: { abs($0 - s.beats) < 1e-6 }) else { return send("fx_beat_step", ["unit": u, "dir": dir], unit: u) }
        send("fx_beat_step", ["unit": u, "dir": dir], unit: u) { $0.beats = l[min(max(i + dir, 0), l.count - 1)]; $0.ms = 0 }
    }
    /// Free time mode: ms > 0; back to beats with 0 (keeps the beat).
    func setMs(_ u: Int, _ ms: Double) { send("fx_time", ["unit": u, "ms": ms], unit: u) { $0.ms = ms } }
    func setBeats(_ u: Int, _ b: Double) { send("fx_beats", ["unit": u, "beats": b], unit: u) { $0.beats = b; $0.ms = 0 } }
    func setDepth(_ u: Int, _ v: Double) {
        if state.units.indices.contains(u) { state.units[u].depth = v }
        focus = u; focusColour = false
        engine?.fx("fx_depth", ["unit": u, "value": v]); turned()
    }
    func setOn(_ u: Int, _ on: Bool) { send("fx_on", ["unit": u, "on": on], unit: u) { [ready = engine != nil] in $0.on = on && ready } }
    func toggle(_ u: Int) { setOn(u, !fresh(u).on) }
    func channel(_ u: Int, _ c: Int) { send("fx_channel", ["unit": u, "channel": c], unit: u) { $0.channel = c } }
    func part(_ u: Int, _ p: Int) { send("fx_part", ["unit": u, "part": p], unit: u) { $0.part = p } }

    // MARK: [xdjaz] what the XDJ-AZ has beside the unit: X-PAD, frequency ranges, second knob, quantize, tapped tempo

    /// The X-PAD's cell `i`: a beat, or for Pitch (it has none) how far.
    func padTo(_ u: Int, _ i: Int) {
        let s = unit(u)
        if s.kind == "pitch" { return setDepth(u, Double(PerformFXS.pitches[min(max(i, 0), PerformFXS.pitches.count - 1)]) / 24 + 0.5) }
        let l = PerformFXS.beatList(s.kind), b = l[min(max(i, 0), l.count - 1)]
        if s.ms > 0 || abs(s.beats - b) > 1e-6 { setBeats(u, b) }
    }

    /// [ctlview] A position of the unit's BEAT FX selector.
    func pick(_ u: Int, _ p: CtlLayout.Pick) {
        select(u, p.kind)
        if unit(u).bands != p.bands { send("fx_bands", ["unit": u, "bands": p.bands], unit: u) { $0.bands = p.bands } }
        if let v = p.param { setParam(u, v) }
    }
    /// At least one range stays on: turning the last one off brings all back.
    func toggleBand(_ u: Int, _ bit: Int) {
        let left = fresh(u).bands ^ bit, b = left == 0 ? 7 : left
        send("fx_bands", ["unit": u, "bands": b], unit: u) { $0.bands = b }
    }
    /// [full] The step gate's pattern per unit (bit 0 = the first of its eight steps), and the reverb's freeze while held.
    private(set) var steps = [0x55, 0x55, 0x55]
    private(set) var frozen = [false, false, false]
    func setSteps(_ u: Int, _ pattern: Int) {
        steps[u] = pattern & 0xFF
        send("fx_steps", ["unit": u, "pattern": steps[u]], unit: u)
    }
    func freeze(_ u: Int, _ on: Bool) {
        guard frozen[u] != on else { return }
        frozen[u] = on
        send("fx_freeze", ["unit": u, "on": on], unit: u)
    }
    func setParam(_ u: Int, _ v: Double) {
        if state.units.indices.contains(u) { state.units[u].param = v }
        params["\(u) \(unit(u).kind)"] = v   // [build] (turned right after the choice: an older value came back over it)
        focus = u; focusColour = false
        engine?.fx("fx_param", ["unit": u, "value": v]); turned()
    }

    @ObservationIgnored private var taps: [Double] = []
    /// Effects run on the grid; off: from the moment they are turned on.
    var quantize: Bool {
        get { unit(0).quantize }
        set { for u in state.units.indices { state.units[u].quantize = newValue }; engine?.fx("fx_quantize", ["on": newValue]); settle() }
    }
    /// A tapped tempo; 0 = each track's own.
    var tempo: Double {
        get { unit(0).tempo }
        set { for u in state.units.indices { state.units[u].tempo = newValue }; engine?.fx("fx_tempo", ["bpm": newValue]); settle() }
    }
    func tap(at now: Double = CACurrentMediaTime()) {
        if let l = taps.last, now - l > 2.5 { taps = [] }
        taps = taps.suffix(7) + [now]
        guard taps.count > 1, now > taps[0] else { return }
        tempo = min(max(60 * Double(taps.count - 1) / (now - taps[0]), 20), 400)
    }
    func autoTempo() { taps = []; tempo = 0 }
    var colourParam: Double {
        get { state.colour.kind == "filter" ? AudioOutputModel.shared.filterShape.resonance : state.colour.param }
        set {
            focusColour = true
            guard state.colour.kind != "filter" else { AudioOutputModel.shared.filterShape.resonance = newValue; return }
            state.colour.param = newValue
            engine?.fx("colour_param", ["kind": state.colour.kind, "value": newValue]); turned()
        }
    }
    static func colourParamDefault(_ k: String) -> Double { k == "filter" ? AudioOutputModel.FilterShape().resonance : 0.5 }

    /// An engine started (audio on, or on again): it gets what was chosen.
    func sendExtras() {
        for u in 0..<min(steps.count, state.units.count) { engine?.fx("fx_steps", ["unit": u, "pattern": steps[u]]) }
        poll()
    }

    func colourSelect(_ k: String) {
        focusColour = true
        state.colour.kind = k
        state.colour.param = colourParams[k] ?? 0.5
        engine?.fx("colour_select", ["kind": k])
        settle()
    }
    func colour(_ d: Int, _ v: Double) {
        if state.colour.value.indices.contains(d) { state.colour.value[d] = v }
        focusColour = true
        engine?.fx("colour", ["deck": d, "value": v]); turned()
    }

    // MARK: [build] the color knobs' other job

    /// Color FX, or Build: what the knobs (a controller's too) turn. Back to color: what is built lets go on the beat.
    func buildKnobs(_ on: Bool) {
        focusColour = true
        guard state.build.knobs != on else { return }
        state.build.knobs = on
        if !on { state.build.value = state.build.value.map { _ in 0.5 } }
        engine?.fx("build_knobs", ["on": on])
        settle()
    }
    func buildSelect(_ k: String) {
        focusColour = true
        state.build.kind = k
        engine?.fx("build_select", ["kind": k])
        settle()
    }
    /// Lets go of every deck's build on its next beat, and turns its knob home.
    func letGo() {
        focusColour = true
        for d in state.build.value.indices where state.build.value[d] != 0.5 || state.build.active[d] {
            engine?.fx("build_release", ["deck": d])
            engine?.fx("build", ["deck": d, "value": 0.5])
            state.build.value[d] = 0.5
        }
        settle()
    }
    /// The knob of deck `d`, whichever job it has now.
    func knob(_ d: Int) -> Double {
        let v = state.build.knobs ? state.build.value : state.colour.value
        return v.indices.contains(d) ? v[d] : 0.5
    }
    func turn(_ d: Int, _ v: Double) {
        guard state.build.knobs else { return colour(d, v) }
        if state.build.value.indices.contains(d) { state.build.value[d] = v }
        focusColour = true
        engine?.fx("build", ["deck": d, "value": v]); turned()
    }

    /// Snapshot showcase (SUMMIT_PERFORM_DEMO=…,fx): echo on A's vocal, roll on the master, colour filter on B.
    func showcase(stemsReady: Bool) {
        guard engine != nil else { return }
        select(0, "echo"); channel(0, 0); part(0, stemsReady ? 1 : 0); setDepth(0, 0.6)
        if !unit(0).on { toggle(0) }
        select(1, "roll"); channel(1, 1); part(1, 2); setDepth(1, 0.8)
        colourSelect("filter"); colour(1, 0.32)
        focus = 0; focusColour = false
    }
}

/// Effect names, short labels and the "why" line (EN / JA).
@MainActor
enum PerformFXS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("perform.fx." + k, en: en, v)
    }
    static let kinds = ["echo", "ping_pong", "delay", "reverb", "spiral", "flanger", "phaser", "filter", "triplet_filter", "trans",
                        "roll", "triplet_roll", "helix", "mobius", "noise", "pitch", "vinyl_brake", "pump", "gate", "endless_phaser"]
    /// [full] The step gate's named patterns (as `fx::pump::PATTERNS`).
    static var patterns: [(name: String, bits: Int)] {
        [(t("gStraight", "STRAIGHT"), 0x55), (t("gGallop", "GALLOP"), 0xDD), (t("gTresillo", "TRESILLO"), 0x5B),
         (t("gStutter", "STUTTER"), 0xF5), (t("gHalf", "HALF"), 0x0F), (t("gOffbeat", "OFFBEAT"), 0xAA)]
    }
    static var stepsHelp: String { t("stepsHelp", "The gate's eight steps: a lit step lets the sound through. Click a step to switch it, or pick a pattern") }
    static var steps: String { t("steps", "STEPS") }
    static var patternsHelp: String { t("patternsHelp", "Ready-made patterns for the gate") }
    /// What FREEZE can hold.
    static let freezes: Set<String> = ["reverb", "echo", "ping_pong", "delay"]
    static var freeze: String { t("freeze", "FREEZE") }
    /// [build] The one-knob build's flavors.
    static let builds = ["lift", "echo", "roll", "pump"]
    static func buildName(_ k: String) -> String {
        switch k {
        case "lift": return t("bLift", "LIFT")
        case "echo": return t("bEcho", "ECHO")
        case "roll": return t("bRoll", "ROLL")
        default: return t("bPump", "PUMP")
        }
    }
    static func buildWhy(_ k: String) -> String {
        switch k {
        case "lift": return t("bLiftWhy", "Lift takes the track up into the air: a hall opens, a phaser climbs and noise rises.")
        case "echo": return t("bEchoWhy", "Echo dissolves the track into its own repeats, faster the further you turn.")
        case "roll": return t("bRollWhy", "Roll loops the track in shorter and shorter pieces, down to a sixteenth of a beat.")
        default: return t("bPumpWhy", "Pump keeps the bass and makes the rest breathe with the beat, faster and rougher the further you turn.")
        }
    }
    static var build: String { t("build", "BUILD") }
    static var buildHow: String { t("buildHow", "Turn a deck's knob right to thin it out, left to close it down. DROP brings the track back on the beat.") }
    static var buildHelp: String { t("buildHelp", "The knobs build tension: right thins the track out, left closes it down. DROP brings it back on the next beat") }
    static var colourHelp: String { t("colourHelp", "The knobs play the color effect") }
    static var buildPick: String { t("buildPick", "How it builds (one for all decks)") }
    /// How far a build knob is turned: + thins out, - closes down.
    static func buildText(_ v: Double, off: String) -> String {
        let n = Int(((v - 0.5) * 200).rounded())
        return n == 0 ? off : n > 0 ? "+\(n)" : "−\(-n)"
    }
    static func buildKnob(_ d: String) -> String { t("buildKnob", "Build on deck {d}: center is off (double-click: back on the beat)", ["d": d]) }
    static var drop: String { t("drop", "DROP") }
    static var dropHelp: String { t("dropHelp", "Let go: every deck you are building comes back whole on its next beat. Lit while it waits for the beat") }
    static var jet: String { t("jet", "JET") }
    static var freezeHelp: String { t("freezeHelp", "FREEZE: hold to keep the reverb's tail ringing as an endless pad, or an echo going round, while the track moves on; let go and it fades. The effect must be on first") }
    static let colours = ["filter", "sweep", "space", "dub_echo", "noise", "crush", "pitch", "smash"]

    static func name(_ k: String) -> String {
        switch k {
        case "echo": return t("echo", "ECHO")
        case "ping_pong": return t("pingPong", "PING PONG")
        case "delay": return t("delay", "DELAY")
        case "reverb": return t("reverb", "REVERB")
        case "spiral": return t("spiral", "SPIRAL")
        case "flanger": return t("flanger", "FLANGER")
        case "phaser": return t("phaser", "PHASER")
        case "endless_phaser": return t("endlessPhaser", "ENDLESS PHASER")
        case "filter": return t("filter", "FILTER")
        case "roll": return t("roll", "ROLL")
        case "trans": return t("trans", "TRANS")
        case "pitch": return t("pitch", "PITCH")
        case "vinyl_brake": return t("vinylBrake", "VINYL BRAKE")
        case "helix": return t("helix", "HELIX")
        case "noise": return t("noise", "NOISE")
        case "triplet_filter": return t("tripletFilter", "TRIPLET FILTER")
        case "triplet_roll": return t("tripletRoll", "TRIPLET ROLL")
        case "mobius": return t("mobius", "MOBIUS")
        case "pump": return t("pump", "PUMP")
        case "gate": return t("gate", "GATE")
        default: return k.uppercased()
        }
    }

    static func why(_ k: String) -> String {
        switch k {
        case "echo": return t("echoWhy", "Echo repeats the sound on the beat and fades; after OFF the repeats ring out. Use it to leave a track or to fill a gap.")
        case "ping_pong": return t("pingPongWhy", "Ping pong bounces the repeats left and right on the beat. Wide and busy: best on a vocal or a short phrase.")
        case "delay": return t("delayWhy", "Delay plays one clean repeat on the beat (little feedback). Adds groove without washing the mix.")
        case "reverb": return t("reverbWhy", "Reverb puts the sound in a room; the beat value sets the size. The tail rings after OFF: a smooth way out of a track.")
        case "spiral": return t("spiralWhy", "Spiral is an echo that smears into a rising wash while the knob is up. Build-ups and breakdowns.")
        case "flanger": return t("flangerWhy", "Flanger sweeps a jet-like comb over the sound once per beat value. Classic on hats and full mixes.")
        case "endless_phaser": return t("endlessPhaserWhy", "Endless phaser climbs through the sound and never arrives; negative beats sink. Tension that can last as long as you like.")
        case "phaser": return t("phaserWhy", "Phaser swirls notches through the sound on the beat. Softer than the flanger; good on pads and vocals.")
        case "filter": return t("filterWhy", "Filter sweeps a resonant low-pass up and down on the beat. LEVEL/DEPTH sets the resonance.")
        case "roll": return t("rollWhy", "Roll loops the last beat value of audio on the grid while it is on; the track keeps playing underneath (slip). Drum fills.")
        case "trans": return t("transWhy", "Trans chops the sound on and off in time with the beat. Stutters and gated breaks.")
        case "pitch": return t("pitchWhy", "Pitch shifts the sound up or down (±12 semitones) without changing the tempo. Knob center = no change.")
        case "vinyl_brake": return t("vinylBrakeWhy", "Vinyl brake slows the sound to a stop over the beat value, like hitting stop on a turntable. A hard ending.")
        case "helix": return t("helixWhy", "Helix catches the current beat value and holds it as a repeating loop that rises in pitch; let go to release it.")
        case "triplet_filter": return t("tripletFilterWhy", "Triplet filter sweeps like Filter, but in thirds of the beat: it rolls across a straight groove.")
        case "triplet_roll": return t("tripletRollWhy", "Triplet roll loops the last sound in thirds of the beat while it is on. Fills that pull against the kick.")
        case "mobius": return t("mobiusWhy", "Mobius plays a tone that rises forever without arriving; negative beats fall. Tension before a drop.")
        case "pump": return t("pumpWhy", "Pump ducks the sound on every beat and lets it swell back, like a sidechain; the bass and the kick stay. Makes a breakdown or a pad breathe with the beat.")
        case "gate": return t("gateWhy", "Gate chops the sound in a pattern of eight steps over the beat value. Turns a held chord or a vocal into a rhythm.")
        case "noise": return t("noiseWhy", "Noise adds a filtered white-noise sweep on the beat. Builds tension before a drop.")
        default: return ""
        }
    }

    static func colourName(_ k: String) -> String {
        switch k {
        case "filter": return t("cFilter", "FILTER")
        case "sweep": return t("cSweep", "SWEEP")
        case "space": return t("cSpace", "SPACE")
        case "dub_echo": return t("cDubEcho", "DUB ECHO")
        case "noise": return t("cNoise", "NOISE")
        case "crush": return t("cCrush", "CRUSH")
        case "pitch": return t("cPitch", "PITCH")
        case "smash": return t("cSmash", "SMASH")
        case "off": return t("cOff", "OFF")
        default: return k.uppercased()
        }
    }

    static func colourWhy(_ k: String) -> String {
        switch k {
        case "filter": return t("cFilterWhy", "Color filter: turn a channel's knob left for low-pass, right for high-pass; center is off.")
        case "sweep": return t("cSweepWhy", "Sweep: left cuts a hole that widens, right keeps a band that narrows; PARAM moves it up and down.")
        case "space": return t("cSpaceWhy", "Space sends the channel into a reverb (left darker, right brighter); the tail rings when you turn back.")
        case "dub_echo": return t("cDubEchoWhy", "Dub echo: a 3/4-beat echo, darker left, thinner right; repeats keep going when you turn back.")
        case "noise": return t("cNoiseWhy", "Noise adds filtered noise: left low, right high.")
        case "crush": return t("cCrushWhy", "Crush: left breaks the sound up, right breaks it up and thins it out.")
        case "pitch": return t("cPitchWhy", "Pitch: left lowers, right raises the pitch (up to an octave).")
        case "smash": return t("cSmashWhy", "Smash: left dirties the bass, mids and highs separately, right squeezes them so everything is up front. The loudness stays about the same.")
        default: return t("cOffWhy", "Color FX are off. Pick a type: each channel then gets one knob for it.")
        }
    }

    /// What the second knob does; nil: this effect has none.
    static func param(_ k: String) -> (name: String, help: String)? {
        switch k {
        case "echo", "ping_pong", "delay", "spiral": return (t("pTone", "TONE"), t("pToneHelp", "Left: the repeats get darker. Right: they get thinner"))
        case "reverb": return (t("pFilter", "FILTER"), t("pFilterHelp", "Left: a dark room. Right: a thin, airy one"))
        case "flanger": return (t("pSpread", "SPREAD"), t("pJetHelp", "How far left and right move apart. The last quarter is JET: it sweeps through zero, like two tape machines"))
        case "phaser", "endless_phaser": return (t("pSpread", "SPREAD"), t("pSpreadHelp", "How far left and right move apart"))
        case "filter", "triplet_filter", "noise": return (t("pRange", "RANGE"), t("pRangeHelp", "Where the sweep lies: lower or higher"))
        case "trans": return (t("pOpen", "OPEN"), t("pOpenHelp", "How long the sound stays open in each step"))
        case "pump": return (t("pShape", "SHAPE"), t("pShapeHelp", "Left: a short, tight dip. Right: a long, lazy swell"))
        case "gate": return (t("pLength", "LENGTH"), t("pLengthHelp", "How long each step stays open; all the way right, steps next to each other join"))
        case "mobius": return (t("pEdge", "EDGE"), t("pEdgeHelp", "From a pure tone to a buzzing one"))
        default: return nil
        }
    }
    static func colourParam(_ k: String) -> String? {
        switch k {
        case "filter": return t("cpFilter", "Resonance: how much the filter sings at its edge")
        case "space", "dub_echo": return t("cpFeedback", "Feedback: how long it rings")
        case "sweep": return t("cpSweep", "Where the hole or the band lies")
        case "noise": return t("cpNoise", "How loud the noise is")
        case "crush": return t("cpCrush", "How hard it crushes")
        case "smash": return t("cpSmash", "How much of it is mixed in")
        default: return nil
        }
    }
    static func beatList(_ k: String) -> [Double] {
        let base = [1.0 / 32, 1.0 / 16, 1.0 / 8, 0.25, 0.5, 0.75, 1, 2, 4, 8, 16]
        switch k {
        case "triplet_filter", "triplet_roll": return [1.0 / 12, 1.0 / 6, 1.0 / 3, 2.0 / 3, 4.0 / 3, 8.0 / 3, 4]
        case "mobius", "endless_phaser": return [-64, -32, -16, -8, -4, -2, -1, -0.5, -0.25, -0.125, -0.0625, 0.0625, 0.125, 0.25, 0.5, 1, 2, 4, 8, 16, 32, 64]
        case "flanger", "phaser", "filter", "noise": return base + [32, 64]
        case "pump": return [0.5, 1, 2, 4]
        case "gate": return [0.5, 1, 2, 4, 8]
        default: return base
        }
    }
    static func maxMs(_ k: String) -> Double { ["flanger", "phaser", "filter", "triplet_filter", "trans", "noise", "mobius", "pump", "gate", "endless_phaser"].contains(k) ? 32000 : 4000 }
    /// The X-PAD's cells for Pitch, in semitones.
    static let pitches = [-12, -7, -5, -3, -1, 0, 1, 3, 5, 7, 12]
    static var xpad: String { t("xpad", "X-PAD") }
    static var xpadHelp: String { t("xpadHelp", "X-PAD: hold to play the effect, slide to change the beat, let go to stop. If the effect was already on, it stays on") }
    static var low: String { t("low", "LOW") }
    static var mid: String { t("mid", "MID") }
    static var hi: String { t("hi", "HI") }
    static var bandsHelp: String { t("bandsHelp", "FX frequency: the effect works on the lit ranges only, the others stay clean") }
    static var quantize: String { t("quantize", "QUANTIZE") }
    static var quantizeHelp: String { t("quantizeHelp", "On: effects follow the track's beat grid. Off: they start the moment you turn them on") }
    static var param: String { t("param", "PARAM") }
    static var tap: String { t("tap", "TAP") }
    static var tapHelp: String { t("tapHelp", "Tap the tempo for the effects by hand") }
    static var auto: String { t("autoBpm", "AUTO") }
    static var autoHelp: String { t("autoBpmHelp", "Effects take each track's own tempo") }
    static var beatFX: String { t("title", "BEAT FX") }
    static var colourFX: String { t("colour", "COLOR") }
    static var on: String { t("on", "ON") }
    static var cfA: String { t("cfA", "CF.A") }
    static var cfB: String { t("cfB", "CF.B") }
    static var sampler: String { t("sampler", "SMP") }
    static var samplerLong: String { t("samplerLong", "SAMPLER") }
    static var master: String { t("master", "M") }
    static var all: String { t("all", "ALL") }
    static var depth: String { t("depth", "LEVEL") }
    static var ms: String { t("ms", "MS") }
    static var collapse: String { t("collapse", "Hide the FX strip (the decks keep their size)") }
    static var expand: String { t("expand", "Show the FX strip: beat FX, stem FX and color FX") }
    static var prepare: String { t("prepare", "PREPARE STEMS") }
    static var preparing: String { t("preparing", "PREPARING…") }
    static var pad: String { t("pad", "PAD") }
    static func unitName(_ u: Int) -> String { u == 2 ? t("padFx", "PAD FX") : "FX\(u + 1)" }
    static func tabHelp(_ u: Int) -> String { t("tabHelp", "Show {u} (a dot: it is on)", ["u": unitName(u)]) }
    static func onHelp(_ u: Int) -> String { t("onHelp", "Turn {u} on or off (repeats and reverb ring out after off)", ["u": unitName(u)]) }
    static var beatDownHelp: String { t("beatDown", "Shorter beat (halves; Option: 10 ms shorter in MS mode)") }
    static var beatUpHelp: String { t("beatUp", "Longer beat (doubles; Option: 10 ms longer in MS mode)") }
    static var msHelp: String { t("msHelp", "Free time in milliseconds instead of beats (click again to go back to beats)") }
    static var depthHelp: String { t("depthHelp", "LEVEL/DEPTH: how much of the effect (drag, scroll; double-click resets)") }
    static var pickHelp: String { t("pickHelp", "Choose the effect") }
    static func channelAway(_ c: String) -> String { t("chAway", "Still on deck {c}, which isn't shown now. Pick another letter to move it", ["c": c]) }
    static func channelHelp(_ c: String) -> String { t("chHelp", "Apply to {c}", ["c": c]) }
    static var cfAHelp: String { t("cfAHelp", "Apply to Crossfader side A (all decks assigned to A)") }
    static var cfBHelp: String { t("cfBHelp", "Apply to Crossfader side B (all decks assigned to B)") }
    static var samplerHelp: String { t("samplerHelp", "Apply to the Sampler bus") }
    static var masterHelp: String { t("masterHelp", "Apply to the master output (all decks)") }
    static func partHelp(_ p: String) -> String { t("partHelp", "Stem FX: apply only to the {p} of this deck (click again to drop it)", ["p": p]) }
    static var allHelp: String { t("allHelp", "Apply to the whole channel (all stems)") }
    static var partMasterReason: String { t("partMaster", "Stem FX work on one deck: choose A–D first (bus targets have no stems)") }
    static func needsStems(_ d: String) -> String { t("needsStems", "Stem FX need stems: deck {d} has none yet, so the effect is held (never put on the whole mix). Prepare stems first.", ["d": d]) }
    static func noTrack(_ d: String) -> String { t("noTrack", "Deck {d} is empty: load a track to use stem FX", ["d": d]) }
    static var colourPick: String { t("colourPick", "Color FX type (one for all channels); pick the lit one again to turn color FX off") }
    static func colourKnob(_ d: String) -> String { t("colourKnob", "Color FX on channel {d}: center is off (double-click to center)", ["d": d]) }
    static func clock(_ s: FXUnitState) -> String {
        if PracticeMode.shared.enabled {
            return s.tempo > 0 ? t("clockTapped", "{b} BPM, tapped", ["b": PracticeMode.placeholder]) : clock(s.bpm, s.time_ms, s.locked)
        }
        return s.tempo > 0 ? t("clockTapped", "{b} BPM, tapped", ["b": String(format: "%.1f", s.tempo)]) : clock(s.bpm, s.time_ms, s.locked)
    }
    static func clock(_ bpm: Double, _ ms: Double, _ locked: Bool) -> String {
        // [swperf] The engine times a unit only while it runs: an unlit one read "free 0 ms (no beat grid)" over a gridded track.
        if !locked && ms <= 0 { return t("clockOff", "off (takes the beat when you turn it on)") }
        if PracticeMode.shared.enabled {
            return locked ? t("clock", "{b} BPM · {ms} ms", ["b": PracticeMode.placeholder, "ms": Int(ms.rounded())])
                   : t("clockFree", "free {ms} ms (no beat grid)", ["ms": Int(ms.rounded())])
        }
        return locked ? t("clock", "{b} BPM · {ms} ms", ["b": String(format: "%.1f", bpm), "ms": Int(ms.rounded())])
               : t("clockFree", "free {ms} ms (no beat grid)", ["ms": Int(ms.rounded())])
    }
    static func beatLabel(_ b: Double) -> String {
        switch b {
        case 0.015625: return "1/64"
        case 0.03125: return "1/32"
        case 0.0625: return "1/16"
        case 0.125: return "1/8"
        case 0.25: return "1/4"
        case 0.5: return "1/2"
        case 0.75: return "3/4"
        case _ where b < 0: return "−" + beatLabel(-b)
        case _ where b < 5 && abs(b * 3 - (b * 3).rounded()) < 1e-6 && abs(b - b.rounded()) > 1e-6: return "\(Int((b * 3).rounded()))/3"
        case _ where b < 0.3 && abs(b * 12 - (b * 12).rounded()) < 1e-6: return b < 0.1 ? "1/12" : "1/6"
        default: return b >= 1 ? String(format: "%g", b) : String(format: "%.3g", b)
        }
    }
}

/// Stem part chips: bit, short label, long label (shared with the stem pads' colours).
private let fxParts: [(Int, String, Color)] = [(1, "V", Color(hex: 0xFF6FB5)), (2, "D", Color(hex: 0xFFB13B)),
                                              (4, "B", Color(hex: 0x6FFFE0)), (8, "I", Color(hex: 0x7CC8FF))]

@MainActor private func fxPartName(_ bit: Int) -> String {
    switch bit {
    case 1: return L("perform.fx.pVocal", en: "vocals")
    case 2: return L("perform.fx.pDrums", en: "drums")
    case 4: return L("perform.fx.pBass", en: "bass")
    default: return L("perform.fx.pInst", en: "instruments")
    }
}

/// [perfwave] Which FX row fits, per strip width + content key (see `PerformFXStrip.fittingRow`).
@MainActor
enum PerformFXRowCache {
    static var mode: [String: Int] = [:]
    static func record(_ key: String, _ m: Int) {
        if mode.count > 64 { mode.removeAll() }
        mode[key] = m
    }
}

/// The strip itself (between the decks and the browser). [aklower] AppKit (`PerformFXStripView`) in a fixed frame.
struct PerformFXStrip: View {
    let model: PerformModel
    let width: CGFloat
    @Binding var override: Bool?
    var whyLine = true
    @AppStorage("perform.fx.open") private var savedOpen = true
    private var open: Bool { override ?? savedOpen }
    /// Before / after screenshots: the SwiftUI strip it replaced.
    nonisolated(unsafe) static var legacy = ProcessInfo.processInfo.environment["AKLOWER_LEGACY"] != nil

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if Self.legacy {
            PerformFXStripLegacy(model: model, width: width, override: $override, whyLine: whyLine)
        } else {
            PerformFXStripHost(open: open, whyLine: whyLine) {
                withAnimation(Tokens.smooth) { if override != nil { override = !open } else { savedOpen.toggle() } }
            }
            .frame(height: PerformFXStripView.height(open: open, whyLine: whyLine))
            .frame(maxWidth: .infinity)
        }
    }
}

/// The SwiftUI strip (before the AppKit move; screenshots only).
struct PerformFXStripLegacy: View {
    let model: PerformModel
    let width: CGFloat
    /// [fixperf] Snapshot params: open / closed in memory, not written to the user's setting.
    @Binding var override: Bool?
    /// [fixperf] false on short 4-deck screens: the explanation line becomes the strip's tooltip (browser keeps rows).
    var whyLine = true
    @AppStorage("perform.fx.open") private var savedOpen = true
    private var open: Bool { override ?? savedOpen }
    private func toggleOpen() { if override != nil { override = !open } else { savedOpen.toggle() } }
    /// Narrow windows show one Beat FX unit at a time (FX1 / FX2 tabs).
    @AppStorage("perform.fx.tab") private var tab = 0
    @State private var fx = PerformFXModel.shared
    @State private var polling = false
    /// One appear / disappear per transition (the model counts users).
    private func setPolling(_ on: Bool) {
        guard on != polling else { return }
        polling = on
        if on { fx.appear() } else { fx.disappear() }
    }
    private var stems: PerformStemsModel { PerformStemsModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            if open {
                fittingRow
                .padding(.horizontal, Tokens.s3)
                // Never wider than the window: whatever doesn't fit is cut, the decks keep their layout.
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .clipped()
                .padding(.top, 7)
                if whyLine {
                    whyText
                        .padding(.horizontal, Tokens.s3)
                        .padding(.vertical, 5)
                } else {
                    Color.clear.frame(height: 4)
                }
            } else {
                collapsedRow.padding(.horizontal, Tokens.s3).frame(height: 24)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ScreenActiveHook { on in setPolling(on) })   // [perfui] KeepAlive: no FX polling while hidden
    }

    /// [perfwave] The row that fits, chosen once per strip width + content (what changes the rows' widths) and cached:
    /// a ViewThatFits re-measured all three candidate rows on every update, so an FX1 / FX2 tab switch took ~100 ms
    /// (debug). On a miss the ViewThatFits picks as before and the chosen row records itself; the FX1 / FX2 tab
    /// isn't part of the key (only the last, single-unit row shows it, and it never decides what fits).
    private var rowKey: String {
        var k = "\(Int(width.rounded()))|\(model.deckCount)|\(fx.unit(2).on)"
        for u in 0..<2 {
            let s = fx.unit(u), d = s.channel
            let deckCh = d >= 0 && d < PerformModel.maxDecks
            let prep = s.part != 0 && deckCh && !stems.deck[d].ready
            k += "|\(prep)" + (prep ? "\(["queued", "running"].contains(stems.track[d].state))" : "")
        }
        return k
    }

    @ViewBuilder
    private var fittingRow: some View {
        let key = rowKey
        switch PerformFXRowCache.mode[key] {
        case 0?: row(compact: false, units: [0, 1])
        case 1?: row(compact: true, units: [0, 1])
        case 2?: row(compact: true, units: [min(max(tab, 0), 1)])
        default:
            ViewThatFits(in: .horizontal) {
                row(compact: false, units: [0, 1]).onAppear { PerformFXRowCache.record(key, 0) }
                row(compact: true, units: [0, 1]).onAppear { PerformFXRowCache.record(key, 1) }
                row(compact: true, units: [min(max(tab, 0), 1)]).onAppear { PerformFXRowCache.record(key, 2) }
            }
        }
    }

    private var toggleButton: some View {
        Button { withAnimation(Tokens.smooth) { toggleOpen() } } label: {
            HStack(spacing: 5) {
                Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 8, weight: .bold))
                Text(PerformFXS.beatFX).labelStyle(10, color: anyOn ? Tokens.hi : Tokens.muted, tracking: 1.6)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(open ? PerformFXS.collapse : PerformFXS.expand)
    }

    private var anyOn: Bool { fx.state.units.contains { $0.on } || fx.state.colour.kind != "off" && fx.state.colour.active.contains(true) }

    private var collapsedRow: some View {
        HStack(spacing: Tokens.s3) {
            toggleButton
            ForEach(0..<3, id: \.self) { u in
                let s = fx.unit(u)
                if s.on || u < 2 {
                    HStack(spacing: 4) {
                        Circle().fill(s.on ? Tokens.sign : Tokens.faint.opacity(0.5)).frame(width: 5, height: 5)
                        Text("\(PerformFXS.unitName(u)) \(PerformFXS.name(s.kind))").labelStyle(9.5, color: s.on ? Tokens.text : Tokens.faint, tracking: 1)
                        if s.on { Text("→ \(channelLabel(s.channel))\(s.part != 0 ? " · " + partsShort(s.part) : "")").font(Typo.mono(9.5)).foregroundStyle(Tokens.muted) }
                    }
                }
            }
            Spacer()
        }
    }

    private func row(compact: Bool, units: [Int]) -> some View {
        HStack(alignment: .center, spacing: compact ? 8 : 14) {
            toggleButton.fixedSize()
            if units.count == 1 {
                PerformDeckGroup {
                    ForEach(0..<2, id: \.self) { u in
                        PerformDeckButton(title: PerformFXS.unitName(u), lit: units[0] == u, role: .toggle,
                                          badge: fx.unit(u).on ? "circle.fill" : nil,
                                          help: PerformFXS.tabHelp(u), height: 24) { tab = u }
                    }
                }
                .fixedSize()
            }
            ForEach(units, id: \.self) { u in
                if u != units[0] { Hairline(.vertical).frame(height: 36) }
                unit(u, compact: compact, label: units.count > 1)
            }
            Hairline(.vertical).frame(height: 36)
            colour(compact: compact)
            if fx.unit(2).on {
                Hairline(.vertical).frame(height: 36)
                padBadge
            }
            Spacer(minLength: 0)
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    // MARK: one Beat FX unit

    private func unit(_ u: Int, compact: Bool, label: Bool = true) -> some View {
        let s = fx.unit(u)
        return HStack(spacing: 6) {
            if label { Text(PerformFXS.unitName(u)).labelStyle(9.5, color: s.on ? Tokens.sign : Tokens.faint, tracking: 1) }
            picker(u, s, compact: compact)
            beat(u, s, compact: compact)
            Knob("", value: Binding(get: { fx.unit(u).depth }, set: { fx.setDepth(u, $0) }), range: 0...1, defaultValue: 0.5,
                 size: 22, color: s.on ? Tokens.sign : Tokens.faint, help: PerformFXS.depthHelp) { "\(Int(($0 * 100).rounded()))" }
                .help(PerformFXS.depthHelp)
            PerformDeckButton(title: PerformFXS.on, lit: s.on, role: .toggle, help: PerformFXS.onHelp(u), width: 34, height: 24) { fx.toggle(u) }
            channels(u, s)
            parts(u, s, compact: compact)
        }
    }

    private func picker(_ u: Int, _ s: FXUnitState, compact: Bool) -> some View {
        Menu {
            ForEach(PerformFXS.kinds, id: \.self) { k in
                Button { fx.select(u, k) } label: {
                    if k == s.kind { Label(PerformFXS.name(k), systemImage: "checkmark") } else { Text(PerformFXS.name(k)) }
                }
            }
        } label: {
            Text(PerformFXS.name(s.kind)).font(Typo.label(10.5)).tracking(0.8).foregroundStyle(Tokens.text).lineLimit(1)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.visible)
        .frame(width: compact ? 84 : 104, alignment: .leading)
        .help(PerformFXS.pickHelp)
    }

    private func beat(_ u: Int, _ s: FXUnitState, compact: Bool) -> some View {
        let msMode = s.ms > 0
        let value = msMode ? "\(Int(s.ms.rounded()))" : PerformFXS.beatLabel(s.beats)
        return PerformDeckGroup {
            PerformDeckButton(icon: "chevron.left", help: PerformFXS.beatDownHelp, width: 20, height: 24) {
                if msMode { fx.setMs(u, max(1, NSEvent.modifierFlags.contains(.option) ? s.ms - 10 : s.ms / 2)) } else { fx.beatStep(u, -1) }
            }
            // Click the value: beats ⇄ free ms.
            Button {
                if msMode { fx.setBeats(u, s.beats) } else { fx.setMs(u, PerformFXModel.freeMs(s)) }
            } label: {
                Text(value).font(Typo.mono(10.5)).foregroundStyle(msMode ? PerformDeckInk.caution : s.on ? Tokens.hi : Tokens.text)
                    .frame(width: 38, height: 24).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(PerformFXS.clock(s) + "\n" + PerformFXS.msHelp)
            PerformDeckButton(icon: "chevron.right", help: PerformFXS.beatUpHelp, width: 20, height: 24) {
                if msMode { fx.setMs(u, min(4000, NSEvent.modifierFlags.contains(.option) ? s.ms + 10 : s.ms * 2)) } else { fx.beatStep(u, 1) }
            }
            if !compact {
                PerformDeckButton(title: PerformFXS.ms, lit: msMode, role: .toggle, help: PerformFXS.msHelp, width: 28, height: 24) {
                    if msMode { fx.setBeats(u, s.beats) } else { fx.setMs(u, PerformFXModel.freeMs(s)) }
                }
            }
        }
    }

    private func channels(_ u: Int, _ s: FXUnitState) -> some View {
        PerformDeckGroup {
            ForEach(0..<model.deckCount, id: \.self) { d in
                PerformDeckButton(title: performDeckLetter(d), lit: s.channel == d, role: .toggle,
                                  help: PerformFXS.channelHelp(performDeckLetter(d)), width: 22, height: 24) { fx.channel(u, d) }
            }
            PerformDeckButton(title: PerformFXS.master, lit: s.channel == FXChannel.master, role: .toggle, help: PerformFXS.masterHelp, width: 24, height: 24) {
                fx.channel(u, FXChannel.master)
            }
        }
    }

    /// Stem FX target: ALL or V / D / B / I; on a deck without stems, "Prepare stems" instead (the effect is held).
    @ViewBuilder
    private func parts(_ u: Int, _ s: FXUnitState, compact: Bool) -> some View {
        let d = s.channel
        let deckCh = d >= 0 && d < PerformModel.maxDecks
        let ready = deckCh && stems.deck[d].ready
        let refuse: String? = deckCh ? nil : PerformFXS.partMasterReason
        if s.part != 0 && deckCh && !ready {
            let busy = ["queued", "running"].contains(stems.track[d].state)
            let empty = model.trackIDs.indices.contains(d) && model.trackIDs[d] == nil
            HStack(spacing: 4) {
                PerformDeckButton(title: busy ? PerformFXS.preparing : PerformFXS.prepare, color: PerformDeckInk.caution,
                                  reason: empty ? PerformFXS.noTrack(performDeckLetter(d)) : nil,
                                  help: PerformFXS.needsStems(performDeckLetter(d)), height: 24) { stems.prepareDeck(d) }
                PerformDeckButton(icon: "xmark", help: PerformFXS.allHelp, width: 20, height: 24) { fx.part(u, 0) }
            }
            .fixedSize()
        } else if compact {
            Menu {
                Button(PerformFXS.all) { fx.part(u, 0) }
                ForEach(fxParts, id: \.0) { p in
                    Button { fx.part(u, s.part ^ p.0) } label: {
                        if s.part & p.0 != 0 { Label(fxPartName(p.0), systemImage: "checkmark") } else { Text(fxPartName(p.0)) }
                    }
                }
            } label: {
                Text(s.part == 0 ? PerformFXS.all : partsShort(s.part)).font(Typo.label(10)).foregroundStyle(s.part == 0 ? Tokens.muted : Tokens.hi)
            }
            .menuStyle(.borderlessButton)
            .frame(width: 46)
            .disabled(!deckCh)
            .help(refuse ?? PerformFXS.allHelp)
        } else {
            PerformDeckGroup {
                PerformDeckButton(title: PerformFXS.all, lit: s.part == 0, role: .toggle, help: PerformFXS.allHelp, width: 32, height: 24) { fx.part(u, 0) }
                ForEach(fxParts, id: \.0) { p in
                    PerformDeckButton(title: p.1, lit: s.part & p.0 != 0, role: .toggle, color: p.2, reason: refuse,
                                      help: PerformFXS.partHelp(fxPartName(p.0)), width: 20, height: 24) { fx.part(u, s.part ^ p.0) }
                }
            }
        }
    }

    // MARK: colour FX

    private func colour(compact: Bool) -> some View {
        let c = fx.state.colour
        return HStack(spacing: 6) {
            if !compact { Text(PerformFXS.colourFX).labelStyle(9.5, color: c.kind == "off" ? Tokens.faint : Tokens.cyan, tracking: 1) }
            Menu {
                ForEach(PerformFXS.colours, id: \.self) { k in
                    Button { fx.colourSelect(k) } label: {
                        if k == c.kind { Label(PerformFXS.colourName(k), systemImage: "checkmark") } else { Text(PerformFXS.colourName(k)) }
                    }
                }
                Divider()
                Button(PerformFXS.colourName("off")) { fx.colourSelect("off") }
            } label: {
                Text(PerformFXS.colourName(c.kind)).font(Typo.label(10.5)).foregroundStyle(c.kind == "off" ? Tokens.faint : Tokens.text).lineLimit(1)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.visible)
            .frame(width: compact ? 76 : 96, alignment: .leading)
            .help(PerformFXS.colourPick)
            ForEach(0..<model.deckCount, id: \.self) { d in
                VStack(spacing: 0) {
                    Knob("", value: Binding(get: { fx.state.colour.value.indices.contains(d) ? fx.state.colour.value[d] : 0.5 },
                                            set: { fx.colour(d, $0) }),
                         range: 0...1, defaultValue: 0.5, size: 22,
                         color: c.active.indices.contains(d) && c.active[d] ? Tokens.cyan : Tokens.faint,
                         help: PerformFXS.colourKnob(performDeckLetter(d))) { _ in performDeckLetter(d) }
                }
                .help(PerformFXS.colourKnob(performDeckLetter(d)))
                .disabled(c.kind == "off")
                .opacity(c.kind == "off" ? 0.45 : 1)
            }
        }
    }

    private var padBadge: some View {
        let s = fx.unit(2)
        return HStack(spacing: 4) {
            Circle().fill(Tokens.sign).frame(width: 5, height: 5)
            Text("\(PerformFXS.pad) \(PerformFXS.name(s.kind)) \(PerformFXS.beatLabel(s.beats)) → \(channelLabel(s.channel))")
                .labelStyle(9.5, color: Tokens.text, tracking: 0.8)
        }
        .fixedSize()
    }

    // MARK: why

    private var whyText: some View {
        let s = fx.unit(fx.focus)
        let text: String
        if fx.focusColour {
            text = "\(PerformFXS.colourFX) \(PerformFXS.colourName(fx.state.colour.kind)): \(PerformFXS.colourWhy(fx.state.colour.kind))"
        } else if s.needs_stems && s.channel >= 0 && s.channel < PerformModel.maxDecks {
            text = PerformFXS.needsStems(performDeckLetter(s.channel))
        } else {
            let target = s.part != 0 && s.channel >= 0 && s.channel < PerformModel.maxDecks ? "\(channelLabel(s.channel)) · \(partsLong(s.part))" : channelLabel(s.channel)
            text = "\(PerformFXS.unitName(fx.focus)) \(PerformFXS.name(s.kind)) → \(target) · \(PerformFXS.clock(s)). \(PerformFXS.why(s.kind))"
        }
        return Text(text).font(Typo.label(10.5, .regular)).foregroundStyle(s.needs_stems && !fx.focusColour ? PerformDeckInk.caution : Tokens.muted)
            .lineLimit(1).truncationMode(.tail)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func channelLabel(_ c: Int) -> String { !FXChannel.isDeck(c) ? L("perform.fx.masterLong", en: "MASTER") : performDeckLetter(c) }
    private func partsShort(_ p: Int) -> String { fxParts.filter { p & $0.0 != 0 }.map(\.1).joined(separator: "·") }
    private func partsLong(_ p: Int) -> String { fxParts.filter { p & $0.0 != 0 }.map { fxPartName($0.0) }.joined(separator: " + ") }
}

extension PerformFXModel {
    /// [swperf] Beats → free ms keeps the length: the running time, or (unit off: the engine reports 0, and a click set
    /// 1 ms) the beats at the unit's tempo, else the tempo of the deck you're hearing, else 120.
    static func freeMs(_ s: FXUnitState) -> Double { freeMs(s, heard: PerformModel.shared.matchReference?.bpm) }
    static func freeMs(_ s: FXUnitState, heard: Double?) -> Double {
        if s.time_ms >= 1 { return s.time_ms.rounded() }
        let bpm = s.bpm > 0 ? s.bpm : (heard ?? 120)
        return min(max((abs(s.beats) * 60_000 / max(bpm, 1)).rounded(), 1), PerformFXS.maxMs(s.kind))
    }
}
