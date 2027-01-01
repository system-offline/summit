// [colorsets] Global 1–8 slot Show Palette, live Override toggle, ephemeral "New Pair" generator,
// and Save-to-Slot workflow (perform/LIGHTING_COLORSETS.md, perform/ffi/src/lighting_colorsets.rs).
//
// - `LColorSets`: global Show Palette (1–8 main+secondary pairs in colorsets.json), Override toggle
//   (remembers last active slot or live pair), live pair sampler + Save to Slot, undo/redo.
// - `LShowPalettePopover`: live performance popover anchored to the Lighting control bar.
// - `LColorThemeTag`: timeline tag for the active saved slot or ephemeral live pair.
// - `LColorSetPicker`: the Generate sheet's "Color set" row.
// - `LColorSetEditor`: full multi-set editor overlay (undoable, up to 8 pairs per set).
import AppKit
import PerformEngine
import SummitUI
import SwiftUI

@MainActor @Observable
final class LColorSets {
    static let shared = LColorSets()
    static let maxSlots = 8

    private(set) var sets: [Lighting.ColorSet] = []
    private(set) var pool: [Lighting.PoolColor] = []
    private(set) var loaded = false
    /// The night's set and theme ("" = no override / song colors; "live" = ephemeral live pair).
    private(set) var activeSet: String
    private(set) var activeTheme: String
    /// Current ephemeral live pair (generated via "New Pair" during performance; not yet saved to a slot).
    private(set) var livePair: Lighting.SampledColorPair?
    /// Remembered last override target so toggling Override OFF -> ON restores cleanly.
    private var lastSavedSet: String
    private var lastSavedTheme: String
    private var lastLivePair: Lighting.SampledColorPair?
    @ObservationIgnored private let defaults: UserDefaults
    private var fallbackSeq: UInt64 = 1
    /// True when `inject(...)` seeded test state so tests never mutate disk or live UserDefaults.
    private var injected = false

    /// Starts with what was playing when the app was last used, a New Pair included. `defaults`: tests pass their own.
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        activeSet = defaults.string(forKey: "light.colorset") ?? ""
        activeTheme = defaults.string(forKey: "light.colortheme") ?? ""
        lastSavedSet = defaults.string(forKey: "light.colorset.lastSet") ?? ""
        lastSavedTheme = defaults.string(forKey: "light.colorset.lastTheme") ?? ""
        lastLivePair = defaults.data(forKey: "light.colorset.livePair").flatMap { try? JSONDecoder().decode(Lighting.SampledColorPair.self, from: $0) }
        if activeSet == "live" {
            livePair = lastLivePair
            if livePair == nil { activeSet = ""; activeTheme = "" } else { activeTheme = "live_pair" }
        }
    }

    /// The editor overlay (in place over the Lighting screen; Esc or click outside closes it).
    var editorOpen = false
    var editorSelection: String?
    /// Variant files on disk (bytes, files): the editor's footer.
    private(set) var disk: (bytes: Int, files: Int) = (0, 0)
    /// Per deck, the variant in play ("stored" / "generated" / "derived" / "pending") and the fade.
    private(set) var decks: [Lighting.ColorSetStatus.Deck] = []
    /// How the rig makes each colour, by "r,g,b".
    private(set) var inks: [String: Lighting.ColorInk] = [:]
    private var undoStack: [[Lighting.ColorSet]] = []
    private var redoStack: [[Lighting.ColorSet]] = []
    var canUndo: Bool { !undoStack.isEmpty }
    var canRedo: Bool { !redoStack.isEmpty }

    // MARK: derived state

    /// The 20 curated rig-tested club colours (from Rust engine when available, with built-in fallback).
    var availablePool: [Lighting.PoolColor] { pool.isEmpty ? Self.fallbackPool : pool }

    /// The primary global Show Palette (backed by the first ColorSet in `colorsets.json`, 1–8 pairs).
    var showPalette: Lighting.ColorSet { sets.first ?? Self.defaultShowPalette() }

    /// The 1–8 saved pairs in the global Show Palette.
    var paletteSlots: [Lighting.ColorTheme] { Array(showPalette.themes.prefix(Self.maxSlots)) }

    var currentSet: Lighting.ColorSet? { sets.first { $0.id == activeSet } }
    var currentTheme: Lighting.ColorTheme? { currentSet?.themes.first { $0.id == activeTheme } }

    /// True whenever a global colour override is active (either a saved Show Palette slot or an ephemeral Live Pair).
    var overrideEnabled: Bool {
        get { !activeSet.isEmpty || livePair != nil }
        set { setOverrideEnabled(newValue) }
    }

    /// True when an ephemeral, unsaved "New Pair" override is playing live.
    var isLivePairActive: Bool { livePair != nil && activeSet == "live" }

    /// 0-based index of the currently active slot inside `paletteSlots`, if a saved slot from the Show Palette is active.
    var activeSlotIndex: Int? {
        guard !isLivePairActive, let p = sets.first, activeSet == p.id else { return nil }
        return p.themes.prefix(Self.maxSlots).firstIndex(where: { $0.id == activeTheme })
    }

    /// Active override `[main, secondary]` RGB pair (nil when Override is OFF).
    var activePairColors: (main: [Int], secondary: [Int])? {
        if let lp = livePair { return (lp.main.rgb, lp.secondary.rgb) }
        if let t = currentTheme { return Self.pairColors(t) }
        return nil
    }

    /// Human-readable active override name (nil when Override is OFF).
    var activeDisplayName: String? {
        if let lp = livePair { return lp.name }
        if let t = currentTheme { return t.name }
        return nil
    }

    /// Perform's engine when it runs, else the generation worker (editing works with lighting off).
    private func withLighting<T>(_ f: (Lighting) throws -> T) -> T? {
        if let e = PerformModel.shared.engine { return try? f(e.lighting) }
        let m = LightModel.shared
        guard let w = try? m.acquireWorker() else { return nil }
        defer { m.releaseWorker() }
        return try? f(w.lighting)
    }

    func load() {
        injected = false
        let fetchedPool = withLighting { $0.colorPool() } ?? []
        if !fetchedPool.isEmpty { pool = fetchedPool }
        guard let l = withLighting({ $0.colorSets() }), let list = l else { return }
        sets = list.sets
        if let d = list.disk { disk = (d.bytes, d.files) }
        loaded = true
        if let why = list.damaged {
            LightModel.shared.app?.toasts.error(L("light.cs.damaged", en: "Your saved color sets couldn't be read, so the example is shown. The file is kept: a save moves it to colorsets.damaged.json. ({e})", ["e": why]))
        }
        if let act = list.active, act.set == "live", let cols = act.colors, cols.count >= 2 {
            let main = poolColor(forRGB: cols[0]) ?? Lighting.PoolColor(id: "custom_main", name: "Main", rgb: cols[0])
            let sec = poolColor(forRGB: cols[1]) ?? Lighting.PoolColor(id: "custom_sec", name: "Secondary", rgb: cols[1], role_main: false)
            let pair = Lighting.SampledColorPair(main: main, secondary: sec, name: act.name ?? "\(main.name) + \(sec.name)")
            livePair = pair
            lastLivePair = pair
            activeSet = "live"
            activeTheme = "live_pair"
        } else if !activeSet.isEmpty && activeSet != "live" {
            // a set or theme that is gone: no colour set
            if currentSet == nil { choose(nil) }
            else if currentTheme == nil, let t = currentSet?.themes.first { pick(t.id) }
        }
        fetchInks()
    }

    func ensureLoaded() { if !loaded { load() } }

    /// Tests: these sets and this choice, without the engine or the defaults.
    func inject(_ sets: [Lighting.ColorSet], set: String, theme: String) {
        self.sets = sets
        loaded = true
        injected = true
        livePair = nil
        lastLivePair = nil
        activeSet = set
        activeTheme = theme
        if !set.isEmpty && set != "live" {
            lastSavedSet = set
            lastSavedTheme = theme
        }
    }

    // MARK: Override toggle & slot selection

    /// Toggle global colour override ON or OFF. Turning OFF returns every deck to its own song colors while
    /// remembering the last-used slot or live pair; turning ON restores it cleanly (or activates Slot 1).
    func setOverrideEnabled(_ enabled: Bool) {
        if !enabled {
            if let lp = livePair {
                lastLivePair = lp
            } else if !activeSet.isEmpty && activeSet != "live" {
                lastSavedSet = activeSet
                lastSavedTheme = activeTheme
            }
            livePair = nil
            activeSet = ""
            activeTheme = ""
            remember()
            send()
            return
        }
        guard !overrideEnabled else { return }
        ensureLoaded()
        if let lp = lastLivePair {
            livePair = lp
            activeSet = "live"
            activeTheme = "live_pair"
            remember()
            sendLivePair(lp)
            return
        }
        if !lastSavedSet.isEmpty,
           let s = sets.first(where: { $0.id == lastSavedSet }),
           let t = s.themes.first(where: { $0.id == lastSavedTheme }) ?? s.themes.first {
            livePair = nil
            activeSet = s.id
            activeTheme = t.id
            remember()
            send()
            return
        }
        ensurePalettePersisted()
        if let p = sets.first, let t = p.themes.first {
            livePair = nil
            activeSet = p.id
            activeTheme = t.id
            lastSavedSet = p.id
            lastSavedTheme = t.id
            remember()
            send()
        }
    }

    /// Activate slot `index` (0..<8) of the global Show Palette immediately, enabling Override.
    func selectSlot(at index: Int) {
        ensureLoaded()
        ensurePalettePersisted()
        guard let p = sets.first, index >= 0, index < min(p.themes.count, Self.maxSlots) else { return }
        livePair = nil
        lastLivePair = nil
        activeSet = p.id
        activeTheme = p.themes[index].id
        lastSavedSet = activeSet
        lastSavedTheme = activeTheme
        remember()
        send()
    }

    /// Choose a set (its first theme plays) or none (Override OFF).
    func choose(_ id: String?) {
        let s = id.flatMap { i in sets.first { $0.id == i } }
        if s == nil {
            if let lp = livePair { lastLivePair = lp }
            else if !activeSet.isEmpty && activeSet != "live" {
                lastSavedSet = activeSet
                lastSavedTheme = activeTheme
            }
        } else {
            lastLivePair = nil
        }
        livePair = nil
        activeSet = s?.id ?? ""
        activeTheme = s?.themes.first?.id ?? ""
        if !activeSet.isEmpty {
            lastSavedSet = activeSet
            lastSavedTheme = activeTheme
        }
        remember()
        send()
    }

    /// Play one of the active set's themes (crossfades every deck over two bars).
    func pick(_ themeID: String) {
        guard currentSet?.themes.contains(where: { $0.id == themeID }) == true else { return }
        livePair = nil
        lastLivePair = nil
        activeTheme = themeID
        lastSavedSet = activeSet
        lastSavedTheme = activeTheme
        remember()
        send()
    }

    /// ⌥⌘1 … ⌥⌘8: the active set's themes by position; with a New Pair playing or the override off, the Show Palette's
    /// slots (which turns the override on, as clicking the slot does).
    func pick(index: Int) {
        ensureLoaded()
        guard let s = currentSet else { selectSlot(at: index); return }
        guard index >= 0, index < s.themes.count else { return }
        pick(s.themes[index].id)
    }

    // MARK: Live "New Pair" generator & Save to Slot

    /// Generate a fresh compatible 1 main + 1 secondary club pair, turn Override ON, and apply it live
    /// with smooth beat crossfade without modifying `colorsets.json`.
    @discardableResult
    func generateNewPair() -> Lighting.SampledColorPair {
        ensureLoaded()
        let avoid = currentAvoidIds()
        let sampled: Lighting.SampledColorPair = (injected ? nil : (withLighting {
            $0.sampleColorPair(seed: nil, avoidMain: avoid.main, avoidSecondary: avoid.secondary)
        } ?? nil)) ?? sampleFallbackPair(avoidMain: avoid.main, avoidSecondary: avoid.secondary)
        livePair = sampled
        lastLivePair = sampled
        activeSet = "live"
        activeTheme = "live_pair"
        remember()
        sendLivePair(sampled)
        if !injected { fetchInks(extra: [sampled.main.rgb, sampled.secondary.rgb]) }
        return sampled
    }

    /// Save the current ephemeral `livePair` into the global Show Palette (`slotIndex == nil` appends to
    /// the next open slot when `< 8`, or overwrites a chosen `0..<8` slot), persist via `colorsets.save`,
    /// and activate that saved slot.
    func saveLivePairToSlot(_ slotIndex: Int? = nil) {
        guard let lp = livePair else { return }
        var all = sets.isEmpty ? [Self.defaultShowPalette()] : sets
        var palette = all[0]
        let newTheme = Lighting.ColorTheme(id: "", name: lp.name, colors: [lp.main.rgb, lp.secondary.rgb])
        let targetIndex: Int
        if let idx = slotIndex, (0..<Self.maxSlots).contains(idx) {
            if idx < palette.themes.count {
                palette.themes[idx] = newTheme
                targetIndex = idx
            } else {
                palette.themes.append(newTheme)
                targetIndex = palette.themes.count - 1
            }
        } else if palette.themes.count < Self.maxSlots {
            palette.themes.append(newTheme)
            targetIndex = palette.themes.count - 1
        } else {
            palette.themes[Self.maxSlots - 1] = newTheme
            targetIndex = Self.maxSlots - 1
        }
        all[0] = palette
        guard save(all) else { return }   // the pair plays on, unsaved
        livePair = nil
        lastLivePair = nil
        if let savedSet = sets.first, !savedSet.themes.isEmpty {
            let clamped = min(targetIndex, savedSet.themes.count - 1)
            activeSet = savedSet.id
            activeTheme = savedSet.themes[clamped].id
            lastSavedSet = activeSet
            lastSavedTheme = activeTheme
            remember()
            send()
        }
    }

    // MARK: Show Palette 1–8 slot editing

    /// Add a new 2-colour slot (up to 8) to the global Show Palette. Defaults to a freshly sampled club pair.
    @discardableResult
    func addPaletteSlot(main: [Int]? = nil, secondary: [Int]? = nil, name: String? = nil) -> Int? {
        var all = sets.isEmpty ? [Self.defaultShowPalette()] : sets
        guard all[0].themes.count < Self.maxSlots else { return nil }
        let pair: (main: [Int], secondary: [Int], name: String)
        if let m = main, let s = secondary {
            pair = (m, s, name ?? autoPairName(main: m, secondary: s))
        } else {
            let sampled: Lighting.SampledColorPair = (withLighting {
                $0.sampleColorPair(seed: nil, avoidMain: nil, avoidSecondary: nil)
            } ?? nil) ?? sampleFallbackPair(avoidMain: nil, avoidSecondary: nil)
            pair = (sampled.main.rgb, sampled.secondary.rgb, name ?? sampled.name)
        }
        all[0].themes.append(Lighting.ColorTheme(id: "", name: pair.name, colors: [pair.main, pair.secondary]))
        let idx = all[0].themes.count - 1
        guard save(all) else { return nil }
        return min(idx, max(0, (sets.first?.themes.count ?? 1) - 1))
    }

    /// Update a Show Palette slot's main/secondary colours (strictly 2 colours) and/or name.
    func updatePaletteSlot(at index: Int, main: [Int]? = nil, secondary: [Int]? = nil, name: String? = nil) {
        var all = sets.isEmpty ? [Self.defaultShowPalette()] : sets
        guard index >= 0, index < all[0].themes.count else { return }
        let old = all[0].themes[index]
        let oldPair = Self.pairColors(old)
        let nextMain = main ?? oldPair.main
        let nextSec = secondary ?? oldPair.secondary
        let autoOld = autoPairName(main: oldPair.main, secondary: oldPair.secondary)
        let nextName: String
        if let explicit = name?.trimmingCharacters(in: .whitespaces), !explicit.isEmpty {
            nextName = explicit
        } else if (main != nil || secondary != nil) && (old.name.isEmpty || old.name == autoOld || old.name.contains(" + ")) {
            nextName = autoPairName(main: nextMain, secondary: nextSec)
        } else {
            nextName = old.name
        }
        all[0].themes[index].colors = [nextMain, nextSec]
        all[0].themes[index].name = nextName
        save(all)
    }

    /// Swap a slot's Main and Secondary colours.
    func swapPaletteSlotColors(at index: Int) {
        let slots = paletteSlots
        guard index >= 0, index < slots.count else { return }
        let p = Self.pairColors(slots[index])
        updatePaletteSlot(at: index, main: p.secondary, secondary: p.main)
    }

    /// Remove a slot from the global Show Palette (keeps at least 1 slot). The rig keeps its colors: the slot in use
    /// plays on as an unsaved pair.
    func removePaletteSlot(at index: Int) {
        var all = sets.isEmpty ? [Self.defaultShowPalette()] : sets
        guard all[0].themes.count > 1, index >= 0, index < all[0].themes.count else { return }
        if index == activeSlotIndex {
            let p = Self.pairColors(all[0].themes[index])
            func color(_ rgb: [Int], main: Bool) -> Lighting.PoolColor {
                poolColor(forRGB: rgb) ?? Lighting.PoolColor(id: main ? "custom_main" : "custom_sec", name: colorName(forRGB: rgb), rgb: rgb, role_main: main)
            }
            let pair = Lighting.SampledColorPair(main: color(p.main, main: true), secondary: color(p.secondary, main: false), name: all[0].themes[index].name)
            livePair = pair
            lastLivePair = pair
            activeSet = "live"
            activeTheme = "live_pair"
            remember()
            sendLivePair(pair)
        }
        all[0].themes.remove(at: index)
        save(all)
    }

    private func ensurePalettePersisted() {
        if sets.isEmpty { save([Self.defaultShowPalette()], undoable: false) }
    }

    // MARK: Persistence & engine sync

    private func remember() {
        guard !LightModel.isSnapshot, !injected || defaults !== UserDefaults.standard else { return }
        defaults.set(activeSet, forKey: "light.colorset")
        defaults.set(activeSet == "live" ? "" : activeTheme, forKey: "light.colortheme")
        defaults.set(lastSavedSet, forKey: "light.colorset.lastSet")
        defaults.set(lastSavedTheme, forKey: "light.colorset.lastTheme")
        // The pair playing, or the one Override brings back
        defaults.set((livePair ?? lastLivePair).flatMap { try? JSONEncoder().encode($0) }, forKey: "light.colorset.livePair")
    }

    private func send() {
        guard !injected else { return }
        if let l = LightModel.shared.liveLighting { dropScheme(l); apply(to: l) }
    }

    private func sendLivePair(_ pair: Lighting.SampledColorPair) {
        guard !injected else { return }
        if let l = LightModel.shared.liveLighting {
            dropScheme(l)
            try? l.setLiveColorPair(main: pair.main.rgb, secondary: pair.secondary.rgb, name: pair.name)
        }
    }

    /// Legacy color-set release hook; kept as a no-op when LightingShowStore owns the active live scheme.
    private func dropScheme(_ l: Lighting) {
        if LightingShowStore.shared.activeSchemeID == nil, !activeSet.isEmpty {
            try? l.release(override: "scheme")
        }
    }

    /// Lighting was just enabled: play the remembered slot or live pair.
    func apply(to l: Lighting) {
        if let lp = livePair, activeSet == "live" {
            try? l.setLiveColorPair(main: lp.main.rgb, secondary: lp.secondary.rgb, name: lp.name)
            return
        }
        do { try l.setColorSet(activeSet, theme: activeTheme) }
        catch {   // the set is gone from the file: no colour set
            activeSet = ""; activeTheme = ""; remember()
            try? l.setColorSet("", theme: "")
        }
    }

    func refreshStatus() {
        guard let l = LightModel.shared.liveLighting, overrideEnabled else {
            if !decks.isEmpty { decks = [] }
            return
        }
        decks = l.colorSetStatus()?.decks ?? []
    }

    // MARK: editing (undoable)

    /// False: it couldn't be saved. The sets stay as they were, and the user was told.
    @discardableResult
    func save(_ new: [Lighting.ColorSet], undoable: Bool = true) -> Bool {
        guard new != sets else { return true }
        let old = sets
        guard write(new) else { return false }
        if undoable { undoStack.append(old); redoStack.removeAll(); if undoStack.count > 100 { undoStack.removeFirst() } }
        return true
    }

    private func write(_ new: [Lighting.ColorSet]) -> Bool {
        if injected { sets = fillMissingIDs(new) } else {
            switch withLighting({ l in Result { try l.saveColorSets(new) } }) {
            case .success(let s): sets = s
            case let r:
                var why = L("light.cs.noEngine", en: "the lighting engine didn't start")
                if case .failure(let e) = r { why = e.localizedDescription }
                LightModel.shared.app?.toasts.error(L("light.cs.notSaved", en: "The color sets couldn't be saved: {e}", ["e": why]))
                return false
            }
        }
        if !activeSet.isEmpty && activeSet != "live" {
            if currentSet == nil { choose(nil) }
            else if currentTheme == nil, let t = currentSet?.themes.first { pick(t.id) }
            else { send() }   // its colours may have changed
        }
        guard !injected else { return true }
        if let d = withLighting({ $0.colorSets()?.disk }), let d { disk = (d.bytes, d.files) }
        fetchInks()
        return true
    }

    func undo() { guard let prev = undoStack.popLast() else { return }; let now = sets; if write(prev) { redoStack.append(now) } else { undoStack.append(prev) } }
    func redo() { guard let next = redoStack.popLast() else { return }; let now = sets; if write(next) { undoStack.append(now) } else { redoStack.append(next) } }

    /// A track's variant in a theme (made now if it is not stored) and why.
    func variant(trackId: String, set: String, theme: String) -> Lighting.ColorVariant? {
        withLighting { $0.colorVariant(trackId: trackId, set: set, theme: theme) } ?? nil
    }

    func ink(_ rgb: [Int]) -> Lighting.ColorInk? { inks[rgb.map(String.init).joined(separator: ",")] }

    private func fetchInks(extra: [[Int]] = []) {
        var want: [[Int]] = []
        for s in sets {
            for t in s.themes {
                for c in t.colors where ink(c) == nil && !want.contains(c) { want.append(c) }
            }
        }
        for c in extra where ink(c) == nil && !want.contains(c) { want.append(c) }
        guard !want.isEmpty, let r = withLighting({ $0.colorInks(want) }), let r else { return }
        for k in r.colors { inks[k.rgb.map(String.init).joined(separator: ",")] = k }
    }

    // MARK: pool & pair helpers

    func poolColor(forRGB rgb: [Int]) -> Lighting.PoolColor? {
        guard rgb.count >= 3 else { return nil }
        return availablePool.first { $0.rgb == [rgb[0], rgb[1], rgb[2]] }
    }

    func colorName(forRGB rgb: [Int]) -> String {
        if let p = poolColor(forRGB: rgb) { return p.name }
        guard rgb.count >= 3 else { return "Custom" }
        return String(format: "#%02X%02X%02X", rgb[0], rgb[1], rgb[2])
    }

    func autoPairName(main: [Int], secondary: [Int]) -> String {
        "\(colorName(forRGB: main)) + \(colorName(forRGB: secondary))"
    }

    private func currentAvoidIds() -> (main: String?, secondary: String?) {
        if let lp = livePair { return (lp.main.id, lp.secondary.id) }
        if let t = currentTheme {
            let p = Self.pairColors(t)
            return (poolColor(forRGB: p.main)?.id, poolColor(forRGB: p.secondary)?.id)
        }
        if let lp = lastLivePair { return (lp.main.id, lp.secondary.id) }
        return (nil, nil)
    }

    private func sampleFallbackPair(avoidMain: String?, avoidSecondary: String?) -> Lighting.SampledColorPair {
        let curated: [(String, String)] = [
            ("crimson", "stark_white"), ("amber_gold", "warm_white"), ("acid_green", "stark_white"),
            ("cobalt", "ice_cyan"), ("blood_red", "amber_gold"), ("uv_violet", "electric_cyan"),
            ("tungsten", "crimson"), ("deep_blue", "crimson"), ("cobalt", "amethyst"),
            ("laser_green", "stark_white"), ("magenta", "electric_cyan"), ("indigo", "ice_cyan"),
            ("ember", "warm_white"), ("electric_cyan", "stark_white"), ("scarlet", "stark_white"),
            ("amethyst", "ice_cyan"),
        ]
        let byId = Dictionary(uniqueKeysWithValues: availablePool.map { ($0.id, $0) })
        let candidates = curated.filter { m, s in
            (avoidMain == nil || m != avoidMain) && !(m == avoidMain && s == avoidSecondary)
        }
        let list = candidates.isEmpty ? curated : candidates
        fallbackSeq &+= 1
        let pick = list[Int((fallbackSeq &* 2654435761) % UInt64(list.count))]
        let main = byId[pick.0] ?? availablePool[0]
        let sec = byId[pick.1] ?? availablePool[availablePool.count - 2]
        return Lighting.SampledColorPair(main: main, secondary: sec, name: "\(main.name) + \(sec.name)", spec: "pair:\(main.id)+\(sec.id)")
    }

    /// Fallback ID generation when saving offline (without engine).
    private func fillMissingIDs(_ input: [Lighting.ColorSet]) -> [Lighting.ColorSet] {
        var out = input
        var seq = 0
        func fresh(_ base: String, taken: (String) -> Bool) -> String {
            let stem = base.lowercased().map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "_" }
                .reduce(into: "") { $0.append($1) }
                .trimmingCharacters(in: CharacterSet(charactersIn: "_"))
            let s = stem.isEmpty ? "slot" : stem
            if !taken(s) { return s }
            while true {
                seq += 1
                let id = "\(s)_\(seq)"
                if !taken(id) { return id }
            }
        }
        for i in out.indices {
            if out[i].id.isEmpty || out[..<i].contains(where: { $0.id == out[i].id }) {
                let ids = Set(out.map(\.id))
                out[i].id = fresh(out[i].name) { ids.contains($0) }
            }
            if out[i].themes.count > Self.maxSlots { out[i].themes = Array(out[i].themes.prefix(Self.maxSlots)) }
            for j in out[i].themes.indices {
                if out[i].themes[j].id.isEmpty || out[i].themes[..<j].contains(where: { $0.id == out[i].themes[j].id }) {
                    let ids = Set(out[i].themes.map(\.id))
                    out[i].themes[j].id = fresh(out[i].themes[j].name) { ids.contains($0) }
                }
            }
        }
        return out
    }

    /// Strictly extract `(main, secondary)` RGB from a `ColorTheme`.
    static func pairColors(_ theme: Lighting.ColorTheme) -> (main: [Int], secondary: [Int]) {
        let main = theme.colors.first ?? [0xE6, 0x19, 0x2E]
        let sec = theme.colors.count > 1 ? theme.colors[1] : [0xFF, 0xFF, 0xFF]
        return (main, sec)
    }

    /// Default 6-slot Show Palette matching `perform/lighting/src/colorsets/mod.rs::example()`.
    static func defaultShowPalette() -> Lighting.ColorSet {
        Lighting.ColorSet(id: "club_palette", name: L("cs.palette.default", en: "Club Palette"), themes: [
            Lighting.ColorTheme(id: "crimson_white", name: "Crimson + Stark White", colors: [[0xE6, 0x19, 0x2E], [0xFF, 0xFF, 0xFF]]),
            Lighting.ColorTheme(id: "gold_warm_white", name: "Amber Gold + Warm White", colors: [[0xF5, 0xA6, 0x23], [0xFF, 0xF1, 0xD6]]),
            Lighting.ColorTheme(id: "acid_green_white", name: "Acid Green + Stark White", colors: [[0x28, 0xE6, 0x3C], [0xFF, 0xFF, 0xFF]]),
            Lighting.ColorTheme(id: "cobalt_ice", name: "Electric Cobalt + Ice Cyan", colors: [[0x24, 0x58, 0xFF], [0xA8, 0xE6, 0xFF]]),
            Lighting.ColorTheme(id: "deep_red_amber", name: "Blood Red + Amber Gold", colors: [[0xD4, 0x11, 0x1E], [0xF5, 0xA6, 0x23]]),
            Lighting.ColorTheme(id: "uv_violet_cyan", name: "UV Violet + Electric Cyan", colors: [[0x8C, 0x3D, 0xFF], [0x2C, 0xE6, 0xFF]]),
        ])
    }

    /// A new set: 3 iconic 1+1 club pairs to start from.
    func newSet() -> Lighting.ColorSet {
        let n = sets.count + 1
        return Lighting.ColorSet(name: n == 1 ? L("cs.new.first", en: "Show Palette") : L("cs.new.n", en: "Palette {n}", ["n": n]), themes: [
            Lighting.ColorTheme(name: "Crimson + Stark White", colors: [[0xE6, 0x19, 0x2E], [0xFF, 0xFF, 0xFF]]),
            Lighting.ColorTheme(name: "Electric Cobalt + Ice Cyan", colors: [[0x24, 0x58, 0xFF], [0xA8, 0xE6, 0xFF]]),
            Lighting.ColorTheme(name: "Amber Gold + Warm White", colors: [[0xF5, 0xA6, 0x23], [0xFF, 0xF1, 0xD6]]),
        ])
    }

    /// 20 curated rig-tested club colours mirroring `perform/lighting/src/schemes/pool.rs::POOL`.
    static let fallbackPool: [Lighting.PoolColor] = [
        .init(id: "crimson", name: "Crimson", rgb: [0xE6, 0x19, 0x2E], role_main: true),
        .init(id: "blood_red", name: "Blood Red", rgb: [0xD4, 0x11, 0x1E], role_main: true),
        .init(id: "scarlet", name: "Scarlet", rgb: [0xFF, 0x24, 0x00], role_main: true),
        .init(id: "ember", name: "Ember", rgb: [0xFF, 0x55, 0x00], role_main: true),
        .init(id: "amber_gold", name: "Amber Gold", rgb: [0xF5, 0xA6, 0x23], role_main: true),
        .init(id: "tungsten", name: "Tungsten", rgb: [0xFF, 0xBE, 0x6B], role_main: true),
        .init(id: "acid_green", name: "Acid Green", rgb: [0x28, 0xE6, 0x3C], role_main: true),
        .init(id: "laser_green", name: "Laser Green", rgb: [0x00, 0xFF, 0x44], role_main: true),
        .init(id: "mint", name: "Electric Mint", rgb: [0x00, 0xF0, 0xA8], role_main: false),
        .init(id: "ice_cyan", name: "Ice Cyan", rgb: [0xA8, 0xE6, 0xFF], role_main: false),
        .init(id: "electric_cyan", name: "Electric Cyan", rgb: [0x2C, 0xE6, 0xFF], role_main: true),
        .init(id: "cobalt", name: "Electric Cobalt", rgb: [0x24, 0x58, 0xFF], role_main: true),
        .init(id: "deep_blue", name: "Deep Blue", rgb: [0x0A, 0x24, 0xFF], role_main: true),
        .init(id: "indigo", name: "Indigo", rgb: [0x3A, 0x0D, 0xFF], role_main: true),
        .init(id: "uv_violet", name: "UV Violet", rgb: [0x8C, 0x3D, 0xFF], role_main: true),
        .init(id: "amethyst", name: "Amethyst", rgb: [0xB0, 0x26, 0xFF], role_main: true),
        .init(id: "magenta", name: "Magenta", rgb: [0xFF, 0x14, 0xA8], role_main: true),
        .init(id: "hot_pink", name: "Hot Pink", rgb: [0xFF, 0x1E, 0x6E], role_main: false),
        .init(id: "stark_white", name: "Stark White", rgb: [0xFF, 0xFF, 0xFF], role_main: false),
        .init(id: "warm_white", name: "Warm White", rgb: [0xFF, 0xF1, 0xD6], role_main: false),
    ]

    static func color(_ rgb: [Int]) -> Color {
        Color(red: Double(rgb.count > 0 ? rgb[0] : 0) / 255,
              green: Double(rgb.count > 1 ? rgb[1] : 0) / 255,
              blue: Double(rgb.count > 2 ? rgb[2] : 0) / 255)
    }

    /// The line for a deck's variant: "generated with the show" / "recoloured from its own colours" / "being made".
    static func sourceText(_ s: String) -> String {
        switch s {
        case "stored": return L("cs.src.stored", en: "ready (made with the show, or earlier)")
        case "generated": return L("cs.src.generated", en: "generated now from the track's analysis")
        case "derived": return L("cs.src.derived", en: "recolored from the show's own colors")
        case "pending": return L("cs.src.pending", en: "being made…")
        default: return L("cs.src.none", en: "no show")
        }
    }
}

// MARK: - Swatches & Timeline Tag

/// Crisp 0 px split `[Main | Secondary]` swatch.
struct LPairSwatch: View {
    let main: [Int]
    let secondary: [Int]
    var width: CGFloat = 24
    var height: CGFloat = 14

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 0) {
            Rectangle().fill(LColorSets.color(main))
            Rectangle().fill(Color.black.opacity(0.35)).frame(width: 1)
            Rectangle().fill(LColorSets.color(secondary))
        }
        .frame(width: width, height: height)
        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.75))
    }
}

/// The timeline's "why": which theme / live pair the show plays in tonight, and whether that variant was
/// generated with the show or recoloured from its own colours (tooltip). Nothing when Override is OFF.
struct LColorThemeTag: View {
    let trackId: String
    private var cs: LColorSets { LColorSets.shared }
    @State private var why: (key: String, text: String, source: String)?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if cs.isLivePairActive, let lp = cs.livePair {
            HStack(spacing: 4) {
                LPairSwatch(main: lp.main.rgb, secondary: lp.secondary.rgb, width: 16, height: 9)
                Text("LIVE").font(Typo.label(8.5)).tracking(0.8).foregroundStyle(Tokens.amethystText)
                Text(lp.name).font(Typo.label(9)).foregroundStyle(Tokens.text).lineLimit(1)
            }
            .fixedSize()
            .help(L("cs.tag.live.h", en: "Live override pair: {n}", ["n": lp.name]))
        } else if let s = cs.currentSet, let t = cs.currentTheme {
            let p = LColorSets.pairColors(t)
            let key = "\(trackId)|\(s.id)|\(t.id)|\(t.colors)"
            HStack(spacing: 4) {
                LPairSwatch(main: p.main, secondary: p.secondary, width: 16, height: 9)
                Text(t.name).font(Typo.label(9)).foregroundStyle(Tokens.text).lineLimit(1)
                if let w = why, w.key == key, w.source == "derived" {
                    Text(L("cs.tag.derived", en: "recolored")).font(Typo.label(8.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                }
            }
            .fixedSize()
            .help(why?.key == key ? why!.text : L("cs.tag.h", en: "Show palette {s} · {t}", ["s": s.name, "t": t.name]))
            .task(id: key) {
                guard !LightModel.isSnapshot || ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] != nil else { return }
                let v = LColorSets.shared.variant(trackId: trackId, set: s.id, theme: t.id)
                why = (key, v?.why ?? "", v?.source ?? "")
            }
        }
    }
}

/// A theme's colours as a strip of small sharp squares (hairline edge so whites show).
struct LColorStrip: View {
    let colors: [[Int]]
    var size: CGFloat = 9
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 1) {
            ForEach(Array(colors.prefix(2).enumerated()), id: \.offset) { _, c in
                Rectangle().fill(LColorSets.color(c)).frame(width: size, height: size)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.5))
            }
        }
    }
}

// MARK: - Lighting toolbar helpers

/// [aklight2] The toolbar control is AppKit (`LColourSetBox`, LightControlBarView.swift).
@MainActor enum LColorSetControl {
    /// Shorten a pair or set name to at most `n` characters.
    static func short(_ name: String, _ n: Int = 24) -> String {
        name.count <= n ? name : String(name.prefix(max(1, n - 1))).trimmingCharacters(in: .whitespaces) + "…"
    }
}

// MARK: - Live Show Palette Popover (Control Bar)

/// Sharp Carbon Graphite Show Palette popover for live performance:
/// - Header: SHOW PALETTE + Override `.switch` toggle + Live "New Pair" button
/// - Unsaved Live Pair banner with Save-to-Slot (append to next open slot, or pick 1–8 when full)
/// - 1–8 Slot 2×4 Grid with crisp `[Main | Secondary]` split swatches, click to activate live
/// - Inline slot editor with the 20-color curated club pool + custom color well
struct LShowPalettePopover: View {
    var onClose: () -> Void
    private var cs: LColorSets { LColorSets.shared }
    @State private var editingSlot: Int?
    @State private var editingRole: Int = 0   // 0 = main, 1 = secondary
    @State private var draftName: String = ""
    /// The colours `draftName` belongs to: a palette swapped under the open editor (undo, another set) keeps its own names.
    @State private var draftSlotID: String?
    @FocusState private var nameFocused: Bool
    @State private var pickingOverwriteSlot = false
    @State private var hoveredSlot: Int?

    private var slots: [Lighting.ColorTheme] { cs.paletteSlots }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            header
            Hairline()
            if cs.isLivePairActive, let lp = cs.livePair {
                livePairBanner(lp)
                Hairline()
            }
            slotGrid
            if let idx = editingSlot, idx < slots.count {
                Hairline()
                slotEditor(idx, slots[idx])
            }
            Hairline()
            footer
        }
        .frame(width: 492)
        .background(Tokens.panel)
        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
        .onAppear { cs.ensureLoaded() }
        .onChange(of: nameFocused) { _, on in if !on { commitOpenSlotName() } }
        .onDisappear { commitOpenSlotName() }
        .onChange(of: cs.isLivePairActive) { _, active in
            if !active { pickingOverwriteSlot = false }
        }
    }

    // MARK: Header

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            HStack(spacing: 6) {
                Text(L("cs.pop.title", en: "SHOW PALETTE"))
                    .font(Typo.label(11))
                    .tracking(1.4)
                    .foregroundStyle(Tokens.hi)
                Text("\(slots.count)/\(LColorSets.maxSlots)")
                    .font(Typo.mono(10))
                    .foregroundStyle(Tokens.faint)
            }
            Spacer(minLength: 0)
            HStack(spacing: 6) {
                Text(cs.overrideEnabled
                     ? L("cs.pop.overrideOn", en: "Override active")
                     : L("cs.pop.overrideOff", en: "Song colors"))
                    .font(Typo.small)
                    .foregroundStyle(cs.overrideEnabled ? Tokens.cobaltText : Tokens.muted)
                    .lineLimit(1)
                Toggle("", isOn: Binding(get: { cs.overrideEnabled }, set: { cs.setOverrideEnabled($0) }))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.mini)
                    .tint(Tokens.cobaltFill)
                    .help(L("cs.pop.override.h", en: "Override: force every deck onto the chosen palette pair instead of each song's own colors"))
            }
            Hairline(.vertical).frame(height: 14)
            Button {
                pickingOverwriteSlot = false
                cs.generateNewPair()
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "sparkles").font(.system(size: 10, weight: .semibold))
                    Text(L("cs.pop.newPair", en: "NEW PAIR"))
                        .font(Typo.label(10))
                        .tracking(1.0)
                }
                .foregroundStyle(Tokens.amethystText)
                .padding(.horizontal, 9)
                .frame(height: 22)
                .background(Tokens.amethystWash)
                .overlay(Rectangle().stroke(Tokens.amethystText.opacity(0.65), lineWidth: 1))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(L("cs.pop.newPair.h", en: "Generate a fresh compatible Main + Secondary club pair and apply it live"))
        }
        .padding(.horizontal, Tokens.s3)
        .padding(.vertical, 10)
    }

    // MARK: Live unsaved pair banner

    private func livePairBanner(_ lp: Lighting.SampledColorPair) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: Tokens.s2) {
                LPairSwatch(main: lp.main.rgb, secondary: lp.secondary.rgb, width: 30, height: 18)
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 5) {
                        Text(L("cs.live.badge", en: "LIVE"))
                            .font(Typo.label(8.5))
                            .tracking(1.1)
                            .foregroundStyle(Tokens.amethystText)
                        Text(lp.name)
                            .font(Typo.body(12, .semibold))
                            .foregroundStyle(Tokens.hi)
                            .lineLimit(1)
                    }
                    Text(L("cs.live.sub", en: "Unsaved live override — save to keep in your 1–8 show palette"))
                        .font(Typo.small)
                        .foregroundStyle(Tokens.muted)
                        .lineLimit(1)
                }
                Spacer(minLength: 4)
                if slots.count < LColorSets.maxSlots {
                    Button {
                        cs.saveLivePairToSlot(nil)
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "square.and.arrow.down").font(.system(size: 9.5, weight: .semibold))
                            Text(L("cs.live.saveNext", en: "SAVE TO SLOT {n}", ["n": slots.count + 1]))
                                .font(Typo.label(9.5))
                                .tracking(0.9)
                        }
                        .foregroundStyle(.white)
                        .padding(.horizontal, 9)
                        .frame(height: 22)
                        .background(Tokens.cobaltFill)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                } else {
                    Button {
                        pickingOverwriteSlot.toggle()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "square.and.arrow.down").font(.system(size: 9.5, weight: .semibold))
                            Text(L("cs.live.saveFull", en: "SAVE TO SLOT…"))
                                .font(Typo.label(9.5))
                                .tracking(0.9)
                        }
                        .foregroundStyle(.white)
                        .padding(.horizontal, 9)
                        .frame(height: 22)
                        .background(Tokens.cobaltFill)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            if pickingOverwriteSlot && slots.count >= LColorSets.maxSlots {
                HStack(spacing: 4) {
                    Text(L("cs.live.replace", en: "REPLACE SLOT"))
                        .font(Typo.label(9))
                        .tracking(1.0)
                        .foregroundStyle(Tokens.muted)
                    Spacer(minLength: 4)
                    ForEach(0..<LColorSets.maxSlots, id: \.self) { idx in
                        Button {
                            pickingOverwriteSlot = false
                            cs.saveLivePairToSlot(idx)
                        } label: {
                            Text("\(idx + 1)")
                                .font(Typo.mono(10.5))
                                .foregroundStyle(Tokens.hi)
                                .frame(width: 26, height: 20)
                                .background(Tokens.bg)
                                .overlay(Rectangle().stroke(Tokens.cobaltText.opacity(0.65), lineWidth: 1))
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(idx < slots.count ? L("cs.live.replaceN", en: "Overwrite Slot {n} ({name})", ["n": idx + 1, "name": slots[idx].name]) : "")
                    }
                }
            }
        }
        .padding(.horizontal, Tokens.s3)
        .padding(.vertical, 9)
        .background(Tokens.amethystWash.opacity(0.75))
        .overlay(alignment: .leading) { Rectangle().fill(Tokens.amethystText).frame(width: 2) }
    }

    // MARK: 1–8 Slot 2×4 Grid

    private var slotGrid: some View {
        let cols = [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)]
        return LazyVGrid(columns: cols, spacing: 6) {
            ForEach(Array(slots.enumerated()), id: \.offset) { idx, theme in
                slotCell(idx, theme)
            }
            if slots.count < LColorSets.maxSlots {
                addSlotCell
            }
        }
        .padding(Tokens.s3)
        .background(Tokens.bg)
    }

    private func slotCell(_ idx: Int, _ theme: Lighting.ColorTheme) -> some View {
        let pair = LColorSets.pairColors(theme)
        let active = cs.overrideEnabled && cs.activeSlotIndex == idx
        let editing = editingSlot == idx
        let hovered = hoveredSlot == idx
        return HStack(spacing: 8) {
            Text("\(idx + 1)")
                .font(Typo.mono(10))
                .foregroundStyle(active ? Tokens.cobaltText : Tokens.faint)
                .frame(width: 12, alignment: .trailing)
            LPairSwatch(main: pair.main, secondary: pair.secondary, width: 26, height: 18)
            VStack(alignment: .leading, spacing: 1) {
                Text(theme.name)
                    .font(Typo.body(11.5, active ? .semibold : .regular))
                    .foregroundStyle(active ? Tokens.hi : Tokens.text)
                    .lineLimit(1)
                Text("\(cs.colorName(forRGB: pair.main)) · \(cs.colorName(forRGB: pair.secondary))")
                    .font(Typo.label(8.5))
                    .foregroundStyle(active ? Tokens.cobaltText.opacity(0.9) : Tokens.faint)
                    .lineLimit(1)
            }
            Spacer(minLength: 2)
            if hovered || editing {
                HStack(spacing: 2) {
                    Button {
                        commitOpenSlotName()
                        if editing {
                            editingSlot = nil
                        } else {
                            editingSlot = idx
                            editingRole = 0
                            draftName = theme.name
                            draftSlotID = theme.id
                        }
                    } label: {
                        Image(systemName: editing ? "checkmark" : "slider.horizontal.3")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(editing ? Tokens.cobaltText : Tokens.muted)
                            .frame(width: 20, height: 20)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(L("cs.slot.edit", en: "Edit main & secondary colors"))
                    if slots.count > 1 {
                        Button {
                            if editingSlot != idx { commitOpenSlotName() }
                            if editingSlot == idx { editingSlot = nil }
                            else if let e = editingSlot, e > idx { editingSlot = e - 1 }
                            cs.removePaletteSlot(at: idx)
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 9, weight: .semibold))
                                .foregroundStyle(Tokens.faint)
                                .frame(width: 18, height: 20)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(L("cs.slot.remove", en: "Remove slot"))
                    }
                }
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 42)
        .background(active ? Tokens.cobaltWash : hovered ? Tokens.raised : Tokens.panel)
        .overlay(Rectangle().stroke(active ? Tokens.cobaltText : editing ? Tokens.cobaltText.opacity(0.6) : Tokens.line, lineWidth: 1))
        .overlay(alignment: .leading) {
            if active { Rectangle().fill(Tokens.cobaltText).frame(width: 2) }
        }
        .contentShape(Rectangle())
        .onTapGesture { cs.selectSlot(at: idx) }
        .onHover { h in hoveredSlot = h ? idx : (hoveredSlot == idx ? nil : hoveredSlot) }
        .help(L("cs.slot.h", en: "Slot {n}: {name}. Click to override live (crossfades over 2 bars).", ["n": idx + 1, "name": theme.name]))
    }

    private var addSlotCell: some View {
        Button {
            commitOpenSlotName()
            if let idx = cs.addPaletteSlot() {
                editingSlot = idx
                editingRole = 0
                draftName = idx < cs.paletteSlots.count ? cs.paletteSlots[idx].name : ""
                draftSlotID = idx < cs.paletteSlots.count ? cs.paletteSlots[idx].id : nil
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "plus").font(.system(size: 10, weight: .semibold))
                Text(L("cs.slot.add", en: "ADD PAIR ({n}/{max})", ["n": slots.count + 1, "max": LColorSets.maxSlots]))
                    .font(Typo.label(9.5))
                    .tracking(1.0)
            }
            .foregroundStyle(Tokens.muted)
            .frame(maxWidth: .infinity, minHeight: 42, maxHeight: 42)
            .background(Tokens.panel.opacity(0.6))
            .overlay(Rectangle().stroke(Tokens.line, style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(L("cs.slot.add.h", en: "Add a new Main + Secondary pair to the global Show Palette (up to 8)"))
    }

    // MARK: Inline Slot Editor (20-color club pool + custom)

    private func slotEditor(_ idx: Int, _ theme: Lighting.ColorTheme) -> some View {
        let pair = LColorSets.pairColors(theme)
        let currentRGB = editingRole == 0 ? pair.main : pair.secondary
        let poolCols = Array(repeating: GridItem(.fixed(22), spacing: 4), count: 10)
        return VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: Tokens.s2) {
                Text(L("cs.ed.slotN", en: "SLOT {n}", ["n": idx + 1]))
                    .font(Typo.label(10))
                    .tracking(1.2)
                    .foregroundStyle(Tokens.cobaltText)
                TextField(L("cs.ed.pairName", en: "Pair name"), text: $draftName)
                    .textFieldStyle(.plain)
                    .font(Typo.body(12))
                    .foregroundStyle(Tokens.hi)
                    .padding(.vertical, 2)
                    .overlay(alignment: .bottom) { Hairline() }
                    .focused($nameFocused)
                    .onSubmit { commitSlotName(idx) }
                Button {
                    commitSlotName(idx)
                    cs.swapPaletteSlotColors(at: idx)
                    if idx < cs.paletteSlots.count { draftName = cs.paletteSlots[idx].name }
                } label: {
                    Image(systemName: "arrow.left.arrow.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Tokens.muted)
                        .frame(width: 24, height: 20)
                        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(L("cs.ed.swap", en: "Swap Main and Secondary colors"))
                Button {
                    commitSlotName(idx)
                    editingSlot = nil
                } label: {
                    Text(L("cs.ed.done", en: "DONE"))
                        .font(Typo.label(9.5))
                        .tracking(1.0)
                        .foregroundStyle(Tokens.hi)
                        .padding(.horizontal, 8)
                        .frame(height: 20)
                        .background(Tokens.raised)
                        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            HStack(spacing: 6) {
                roleTab(title: L("cs.role.main", en: "MAIN"), rgb: pair.main, selected: editingRole == 0) { editingRole = 0 }
                roleTab(title: L("cs.role.sec", en: "SECONDARY"), rgb: pair.secondary, selected: editingRole == 1) { editingRole = 1 }
            }

            HStack(alignment: .top, spacing: Tokens.s3) {
                LazyVGrid(columns: poolCols, spacing: 4) {
                    ForEach(cs.availablePool) { pc in
                        let picked = pc.rgb == currentRGB
                        Button {
                            commitSlotName(idx)
                            if editingRole == 0 {
                                cs.updatePaletteSlot(at: idx, main: pc.rgb)
                            } else {
                                cs.updatePaletteSlot(at: idx, secondary: pc.rgb)
                            }
                            if idx < cs.paletteSlots.count { draftName = cs.paletteSlots[idx].name }
                        } label: {
                            Rectangle()
                                .fill(LColorSets.color(pc.rgb))
                                .frame(width: 22, height: 18)
                                .overlay(Rectangle().stroke(picked ? Tokens.hi : Tokens.line, lineWidth: picked ? 2 : 0.75))
                                .overlay(Rectangle().stroke(picked ? Tokens.cobaltText : Color.clear, lineWidth: 1).padding(-1.5))
                        }
                        .buttonStyle(.plain)
                        .help(pc.name)
                    }
                }
                Spacer(minLength: 4)
                VStack(alignment: .trailing, spacing: 4) {
                    Text(L("cs.ed.custom", en: "CUSTOM"))
                        .font(Typo.label(8.5))
                        .tracking(1.0)
                        .foregroundStyle(Tokens.faint)
                    LColorWell(rgb: currentRGB) { newRGB in
                        commitSlotName(idx)
                        if editingRole == 0 { cs.updatePaletteSlot(at: idx, main: newRGB) }
                        else { cs.updatePaletteSlot(at: idx, secondary: newRGB) }
                        if idx < cs.paletteSlots.count { draftName = cs.paletteSlots[idx].name }
                    }
                }
            }
        }
        .padding(Tokens.s3)
        .background(Tokens.panel)
    }

    private func roleTab(title: String, rgb: [Int], selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Rectangle()
                    .fill(LColorSets.color(rgb))
                    .frame(width: 12, height: 12)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.75))
                Text(title)
                    .font(Typo.label(9.5))
                    .tracking(1.0)
                    .foregroundStyle(selected ? Tokens.hi : Tokens.muted)
                Text(cs.colorName(forRGB: rgb))
                    .font(Typo.small)
                    .foregroundStyle(selected ? Tokens.cobaltText : Tokens.faint)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(selected ? Tokens.cobaltWash : Tokens.bg)
            .overlay(Rectangle().stroke(selected ? Tokens.cobaltText : Tokens.line, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    /// The name typed in the open slot editor, saved whichever way it is left (it used to need Return or DONE).
    private func commitOpenSlotName() { if let e = editingSlot { commitSlotName(e) } }
    private func commitSlotName(_ idx: Int) {
        let trimmed = draftName.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty, idx < slots.count, slots[idx].id == draftSlotID, trimmed != slots[idx].name else { return }
        cs.updatePaletteSlot(at: idx, name: trimmed)
    }

    // MARK: Footer

    private var footer: some View {
        HStack(spacing: Tokens.s2) {
            Text(footerStatus)
                .font(Typo.small)
                .foregroundStyle(Tokens.faint)
                .lineLimit(1)
            Spacer(minLength: 4)
            Button {
                onClose()
                cs.editorSelection = cs.sets.first?.id
                cs.editorOpen = true
            } label: {
                Text(L("cs.pop.manage", en: "MANAGE SETS…"))
                    .font(Typo.label(9.5))
                    .tracking(1.0)
                    .foregroundStyle(Tokens.muted)
            }
            .buttonStyle(.plain)
            .help(L("cs.pop.manage.h", en: "Open full palette & multi-set manager"))
        }
        .padding(.horizontal, Tokens.s3)
        .padding(.vertical, 8)
    }

    private var footerStatus: String {
        if !cs.overrideEnabled {
            return L("cs.pop.foot.off", en: "Override off · each song uses its own colors")
        }
        if cs.isLivePairActive {
            return L("cs.pop.foot.live", en: "Live pair active · click New Pair again or Save to keep")
        }
        return L("cs.pop.foot.on", en: "Click a slot to crossfade live · ⌥⌘1–6")
    }
}

// MARK: - Generate sheet

/// "Colour set: [None ▾]": Generate also makes the show in each of the set's themes (about a millisecond each).
struct LColorSetPicker: View {
    @Binding var p: LightGenParams
    /// [rows] one line inside the Generate sheet's Colours section: no label column, the help as a tooltip
    var inline = false
    private var cs: LColorSets { LColorSets.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if inline { line } else { full }
    }

    private var line: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("cs.sheet.inline", en: "Show palette")).font(Typo.small).foregroundStyle(Tokens.muted)
            menu
            if let s = chosen {
                ForEach(s.themes.prefix(4)) { t in
                    HStack(spacing: 3) { LColorStrip(colors: t.colors, size: 8); Text(t.name).font(Typo.small).foregroundStyle(Tokens.muted) }
                        .fixedSize()
                }
            }
        }
        .lineLimit(1)
        .frame(height: 18, alignment: .leading)
        .help(help)
        .onAppear { cs.ensureLoaded() }
    }

    private var menu: some View {
        LNativePopUp(title: chosen?.name ?? L("cs.noneS", en: "None")) { [p = $p, cs] in   // [aklight] native, built when it opens
            let cur = p.wrappedValue.colorset
            var i = [LMenu.item(L("cs.none", en: "None: each show's own colors"), checked: cur.isEmpty) { p.wrappedValue.colorset = "" }]
            if !cs.sets.isEmpty { i.append(LMenu.divider) }
            i += cs.sets.map { s in LMenu.item(s.name, checked: cur == s.id) { p.wrappedValue.colorset = s.id } }
            return i
        }
        .fixedSize()
        .uiAnchor("light.sheet.colorset")
    }

    private var full: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(L("cs.sheet.title", en: "Show palette")).labelStyle(10).frame(width: 110, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: Tokens.s2) {
                    menu
                    if let s = chosen {
                        ForEach(s.themes.prefix(4)) { t in
                            HStack(spacing: 3) { LColorStrip(colors: t.colors, size: 8); Text(t.name).font(Typo.small).foregroundStyle(Tokens.muted) }
                                .fixedSize()
                        }
                    }
                }
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true).frame(width: 360, alignment: .leading)
            }
            Spacer(minLength: 0)
        }
        .onAppear { cs.ensureLoaded() }
    }

    private var chosen: Lighting.ColorSet? { cs.sets.first { $0.id == p.colorset } }

    private var help: String {
        if let s = chosen {
            return L("cs.sheet.h.on", en: "Generate with {s}: the same show is also made in each of its {n} pairs (same plan, the pair's colors; about a millisecond each). Switch pairs from the Lighting toolbar.", ["s": s.name, "n": s.themes.count])
        }
        if let a = cs.currentSet {
            return L("cs.sheet.h.playing", en: "{s} is active: shows made without it are recolored into its pairs the first time they play. Choose it here to pre-generate them.", ["s": a.name])
        }
        return L("cs.sheet.h.none", en: "None: the show in its own colors. A show palette pre-generates each pair too.")
    }
}

// MARK: - Full Editor Overlay (Multi-Set & 1–8 Pair Manager)

/// Create / rename / delete sets and 1–8 Main+Secondary pairs; pick from the 20-color club pool or custom color well;
/// inspect rig wedge/bar recipes. Undoable (⌘Z); Esc or a click outside closes it.
struct LColorSetEditor: View {
    private var cs: LColorSets { LColorSets.shared }
    @State private var selection: String?
    @State private var draftName: [String: String] = [:]
    @FocusState private var nameFocused: String?
    @State private var poolTarget: (themeID: String, role: Int)?

    private var current: Lighting.ColorSet? { cs.sets.first { $0.id == (selection ?? cs.sets.first?.id) } }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s3) {
            HStack(alignment: .center, spacing: Tokens.s3) {
                Text(L("cs.ed.title", en: "SHOW PALETTE & SETS"))
                    .font(Typo.label(13))
                    .tracking(1.4)
                    .foregroundStyle(Tokens.hi)
                Spacer()
                HStack(spacing: 6) {
                    Text(cs.overrideEnabled ? L("cs.pop.overrideOn", en: "Override active") : L("cs.pop.overrideOff", en: "Song colors"))
                        .font(Typo.small)
                        .foregroundStyle(cs.overrideEnabled ? Tokens.cobaltText : Tokens.muted)
                    Toggle("", isOn: Binding(get: { cs.overrideEnabled }, set: { cs.setOverrideEnabled($0) }))
                        .labelsHidden()
                        .toggleStyle(.switch)
                        .controlSize(.mini)
                        .tint(Tokens.cobaltFill)
                }
                Button { cs.generateNewPair() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "sparkles").font(.system(size: 10, weight: .semibold))
                        Text(L("cs.pop.newPair", en: "NEW PAIR")).font(Typo.label(10)).tracking(1.0)
                    }
                    .foregroundStyle(Tokens.amethystText)
                    .padding(.horizontal, 9)
                    .frame(height: 22)
                    .background(Tokens.amethystWash)
                    .overlay(Rectangle().stroke(Tokens.amethystText.opacity(0.65), lineWidth: 1))
                }
                .buttonStyle(.plain)
                Hairline(.vertical).frame(height: 14)
                Button { cs.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).disabled(!cs.canUndo)
                    .screenShortcut("z", modifiers: .command).help(L("cs.ed.undo", en: "Undo (⌘Z)"))
                Button { cs.redo() } label: { Image(systemName: "arrow.uturn.forward") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).disabled(!cs.canRedo)
                    .screenShortcut("z", modifiers: [.command, .shift]).help(L("cs.ed.redo", en: "Redo (⇧⌘Z)"))
                Button { close() } label: { Image(systemName: "xmark") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).help(L("cs.ed.close", en: "Close (Esc)"))
            }
            Text(L("cs.ed.sub", en: "Configure 1–8 Main + Secondary pairs for your global Show Palette. Click any pair's Main or Secondary swatch to pick from the 20 rig-tested club colors or a custom color."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Hairline()
            HStack(alignment: .top, spacing: 0) {
                setList.frame(width: 190)
                Hairline(.vertical)
                ScrollView {
                    if let s = current { setDetail(s).padding(.leading, Tokens.s4).padding(.trailing, Tokens.s2) }
                    else { emptyState.padding(Tokens.s4) }
                }
            }
            .frame(maxHeight: .infinity)
            Hairline()
            HStack {
                Text(L("cs.ed.disk", en: "Variants on disk: {mb} in {n} files (a pair adds about 16 KB a generated track)", ["mb": ByteCountFormatter.string(fromByteCount: Int64(cs.disk.bytes), countStyle: .file), "n": cs.disk.files]))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer()
                Button(L("cs.ed.done", en: "Done")) { close() }
                    .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.cancelAction)
            }
        }
        .padding(Tokens.s6)
        .frame(width: 880)
        .frame(minHeight: 460, maxHeight: 660)
        .background(Tokens.panel)
        .overlay(Rectangle().stroke(Tokens.line))
        .onExitCommand { close() }
        .onAppear {
            cs.ensureLoaded()
            selection = cs.editorSelection ?? cs.sets.first?.id
        }
        .onChange(of: nameFocused) { commitNames() }
        .onDisappear { commitNames() }   // Done, Esc or a click outside
        .uiAnchor("light.colorsets.editor")
    }

    private func close() { cs.editorOpen = false }

    private var setList: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(cs.sets.enumerated()), id: \.element.id) { idx, s in
                let on = s.id == current?.id
                Button { selection = s.id; poolTarget = nil } label: {
                    HStack(spacing: 6) {
                        Text(s.name).font(Typo.body(12)).foregroundStyle(on ? Tokens.hi : Tokens.text).lineLimit(1)
                        Spacer(minLength: 4)
                        if idx == 0 {
                            Text(L("cs.ed.global", en: "GLOBAL")).font(Typo.label(8)).tracking(0.8).foregroundStyle(Tokens.cobaltText)
                        }
                        if s.id == cs.activeSet { Image(systemName: "dot.radiowaves.left.and.right").font(.system(size: 9)).foregroundStyle(Tokens.green).help(L("cs.ed.playing", en: "Override active")) }
                    }
                    .padding(.horizontal, 8).frame(height: 26)
                    .background(on ? Tokens.hover : Color.clear)
                    .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.cobaltText).frame(width: 2) } }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Button {
                let n = cs.newSet()
                cs.save(cs.sets + [n])
                selection = cs.sets.last?.id
            } label: { Label(L("cs.ed.newSet", en: "New set"), systemImage: "plus") }
            .buttonStyle(FlatButtonStyle(.ghost, compact: true)).padding(.top, Tokens.s2)
            Spacer(minLength: 0)
        }
        .padding(.trailing, Tokens.s2)
    }

    private var emptyState: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(L("cs.ed.empty", en: "No show palette yet.")).font(Typo.body(13)).foregroundStyle(Tokens.text)
            Text(L("cs.ed.empty2", en: "Create a palette with 1–8 Main + Secondary pairs to override show colors live during performance."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
    }

    // MARK: one set

    private func update(_ s: Lighting.ColorSet, _ f: (inout Lighting.ColorSet) -> Void) {
        var all = cs.sets
        guard let i = all.firstIndex(where: { $0.id == s.id }) else { return }
        f(&all[i])
        cs.save(all)
    }

    @ViewBuilder private func setDetail(_ s: Lighting.ColorSet) -> some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            HStack(spacing: Tokens.s2) {
                Text(L("cs.ed.name", en: "Name")).labelStyle(10).frame(width: 56, alignment: .leading)
                TextField("", text: Binding(get: { draftName[s.id] ?? s.name }, set: { draftName[s.id] = $0 }))
                    .textFieldStyle(.plain).font(Typo.body(13)).frame(width: 260)
                    .focused($nameFocused, equals: s.id)
                    .onSubmit { commitNames() }
                    .padding(.vertical, 3).overlay(alignment: .bottom) { Hairline() }
                Spacer()
                Button(role: .destructive) {
                    var all = cs.sets; all.removeAll { $0.id == s.id }; cs.save(all)
                    selection = cs.sets.first?.id
                } label: { Label(L("cs.ed.delSet", en: "Delete set"), systemImage: "trash") }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true))
                .help(L("cs.ed.delSet.h", en: "Delete this set (⌘Z brings it back)"))
            }
            .onChange(of: selection) { _, _ in commitNames(); poolTarget = nil }
            HStack(spacing: Tokens.s4) {
                Text(L("cs.ed.slot", en: "Slot (1–8)")).labelStyle(9).frame(width: 170, alignment: .leading)
                Text(L("cs.ed.pair", en: "Main + Secondary")).labelStyle(9).frame(width: 280, alignment: .leading)
                Text(L("cs.ed.rig", en: "On the rig: wedges · bars")).labelStyle(9)
            }
            ForEach(Array(s.themes.prefix(LColorSets.maxSlots).enumerated()), id: \.element.id) { ti, t in
                themeRow(s, ti, t)
                if let pt = poolTarget, pt.themeID == t.id {
                    editorPoolStrip(s, ti, t, role: pt.role)
                }
                Hairline(color: Tokens.lineSoft)
            }
            if s.themes.count < LColorSets.maxSlots {
                Button {
                    let sampled = cs.availablePool
                    let m = sampled[s.themes.count % sampled.count]
                    let sec = sampled.first(where: { $0.id == "stark_white" }) ?? sampled.last!
                    update(s) {
                        $0.themes.append(Lighting.ColorTheme(name: "\(m.name) + \(sec.name)", colors: [m.rgb, sec.rgb]))
                    }
                } label: { Label(L("cs.ed.addPair", en: "Add pair ({n}/{max})", ["n": s.themes.count + 1, "max": LColorSets.maxSlots]), systemImage: "plus") }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true))
            }
        }
        .padding(.vertical, Tokens.s2)
    }

    /// Every name typed and not saved yet, as one undo step. The drafts go, so the fields follow undo again.
    private func commitNames() {
        guard !draftName.isEmpty else { return }
        func typed(_ id: String) -> String? {
            draftName[id].map { $0.trimmingCharacters(in: .whitespaces) }.flatMap { $0.isEmpty ? nil : $0 }
        }
        var all = cs.sets
        for i in all.indices {
            if let n = typed(all[i].id) { all[i].name = n }
            for j in all[i].themes.indices { if let n = typed(all[i].themes[j].id) { all[i].themes[j].name = n } }
        }
        draftName = [:]
        cs.save(all)
    }

    @ViewBuilder private func themeRow(_ s: Lighting.ColorSet, _ ti: Int, _ t: Lighting.ColorTheme) -> some View {
        let pair = LColorSets.pairColors(t)
        let isPlaying = cs.activeSet == s.id && cs.activeTheme == t.id && !cs.isLivePairActive
        HStack(alignment: .center, spacing: Tokens.s4) {
            HStack(spacing: 6) {
                Button {
                    cs.choose(s.id)
                    cs.pick(t.id)
                } label: {
                    Text("\(ti + 1)")
                        .font(Typo.mono(10))
                        .foregroundStyle(isPlaying ? Tokens.hi : Tokens.faint)
                        .frame(width: 20, height: 20)
                        .background(isPlaying ? Tokens.cobaltFill : Tokens.bg)
                        .overlay(Rectangle().stroke(isPlaying ? Tokens.cobaltText : Tokens.line, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .help(L("cs.ed.activate", en: "Activate Slot {n} live", ["n": ti + 1]))
                TextField("", text: Binding(get: { draftName[t.id] ?? t.name }, set: { draftName[t.id] = $0 }))
                    .textFieldStyle(.plain).font(Typo.body(12)).frame(width: 140)
                    .focused($nameFocused, equals: t.id)
                    .onSubmit { commitNames() }
                    .padding(.vertical, 2).overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
            }
            .frame(width: 170, alignment: .leading)

            HStack(spacing: 8) {
                editorColorButton(label: "M", rgb: pair.main, selected: poolTarget?.themeID == t.id && poolTarget?.role == 0) {
                    poolTarget = (poolTarget?.themeID == t.id && poolTarget?.role == 0) ? nil : (t.id, 0)
                }
                editorColorButton(label: "S", rgb: pair.secondary, selected: poolTarget?.themeID == t.id && poolTarget?.role == 1) {
                    poolTarget = (poolTarget?.themeID == t.id && poolTarget?.role == 1) ? nil : (t.id, 1)
                }
                Button {
                    update(s) {
                        let p = LColorSets.pairColors($0.themes[ti])
                        $0.themes[ti].colors = [p.secondary, p.main]
                    }
                } label: {
                    Image(systemName: "arrow.left.arrow.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(Tokens.muted)
                        .frame(width: 22, height: 22)
                        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .help(L("cs.ed.swap", en: "Swap Main and Secondary colors"))
            }
            .frame(width: 280, alignment: .leading)

            rigPreview([pair.main, pair.secondary])
            Spacer(minLength: 0)
            LNativePopUp(title: L("cs.ed.more", en: "Slot"), indicator: false, symbol: "ellipsis") {   // [aklight] native
                [LMenu.item(L("cs.ed.up", en: "Move up"), enabled: ti != 0) { update(s) { $0.themes.swapAt(ti, ti - 1) } },
                 LMenu.item(L("cs.ed.down", en: "Move down"), enabled: ti != s.themes.count - 1) { update(s) { $0.themes.swapAt(ti, ti + 1) } },
                 LMenu.divider,
                 LMenu.item(L("cs.ed.delTheme", en: "Delete slot"), enabled: s.themes.count > 1) { update(s) { $0.themes.remove(at: ti) } }]
            }
            .fixedSize()
        }
        .frame(height: 40)
    }

    private func editorColorButton(label: String, rgb: [Int], selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(label).font(Typo.label(8.5)).foregroundStyle(Tokens.faint)
                Rectangle()
                    .fill(LColorSets.color(rgb))
                    .frame(width: 16, height: 14)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.75))
                Text(cs.colorName(forRGB: rgb))
                    .font(Typo.small)
                    .foregroundStyle(selected ? Tokens.hi : Tokens.text)
                    .lineLimit(1)
            }
            .padding(.horizontal, 6)
            .frame(width: 120, height: 24, alignment: .leading)
            .background(selected ? Tokens.cobaltWash : Tokens.bg)
            .overlay(Rectangle().stroke(selected ? Tokens.cobaltText : Tokens.line, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func editorPoolStrip(_ s: Lighting.ColorSet, _ ti: Int, _ t: Lighting.ColorTheme, role: Int) -> some View {
        let pair = LColorSets.pairColors(t)
        let currentRGB = role == 0 ? pair.main : pair.secondary
        return HStack(spacing: Tokens.s3) {
            Text(role == 0 ? L("cs.role.main", en: "MAIN") : L("cs.role.sec", en: "SECONDARY"))
                .font(Typo.label(9))
                .tracking(1.0)
                .foregroundStyle(Tokens.cobaltText)
                .frame(width: 68, alignment: .leading)
            HStack(spacing: 3) {
                ForEach(cs.availablePool) { pc in
                    let picked = pc.rgb == currentRGB
                    Button {
                        update(s) {
                            let p = LColorSets.pairColors($0.themes[ti])
                            $0.themes[ti].colors = role == 0 ? [pc.rgb, p.secondary] : [p.main, pc.rgb]
                        }
                    } label: {
                        Rectangle()
                            .fill(LColorSets.color(pc.rgb))
                            .frame(width: 18, height: 18)
                            .overlay(Rectangle().stroke(picked ? Tokens.hi : Tokens.line, lineWidth: picked ? 2 : 0.75))
                    }
                    .buttonStyle(.plain)
                    .help(pc.name)
                }
            }
            Spacer(minLength: 4)
            LColorWell(rgb: currentRGB) { newRGB in
                update(s) {
                    let p = LColorSets.pairColors($0.themes[ti])
                    $0.themes[ti].colors = role == 0 ? [newRGB, p.secondary] : [p.main, newRGB]
                }
            }
        }
        .padding(.horizontal, Tokens.s2)
        .padding(.vertical, 6)
        .background(Tokens.bg)
        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.75))
    }

    /// The colours as the rig makes them: the wedges' recipe (amber / UV / white dies) and the bars' RGB.
    private func rigPreview(_ colors: [[Int]]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 1) {
                ForEach(Array(colors.enumerated()), id: \.offset) { _, c in
                    Rectangle().fill(LColorSets.color(cs.ink(c)?.wedge_looks ?? c)).frame(width: 22, height: 9)
                        .help(recipe(cs.ink(c)))
                }
            }
            HStack(spacing: 1) {
                ForEach(Array(colors.enumerated()), id: \.offset) { _, c in
                    Rectangle().fill(LColorSets.color(cs.ink(c)?.bar_looks ?? c)).frame(width: 22, height: 5)
                }
            }
        }
    }

    private func recipe(_ k: Lighting.ColorInk?) -> String {
        guard let k, k.wedge.count == 6 else { return "" }
        return L("cs.ed.recipe", en: "Wedge: R {r} G {g} B {b} W {w} A {a} UV {u} · bar: R {br} G {bg} B {bb}",
                 ["r": k.wedge[0], "g": k.wedge[1], "b": k.wedge[2], "w": k.wedge[3], "a": k.wedge[4], "u": k.wedge[5],
                  "br": k.bar[0], "bg": k.bar[1], "bb": k.bar[2]])
    }
}

/// A colour well: a flat square; click opens the system colour panel, edits land when the panel's colour settles.
struct LColorWell: View {
    let rgb: [Int]
    let changed: ([Int]) -> Void
    @State private var pending: Color?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ColorPicker("", selection: Binding(get: { pending ?? LColorSets.color(rgb) }, set: { pending = $0 }), supportsOpacity: false)
            .labelsHidden()
            .frame(width: 34, height: 24)
            .task(id: pending.map { "\($0)" } ?? "") {
                // the panel streams colours while you drag: commit once it rests (one undo step)
                guard let p = pending else { return }
                try? await Task.sleep(for: .milliseconds(450))
                guard !Task.isCancelled, let c = NSColor(p).usingColorSpace(.sRGB) else { return }
                let v = [c.redComponent, c.greenComponent, c.blueComponent].map { Int(($0 * 255).rounded().clamped(0, 255)) }
                pending = nil
                if v != rgb { changed(v) }
            }
    }
}

private extension CGFloat {
    func clamped(_ a: CGFloat, _ b: CGFloat) -> CGFloat { Swift.min(Swift.max(self, a), b) }
}
