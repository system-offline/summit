import Foundation
import SummitKit
import SummitUI
import SwiftUI

// [rows] The Generate sheet's Effects rows (perform/lighting/src/rows.rs; Lighting settings review 2026-12-20):
// one Auto / On / Off per family of light you see, so every light on the rig comes from exactly one row. Also:
// the mapping of params saved before the rows onto the new controls, the one rule for what is remembered, and the
// one-time reset of the remembered settings (reversible).

/// `GenParams.rows` (rows.rs `EffectRows`): "auto" | "on" | "off" each; Big moments also "hand" (Expert picks).
struct LightEffectRows: Codable, Equatable, Sendable {
    var chases = "auto"
    var pulses = "auto"
    var moves = "auto"
    var bars = "auto"
    var builds = "auto"
    var blackout = "auto"
    var accents = "off"
    var moments = "auto"

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        let def = LightEffectRows()
        chases = try c.decodeIfPresent(String.self, forKey: .chases) ?? def.chases
        pulses = try c.decodeIfPresent(String.self, forKey: .pulses) ?? def.pulses
        moves = try c.decodeIfPresent(String.self, forKey: .moves) ?? def.moves
        bars = try c.decodeIfPresent(String.self, forKey: .bars) ?? def.bars
        builds = try c.decodeIfPresent(String.self, forKey: .builds) ?? def.builds
        blackout = try c.decodeIfPresent(String.self, forKey: .blackout) ?? def.blackout
        accents = try c.decodeIfPresent(String.self, forKey: .accents) ?? def.accents
        moments = try c.decodeIfPresent(String.self, forKey: .moments) ?? def.moments
    }

    subscript(_ r: LightRow) -> String {
        get {
            switch r {
            case .chases: chases
            case .pulses: pulses
            case .moves: moves
            case .bars: bars
            case .builds: builds
            case .blackout: blackout
            case .accents: accents
            case .moments: moments
            }
        }
        set {
            switch r {
            case .chases: chases = newValue
            case .pulses: pulses = newValue
            case .moves: moves = newValue
            case .bars: bars = newValue
            case .builds: builds = newValue
            case .blackout: blackout = newValue
            case .accents: accents = newValue
            case .moments: moments = newValue
            }
        }
    }
}

/// The rows, in the sheet's order (rows.rs `Row`).
enum LightRow: String, CaseIterable, Identifiable, Sendable {
    case chases, pulses, moves, bars, builds, blackout, accents, moments
    var id: String { rawValue }

    @MainActor var name: String {
        switch self {
        case .chases: L("lr.chases", en: "Chases")
        case .pulses: L("lr.pulses", en: "Pulses")
        case .moves: L("lr.moves", en: "Sweeps & moves")
        case .bars: L("lr.bars", en: "Along the bars")
        case .builds: L("lr.builds", en: "Builds")
        case .blackout: L("lr.blackout", en: "Blackout before drop")
        case .accents: L("lr.accents", en: "Accents")
        case .moments: L("lr.moments", en: "Big moments")
        }
    }

    /// Where it shows: W = wedges, B = bars.
    var whereShown: String {
        switch self {
        case .moves, .accents: "W B"
        case .bars: "B"
        default: "W B"
        }
    }

    @MainActor var about: String {
        switch self {
        case .chases: L("lr.chases.h", en: "lights stepping fixture to fixture on the beat")
        case .pulses: L("lr.pulses.h", en: "the whole rig hitting with the kick")
        case .moves: L("lr.moves.h", en: "ping-pong, comet, centre out… across the rig, and the fills at phrase ends")
        case .bars: L("lr.bars.h", en: "anything running up or down a bar. Off: each bar lights whole, one colour")
        case .builds: L("lr.builds.h", en: "chase speeds up into the drop, strobe ramp, wash to white")
        case .blackout: L("lr.blackout.h", en: "one dark beat, then the drop")
        case .accents: L("lr.accents.h", en: "single hits on vocal chops, stabs, risers, impacts")
        case .moments: L("lr.moments.h", en: "rare one-off gestures picked per track: drop to darkness, frozen flashes…")
        }
    }

    /// The settings this row replaces (their old names, for the tooltip and the effects guide).
    @MainActor var oldNames: String {
        switch self {
        case .chases: L("lr.chases.o", en: "Was: the motif's chase / run / alternate looks (Movement)")
        case .pulses: L("lr.pulses.o", en: "Was: the motif's pulse looks (Movement)")
        case .moves: L("lr.moves.o", en: "Was: Motion (its moves), Mirror sweeps, phrase-end fills")
        case .bars: L("lr.bars.o", en: "Was: Pixel effects, Pixel patterns, Pattern variety, Waterfall / Bar sweeps / Glitter")
        case .builds: L("lr.builds.o", en: "Was: Build drama, Roll into the drop, the build strobe")
        case .blackout: L("lr.blackout.o", en: "Was: Blackout on the beat before each drop")
        case .accents: L("lr.accents.o", en: "Was: Accent punctuation (an Ideas chip)")
        case .moments: L("lr.moments.o", en: "Was: Ideas (Listening Dark, Zoetrope Accents, Ganzfeld Drift, Data Scroll…)")
        }
    }

    /// The row a timeline lane (`show.blocks[].block`) or an idea belongs to (rows.rs `row_of_lane`).
    static func of(lane id: String) -> LightRow? {
        if id == "motion_roll" || id == "build" { return .builds }
        if id.hasPrefix("motion_") || id == "pair_sweeps" { return .moves }
        if id.hasPrefix("pixel") { return .bars }
        if id == "accent_punct" || id == "accents" { return .accents }
        if ["leitmotif", "emotional_temperature"].contains(id) { return nil }   // colour foundations: Colours
        return .moments
    }
}

/// Plain names for the Big moments (the research names stay in the tooltip and the effects guide).
enum LightMomentNames {
    static let plain: [String: String] = [
        "listening_dark": "Drop to darkness", "zoetrope": "Frozen flashes", "data_scroll": "Rhythm ticker",
        "physics_body": "Kicked ball of light", "ganzfeld": "Slow colour drift", "earned_colour": "White until the drop",
        "slow_sheet": "Slow sheet of light", "unfurl": "Lights switch on one by one", "compression": "Closing in",
        "single_source": "One light alone", "note_lights": "A light per note", "freeze": "Freeze frame",
        "pianissimo": "Hush before the drop", "timbre_light": "Light follows the sound's texture",
        "contrast": "Colour against colour", "afterimage": "Afterimage", "leitmotif": "Colour theme per section",
        "emotional_temperature": "Warm and cool with the harmony", "pixel_patterns": "Bar patterns",
        "pixel_waterfall": "Waterfall", "pixel_sweeps": "Bar sweeps", "pixel_glitter": "Glitter",
        "pair_sweeps": "Mirror sweeps", "accent_punct": "Accents",
    ]
    @MainActor static func name(_ id: String, research: String? = nil) -> String {
        if let p = plain[id] { return L("lm.\(id)", en: p) }
        return research ?? id
    }
}

// MARK: - params: the new controls

extension LightGenParams {
    /// The feel's own values (to show "N changes from Club" and dots on the moved controls).
    var feelChanges: [String] {
        let f = Self.preset(style)
        var out: [String] = []
        if abs(movement - f.movement) > 0.005 { out.append("busy") }
        if abs(strobe - f.strobe) > 0.005 { out.append("flash") }
        if abs(intensity - f.intensity) > 0.005 { out.append("brightness") }
        if abs(chase_speed - f.chase_speed) > 0.005 { out.append("chase") }
        if abs(build_drama - f.build_drama) > 0.005 { out.append("build") }
        if dark_intro != f.dark_intro { out.append("dark") }
        if Self.changeBucket(colour_variety) != Self.changeBucket(f.colour_variety) { out.append("change") }
        let r = rows ?? LightEffectRows()
        for row in LightRow.allCases where r[row] != LightEffectRows()[row] { out.append(row.rawValue) }
        return out
    }

    /// How often colours change: "track" | "section" | "phrase" (generate.rs thresholds 0.2 / 0.75).
    static func changeBucket(_ v: Double) -> String { v < 0.2 ? "track" : v < 0.75 ? "section" : "phrase" }
    static func changeValue(_ b: String) -> Double { b == "track" ? 0.1 : b == "phrase" ? 0.85 : 0.5 }

    /// The Colours picker's value: "auto", "scheme:<id>" or "palette:<name>" (one picker, nothing silently
    /// cancels the other).
    var colours: String {
        get {
            if palette != "auto" { return "palette:" + palette }
            if scheme != "auto" && scheme != "off" { return "scheme:" + scheme }
            return "auto"
        }
        set {
            if newValue.hasPrefix("palette:") { palette = String(newValue.dropFirst(8)); scheme = "off" }
            else if newValue.hasPrefix("scheme:") { scheme = String(newValue.dropFirst(7)); palette = "auto" }
            else { scheme = "auto"; palette = "auto" }
        }
    }

    /// A new feel: its preset, keeping the Effects rows, the colours and the variation you chose.
    func withFeel(_ s: String) -> LightGenParams {
        var q = Self.preset(s)
        q.rows = rows ?? LightEffectRows()
        q.palette = palette; q.scheme = scheme; q.colorset = colorset
        q.seed = seed; q.locks = locks
        q.accents = accents
        q.motion.off = motion.off
        return q
    }

    /// The feel's preset with every Effects row on Auto (what "Reset" and the migration give).
    static func fresh(_ s: String = "club") -> LightGenParams {
        var q = preset(s)
        q.rows = LightEffectRows()
        return q
    }

    /// Params saved before the rows, mapped onto the new controls (Lighting settings review › Migration):
    /// Palette becomes the Colours choice; Movement and Boldness become Busy (the higher); Pixel effects plus the
    /// pixel amount become Along the bars (Off stays Off, an amount of 0 is Off); Motion off and its switched-off
    /// moves carry over; hand-picked blocks become the Expert picks.
    mutating func adoptLegacy(_ saved: [String: Any]) {
        guard rows == nil else { return }
        var r = LightEffectRows()
        let f = Self.preset(style)
        let ideasMode = ((saved["ideas"] as? [String: Any])?["mode"] as? String) ?? ideas.mode
        if ideasMode == "auto" { movement = max(movement, ideas.boldness) }
        // colours: an explicit palette wins (it did silently before); it is now the visible choice
        if palette != "auto" { scheme = "off" }
        let pxFx = ((saved["spatial"] as? [String: Any])?["pixel_fx"] as? String) ?? spatial.pixel_fx
        if pxFx == "off" || pixels.amount == 0 { r.bars = "off" } else if pxFx == "on" { r.bars = "on" }
        pixels = LightPixelStyle()
        if motion.mode == "off" { r.moves = "off" }
        if build_drama <= 0 { r.builds = "off" }
        if blackout_before_drop != f.blackout_before_drop { r.blackout = blackout_before_drop ? "on" : "off" }
        if ideas.with.contains("accent_punct") { r.accents = "on" }
        if ideasMode == "manual" && (!blocks.isEmpty || !blocks2.isEmpty) { r.moments = "hand" } else { ideas.mode = "auto" }
        ideas.boldness = 0.5
        rows = r
    }

    /// Hand-picked blocks in use (the Expert window; the sheet shows a banner).
    var usesHandPicked: Bool { rows?.moments == "hand" }
}

// MARK: - what is remembered: one rule

/// Regenerate opens with that show's settings and changes only that show; new shows use your defaults; the
/// defaults change only when "Use these for every new show" is ticked (or by "Never use it" on the timeline).
/// Cancel and merely opening the sheet never change them.
@MainActor struct LightSettingsStore {
    let d: UserDefaults
    static let key = "light.params"

    init(_ d: UserDefaults = .standard) { self.d = d }

    /// The defaults for new shows (always with rows).
    func load() -> LightGenParams {
        var p = d.data(forKey: Self.key).flatMap(LightGenParams.restore) ?? .fresh()
        if p.rows == nil { p.rows = LightEffectRows() }
        return p
    }

    func save(_ p: LightGenParams) {
        var keep = p
        keep.ideas.with = []   // added ideas are for one generation only; "Never use it" (ideas.without) stays
        keep.locks = LightLocks()                        // locks belong to the show
        keep.ideas.recent = []; keep.ideas.recent_schemes = []; keep.ideas.recent_motifs = []
        if let data = try? JSONEncoder().encode(keep) { d.set(data, forKey: Self.key) }
    }

    /// Where the sheet starts: the show's own settings (mapped onto the new controls), else the defaults.
    func sheetStart(stored: LightStoredVariation?, defaults: LightGenParams, generatedStyle: String?) -> LightGenParams {
        if let st = stored {
            var p = st.params
            p.seed = st.seed
            p.ideas.with = []; p.ideas.without = []
            if p.rows == nil { p.rows = LightEffectRows() }
            return p
        }
        var p = defaults
        if let s = generatedStyle, s != p.style, LightGenParams.styles.contains(s) { p = p.withFeel(s) }
        p.locks = LightLocks()
        return p
    }
}

// MARK: - one-time reset of the remembered settings (2026-12-20, approved by the user)

/// On the first launch with the Effects rows, the remembered generation settings ("light.params", the Pixel
/// effects and Motion switches remembered on their own) go back once to the Club feel with every row on Auto.
/// The old values are kept ("light.rows.backup") so Undo in the toast brings them back. Saved shows are untouched.
@MainActor enum LightSettingsMigration {
    static let doneKey = "light.rows.migrated"
    static let backupKey = "light.rows.backup"
    static let toastKey = "light.rows.toast"
    static let keys = ["light.params", "light.pixelFx", "light.motion.mode", "light.motion.off"]

    /// Runs once. Returns true when it reset something (the toast is then pending).
    @discardableResult static func run(_ d: UserDefaults = .standard) -> Bool {
        guard !d.bool(forKey: doneKey) else { return false }
        d.set(true, forKey: doneKey)
        var backup: [String: Any] = [:]
        for k in keys { if let v = d.object(forKey: k) { backup[k] = v } }
        guard !backup.isEmpty else { return false }   // a fresh install: nothing to reset
        d.set(backup, forKey: backupKey)
        let safe = d.bool(forKey: "light.accents.safe")   // photosensitive-safe is a safety choice: it stays
        var p = LightGenParams.fresh()
        p.accents.safe = safe
        LightSettingsStore(d).save(p)
        for k in keys where k != "light.params" { d.removeObject(forKey: k) }
        d.set(true, forKey: toastKey)
        return true
    }

    /// What the reset replaced, in a line ("Cool colours, hand-picked ideas: Data Scroll, Leitmotif").
    static func summary(_ d: UserDefaults = .standard) -> String? {
        guard let b = d.dictionary(forKey: backupKey), let data = b["light.params"] as? Data,
              let old = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        var parts: [String] = []
        if let pal = old["palette"] as? String, pal != "auto" { parts.append(L("lmig.pal", en: "{p} colours", ["p": LightNames.palette(pal)])) }
        let ideas = old["ideas"] as? [String: Any]
        let blocks = Array(((old["blocks"] as? [String: Any]) ?? [:]).keys) + Array(((old["blocks2"] as? [String: Any]) ?? [:]).keys)
        if (ideas?["mode"] as? String) == "manual" || (ideas == nil && !blocks.isEmpty), !blocks.isEmpty {
            parts.append(L("lmig.hand", en: "hand-picked ideas ({n})", ["n": blocks.count]))
        }
        if let s = (old["spatial"] as? [String: Any])?["pixel_fx"] as? String, s == "off" { parts.append(L("lmig.px", en: "Pixel effects Off")) }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }

    /// Undo: the old values back, exactly as they were (mapped onto the new controls when read).
    static func undo(_ d: UserDefaults = .standard) {
        guard let b = d.dictionary(forKey: backupKey) else { return }
        for k in keys { if let v = b[k] { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }
    }

    /// The toast, once, when the app has its toasts (LightModel.attach).
    static func takeToast(_ d: UserDefaults = .standard) -> Bool {
        guard d.bool(forKey: toastKey) else { return false }
        d.removeObject(forKey: toastKey)
        return true
    }
}
