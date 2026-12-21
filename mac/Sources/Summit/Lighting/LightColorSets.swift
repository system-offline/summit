// [colorsets] Colour sets: a global colour theme for the night (perform/LIGHTING_COLORSETS.md).
// A colour set ("Saturday club") holds a few themes ("Green", "Blue", "Red"), each a handful of colours.
// With a set chosen, one of its themes is the night's: every show plays in its colours, and a click on another
// theme crossfades every deck to that variant over two bars. "None" = the shows' own colours (nothing runs).
//
// - `LColorSets`: the sets (the engine's colorsets.json), the night's choice (remembered), undo for edits.
// - `LColorSetControl`: the Lighting toolbar's control next to Energy: set menu + one chip per theme.
// - `LColorSetPicker`: the Generate sheet's "Colour set" row ("Generate with Saturday club").
// - `LColorSetEditor`: create / rename / delete sets and themes, colours with a colour well, the rig preview.
import AppKit
import PerformEngine
import SummitUI
import SwiftUI

@MainActor @Observable
final class LColorSets {
    static let shared = LColorSets()

    private(set) var sets: [Lighting.ColorSet] = []
    private(set) var loaded = false
    /// The night's set and theme ("" = no colour set). Remembered across launches.
    private(set) var activeSet: String = UserDefaults.standard.string(forKey: "light.colorset") ?? ""
    private(set) var activeTheme: String = UserDefaults.standard.string(forKey: "light.colortheme") ?? ""
    /// The editor (an in-place panel over the Lighting screen; Esc or a click outside closes it).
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

    var currentSet: Lighting.ColorSet? { sets.first { $0.id == activeSet } }
    var currentTheme: Lighting.ColorTheme? { currentSet?.themes.first { $0.id == activeTheme } }

    /// Perform's engine when it runs, else the generation worker (editing works with lighting off).
    private func withLighting<T>(_ f: (Lighting) throws -> T) -> T? {
        if let e = PerformModel.shared.engine { return try? f(e.lighting) }
        let m = LightModel.shared
        guard let w = try? m.acquireWorker() else { return nil }
        defer { m.releaseWorker() }
        return try? f(w.lighting)
    }

    func load() {
        guard let l = withLighting({ $0.colorSets() }), let list = l else { return }
        sets = list.sets
        if let d = list.disk { disk = (d.bytes, d.files) }
        loaded = true
        // a set or theme that is gone: no colour set
        if !activeSet.isEmpty, currentSet == nil { choose(nil) }
        else if !activeSet.isEmpty, currentTheme == nil, let t = currentSet?.themes.first { pick(t.id) }
        fetchInks()
    }

    func ensureLoaded() { if !loaded { load() } }

    /// Tests: these sets and this choice, without the engine or the defaults.
    func inject(_ sets: [Lighting.ColorSet], set: String, theme: String) {
        self.sets = sets; loaded = true; activeSet = set; activeTheme = theme
    }

    // MARK: the night's choice

    /// Choose a set (its first theme plays) or none.
    func choose(_ id: String?) {
        let s = id.flatMap { i in sets.first { $0.id == i } }
        activeSet = s?.id ?? ""
        activeTheme = s?.themes.first?.id ?? ""
        remember()
        send()
    }

    /// Play one of the active set's themes (a crossfade of every deck over two bars).
    func pick(_ themeID: String) {
        guard currentSet?.themes.contains(where: { $0.id == themeID }) == true else { return }
        activeTheme = themeID
        remember()
        send()
    }

    /// ⌥⌘1 … ⌥⌘6: the active set's themes by position.
    func pick(index: Int) {
        ensureLoaded()
        guard let s = currentSet, index < s.themes.count else { return }
        pick(s.themes[index].id)
    }

    private func remember() {
        guard !LightModel.isSnapshot else { return }
        UserDefaults.standard.set(activeSet, forKey: "light.colorset")
        UserDefaults.standard.set(activeTheme, forKey: "light.colortheme")
    }

    private func send() {
        if let l = LightModel.shared.liveLighting { apply(to: l) }
    }

    /// Lighting was just enabled: play the remembered theme.
    func apply(to l: Lighting) {
        do { try l.setColorSet(activeSet, theme: activeTheme) }
        catch {   // the set is gone from the file: no colour set
            activeSet = ""; activeTheme = ""; remember()
            try? l.setColorSet("", theme: "")
        }
    }

    func refreshStatus() {
        guard let l = LightModel.shared.liveLighting, !activeSet.isEmpty else { if !decks.isEmpty { decks = [] }; return }
        decks = l.colorSetStatus()?.decks ?? []
    }

    // MARK: editing (undoable)

    func save(_ new: [Lighting.ColorSet], undoable: Bool = true) {
        guard new != sets else { return }
        if undoable { undoStack.append(sets); redoStack.removeAll(); if undoStack.count > 100 { undoStack.removeFirst() } }
        write(new)
    }

    private func write(_ new: [Lighting.ColorSet]) {
        let saved = withLighting { try $0.saveColorSets(new) } ?? new
        sets = saved
        if !activeSet.isEmpty, currentSet == nil { choose(nil) }
        else if !activeSet.isEmpty, currentTheme == nil, let t = currentSet?.themes.first { pick(t.id) }
        else if !activeSet.isEmpty { send() }   // its colours may have changed
        if let d = withLighting({ $0.colorSets()?.disk }), let d { disk = (d.bytes, d.files) }
        fetchInks()
    }

    func undo() { guard let prev = undoStack.popLast() else { return }; redoStack.append(sets); write(prev) }
    func redo() { guard let next = redoStack.popLast() else { return }; undoStack.append(sets); write(next) }

    /// A track's variant in a theme (made now if it is not stored) and why.
    func variant(trackId: String, set: String, theme: String) -> Lighting.ColorVariant? {
        withLighting { $0.colorVariant(trackId: trackId, set: set, theme: theme) } ?? nil
    }

    func ink(_ rgb: [Int]) -> Lighting.ColorInk? { inks[rgb.map(String.init).joined(separator: ",")] }

    private func fetchInks() {
        var want: [[Int]] = []
        for s in sets { for t in s.themes { for c in t.colors where ink(c) == nil && !want.contains(c) { want.append(c) } } }
        guard !want.isEmpty, let r = withLighting({ $0.colorInks(want) }), let r else { return }
        for k in r.colors { inks[k.rgb.map(String.init).joined(separator: ",")] = k }
    }

    /// A new set: three themes to start from (the user's own colours replace them).
    func newSet() -> Lighting.ColorSet {
        let n = sets.count + 1
        return Lighting.ColorSet(name: n == 1 ? L("cs.new.first", en: "My colour set") : L("cs.new.n", en: "Colour set {n}", ["n": n]), themes: [
            Lighting.ColorTheme(name: L("cs.t.green", en: "Green"), colors: [[0, 255, 60], [150, 255, 0], [0, 190, 255], [255, 255, 255]]),
            Lighting.ColorTheme(name: L("cs.t.blue", en: "Blue"), colors: [[0, 30, 255], [0, 190, 255], [130, 0, 255], [255, 255, 255]]),
            Lighting.ColorTheme(name: L("cs.t.red", en: "Red"), colors: [[255, 0, 0], [255, 60, 0], [255, 190, 0], [255, 255, 255]]),
        ])
    }

    static func color(_ rgb: [Int]) -> Color {
        Color(red: Double(rgb.count > 0 ? rgb[0] : 0) / 255, green: Double(rgb.count > 1 ? rgb[1] : 0) / 255, blue: Double(rgb.count > 2 ? rgb[2] : 0) / 255)
    }

    /// The line for a deck's variant: "generated with the show" / "recoloured from its own colours" / "being made".
    static func sourceText(_ s: String) -> String {
        switch s {
        case "stored": return L("cs.src.stored", en: "ready (made with the show, or earlier)")
        case "generated": return L("cs.src.generated", en: "generated now from the track's analysis")
        case "derived": return L("cs.src.derived", en: "recoloured from the show's own colours")
        case "pending": return L("cs.src.pending", en: "being made…")
        default: return L("cs.src.none", en: "no show")
        }
    }
}

/// The timeline's "why": which theme the show plays in tonight, and whether that variant was generated with the
/// show or recoloured from its own colours (tooltip). Nothing when no colour set is active.
struct LColorThemeTag: View {
    let trackId: String
    private var cs: LColorSets { LColorSets.shared }
    @State private var why: (key: String, text: String, source: String)?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let s = cs.currentSet, let t = cs.currentTheme {
            let key = "\(trackId)|\(s.id)|\(t.id)|\(t.colors)"
            HStack(spacing: 4) {
                LColorStrip(colors: t.colors, size: 7)
                Text(t.name).font(Typo.label(9)).foregroundStyle(Tokens.text).lineLimit(1)
                if let w = why, w.key == key, w.source == "derived" {
                    Text(L("cs.tag.derived", en: "recoloured")).font(Typo.label(8.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                }
            }
            .fixedSize()
            .help(why?.key == key ? why!.text : L("cs.tag.h", en: "Colour set {s} · theme {t}", ["s": s.name, "t": t.name]))
            .task(id: key) {
                guard !LightModel.isSnapshot || ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] != nil else { return }
                let v = LColorSets.shared.variant(trackId: trackId, set: s.id, theme: t.id)
                why = (key, v?.why ?? "", v?.source ?? "")
            }
        }
    }
}

/// A theme's colours as a strip of small squares (flat, hairline edge so whites show).
struct LColorStrip: View {
    let colors: [[Int]]
    var size: CGFloat = 9
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 1) {
            ForEach(Array(colors.prefix(6).enumerated()), id: \.offset) { _, c in
                Rectangle().fill(LColorSets.color(c)).frame(width: size, height: size)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.5))
            }
        }
    }
}

// MARK: - Lighting toolbar

/// Next to Energy: "Colours [Saturday club ▾]  [Green] [Blue] [Red]". One click plays a theme.
struct LColorSetControl: View {
    private var cs: LColorSets { LColorSets.shared }
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        // Widest first; a narrow window drops the theme names, then shortens the set's name and the swatches, then the
        // label, so Output and the level's status never get pushed or cut.
        ViewThatFits(in: .horizontal) {
            row(label: true, nameChars: 24, names: true, swatches: 6)
            row(label: true, nameChars: 24, names: false, swatches: 6)
            row(label: true, nameChars: 14, names: false, swatches: 1)
            row(label: false, nameChars: 10, names: false, swatches: 1)
        }
        .help(help)
        .onAppear { cs.ensureLoaded() }
        .task(id: m.isOn) {
            guard m.isOn, !LightModel.isSnapshot else { return }
            while !Task.isCancelled {
                cs.refreshStatus()
                try? await Task.sleep(for: .milliseconds(900))
            }
        }
    }

    /// The set's name as the menu shows it: at most `n` characters.
    static func short(_ name: String, _ n: Int = 24) -> String { name.count <= n ? name : String(name.prefix(n - 1)).trimmingCharacters(in: .whitespaces) + "…" }

    private func row(label: Bool, nameChars: Int, names: Bool, swatches: Int) -> some View {
        HStack(spacing: Tokens.s2) {
            if label {
                Text(L("cs.colours", en: "Colours")).labelStyle(11, color: cs.activeSet.isEmpty ? Tokens.muted : Tokens.hi).fixedSize()
            }
            // [aklight] native pull-down; items built when it opens
            LNativePopUp(title: Self.short(cs.currentSet?.name ?? L("cs.noneS", en: "None"), nameChars), accessibilityLabel: L("cs.colours", en: "Colours"),
                         itemsKey: AnyHashable([cs.activeSet] + cs.sets.flatMap { [$0.id, $0.name] }),
                         items: {
                             let cs = LColorSets.shared
                             var r = [LMenu.item((cs.activeSet.isEmpty ? "✓  " : "    ") + L("cs.none", en: "None: each show's own colours")) { cs.choose(nil) }]
                             if !cs.sets.isEmpty { r.append(LMenu.divider) }
                             for s in cs.sets { r.append(LMenu.item((s.id == cs.activeSet ? "✓  " : "    ") + s.name) { cs.choose(s.id) }) }
                             r.append(LMenu.divider)
                             r.append(LMenu.item(L("cs.edit", en: "Edit colour sets…")) { cs.editorSelection = cs.activeSet.isEmpty ? nil : cs.activeSet; cs.editorOpen = true })
                             return r
                         })
            .fixedSize()
            .accessibilityLabel(L("cs.colours", en: "Colours"))
            .uiAnchor("light.top.colorset")
            if let s = cs.currentSet {
                chips(s, names: names, swatches: swatches)
                    .uiAnchor("light.top.themes")
            }
        }
        .fixedSize()
    }

    private func chips(_ s: Lighting.ColorSet, names: Bool, swatches: Int = 6) -> some View {
        HStack(spacing: Tokens.s1) {
            ForEach(Array(s.themes.enumerated()), id: \.element.id) { i, t in
                let on = t.id == cs.activeTheme
                Button { cs.pick(t.id) } label: {
                    HStack(spacing: 5) {
                        LColorStrip(colors: Array(t.colors.prefix(swatches)), size: 7)
                        if names { Text(t.name).lineLimit(1) } else if swatches == 1 { Text("\(i + 1)") }
                    }
                }
                .buttonStyle(FlatButtonStyle(on ? .primary : .outline, active: on, compact: true))
                .fixedSize()
                .help(L("cs.chip.h", en: "{t}: play every show in these colours (crossfades over two bars). ⌥⌘{n}", ["t": t.name, "n": i + 1]))
                .accessibilityLabel(t.name)
            }
        }
        .fixedSize()
    }

    private var help: String {
        guard let s = cs.currentSet, let t = cs.currentTheme else {
            return L("cs.help.none", en: "Colour set: a few themes for the night (e.g. green, then blue, then red). Choose a set, then click a theme: every show plays in its colours, and a change crossfades over two bars. None: each show's own colours.")
        }
        var lines = [L("cs.help.on", en: "{s} · theme {t}: every show plays in these colours.", ["s": s.name, "t": t.name])]
        for (i, d) in cs.decks.enumerated() where !d.source.isEmpty {
            lines.append(L("cs.help.deck", en: "Deck {n}: {why}", ["n": i + 1, "why": LColorSets.sourceText(d.source)]))
        }
        return lines.joined(separator: "\n")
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
            Text(L("cs.sheet.inline", en: "Colour set")).font(Typo.small).foregroundStyle(Tokens.muted)
            menu
            if let s = chosen {
                ForEach(s.themes) { t in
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
            var i = [LMenu.item(L("cs.none", en: "None: each show's own colours"), checked: cur.isEmpty) { p.wrappedValue.colorset = "" }]
            if !cs.sets.isEmpty { i.append(LMenu.divider) }
            i += cs.sets.map { s in LMenu.item(s.name, checked: cur == s.id) { p.wrappedValue.colorset = s.id } }
            return i
        }
        .fixedSize()
        .uiAnchor("light.sheet.colorset")
    }

    private var full: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(L("cs.sheet.title", en: "Colour set")).labelStyle(10).frame(width: 110, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: Tokens.s2) {
                    menu
                    if let s = chosen {
                        ForEach(s.themes) { t in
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
            return L("cs.sheet.h.on", en: "Generate with {s}: the same show is also made in each of its {n} themes (same plan, the theme's colours; about a millisecond each). Pick the theme on the Lighting toolbar.", ["s": s.name, "n": s.themes.count])
        }
        if let a = cs.currentSet {
            return L("cs.sheet.h.playing", en: "{s} is playing: shows made without it are recoloured into its themes the first time they play. Choose it here to make them with the show.", ["s": a.name])
        }
        return L("cs.sheet.h.none", en: "None: the show in its own colours. A colour set makes it in each of the set's themes too.")
    }
}

// MARK: - Editor

/// Create / rename / delete sets and themes; colours with a colour well; how the rig makes them. Undoable (⌘Z);
/// Esc or a click outside closes it.
struct LColorSetEditor: View {
    private var cs: LColorSets { LColorSets.shared }
    @State private var selection: String?
    @State private var draftName: [String: String] = [:]

    private var current: Lighting.ColorSet? { cs.sets.first { $0.id == (selection ?? cs.sets.first?.id) } }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s3) {
            HStack(alignment: .firstTextBaseline) {
                Text(L("cs.ed.title", en: "Colour sets")).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi)
                Spacer()
                Button { cs.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).disabled(!cs.canUndo)
                    .screenShortcut("z", modifiers: .command).help(L("cs.ed.undo", en: "Undo (⌘Z)"))
                Button { cs.redo() } label: { Image(systemName: "arrow.uturn.forward") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).disabled(!cs.canRedo)
                    .screenShortcut("z", modifiers: [.command, .shift]).help(L("cs.ed.redo", en: "Redo (⇧⌘Z)"))
                Button { close() } label: { Image(systemName: "xmark") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).help(L("cs.ed.close", en: "Close (Esc)"))
            }
            Text(L("cs.ed.sub", en: "A set is the themes for one night; a theme is a few colours, the first leading. White is always allowed for strobes and hits. On the Lighting toolbar, choose the set and click a theme."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            HelpHint(L("cs.ed.hint", en: "Click a colour to change it; right-click to move or remove it. Renaming keeps the shows' variants; changing a colour makes new ones the next time a show plays."))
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
                Text(L("cs.ed.disk", en: "Variants on disk: {mb} in {n} files (a theme adds about 16 KB a generated track)", ["mb": ByteCountFormatter.string(fromByteCount: Int64(cs.disk.bytes), countStyle: .file), "n": cs.disk.files]))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer()
                Button(L("cs.ed.done", en: "Done")) { close() }
                    .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.cancelAction)
            }
        }
        .padding(Tokens.s6)
        .frame(width: 860)
        .frame(minHeight: 420, maxHeight: 640)
        .background(Tokens.panel)
        .overlay(Rectangle().stroke(Tokens.line))
        .onExitCommand { close() }
        .onAppear {
            cs.ensureLoaded()
            selection = cs.editorSelection ?? cs.sets.first?.id
        }
        .uiAnchor("light.colorsets.editor")
    }

    private func close() { cs.editorOpen = false }

    private var setList: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(cs.sets) { s in
                let on = s.id == current?.id
                Button { selection = s.id } label: {
                    HStack(spacing: 6) {
                        Text(s.name).font(Typo.body(12)).foregroundStyle(on ? Tokens.hi : Tokens.text).lineLimit(1)
                        Spacer(minLength: 4)
                        if s.id == cs.activeSet { Image(systemName: "dot.radiowaves.left.and.right").font(.system(size: 9)).foregroundStyle(Tokens.green).help(L("cs.ed.playing", en: "Playing now")) }
                    }
                    .padding(.horizontal, 8).frame(height: 26)
                    .background(on ? Tokens.hover : Color.clear)
                    .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.sign).frame(width: 2) } }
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
            Text(L("cs.ed.empty", en: "No colour sets yet.")).font(Typo.body(13)).foregroundStyle(Tokens.text)
            Text(L("cs.ed.empty2", en: "Make one for a night: e.g. a green theme for the first half hour, then blue, then red. Each theme is a few colours; the shows keep their patterns, levels and strobes."))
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
                    .onSubmit { commitName(s) }
                    .padding(.vertical, 3).overlay(alignment: .bottom) { Hairline() }
                Spacer()
                Button(role: .destructive) {
                    var all = cs.sets; all.removeAll { $0.id == s.id }; cs.save(all)
                    selection = cs.sets.first?.id
                } label: { Label(L("cs.ed.delSet", en: "Delete set"), systemImage: "trash") }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true))
                .help(L("cs.ed.delSet.h", en: "Delete this set (⌘Z brings it back)"))
            }
            .onChange(of: selection) { _, _ in draftName = [:] }
            HStack(spacing: Tokens.s4) {
                Text(L("cs.ed.theme", en: "Theme")).labelStyle(9).frame(width: 150, alignment: .leading)
                Text(L("cs.ed.colours", en: "Colours (first leads)")).labelStyle(9).frame(width: 300, alignment: .leading)
                Text(L("cs.ed.rig", en: "On the rig: wedges · bars")).labelStyle(9)
            }
            ForEach(Array(s.themes.enumerated()), id: \.element.id) { ti, t in
                themeRow(s, ti, t)
                Hairline(color: Tokens.lineSoft)
            }
            if s.themes.count < 6 {
                Button {
                    update(s) { $0.themes.append(Lighting.ColorTheme(name: L("cs.ed.themeN", en: "Theme {n}", ["n": $0.themes.count + 1]), colors: [[255, 255, 255]])) }
                } label: { Label(L("cs.ed.addTheme", en: "Add theme"), systemImage: "plus") }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true))
            }
        }
        .padding(.vertical, Tokens.s2)
    }

    private func commitName(_ s: Lighting.ColorSet) {
        guard let n = draftName[s.id]?.trimmingCharacters(in: .whitespaces), !n.isEmpty, n != s.name else { return }
        update(s) { $0.name = n }
    }

    @ViewBuilder private func themeRow(_ s: Lighting.ColorSet, _ ti: Int, _ t: Lighting.ColorTheme) -> some View {
        HStack(alignment: .center, spacing: Tokens.s4) {
            HStack(spacing: 4) {
                Text("\(ti + 1)").font(Typo.mono(10)).foregroundStyle(Tokens.faint).frame(width: 12)
                TextField("", text: Binding(get: { draftName[t.id] ?? t.name }, set: { draftName[t.id] = $0 }))
                    .textFieldStyle(.plain).font(Typo.body(12)).frame(width: 120)
                    .onSubmit {
                        guard let n = draftName[t.id]?.trimmingCharacters(in: .whitespaces), !n.isEmpty, n != t.name else { return }
                        update(s) { $0.themes[ti].name = n }
                    }
                    .padding(.vertical, 2).overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
            }
            .frame(width: 150, alignment: .leading)
            HStack(spacing: 6) {
                ForEach(Array(t.colors.enumerated()), id: \.offset) { ci, c in
                    LColorWell(rgb: c) { new in update(s) { $0.themes[ti].colors[ci] = new } }
                        .contextMenu {
                            Button(L("cs.ed.earlier", en: "Move earlier")) { update(s) { $0.themes[ti].colors.swapAt(ci, ci - 1) } }.disabled(ci == 0)
                            Button(L("cs.ed.later", en: "Move later")) { update(s) { $0.themes[ti].colors.swapAt(ci, ci + 1) } }.disabled(ci == t.colors.count - 1)
                            Divider()
                            Button(L("cs.ed.remove", en: "Remove")) { update(s) { $0.themes[ti].colors.remove(at: ci) } }.disabled(t.colors.count <= 1)
                        }
                        .help(ci == 0 ? L("cs.ed.lead", en: "The leading colour (the room colour). Right-click to move or remove.") : L("cs.ed.col", en: "Right-click to move or remove"))
                }
                if t.colors.count < 6 {
                    Button { update(s) { $0.themes[ti].colors.append([255, 255, 255]) } } label: { Image(systemName: "plus").font(.system(size: 10, weight: .semibold)) }
                        .buttonStyle(FlatButtonStyle(.ghost, compact: true)).help(L("cs.ed.addCol", en: "Add a colour"))
                }
            }
            .frame(width: 300, alignment: .leading)
            rigPreview(t)
            Spacer(minLength: 0)
            LNativePopUp(title: L("cs.ed.more", en: "Theme"), indicator: false, symbol: "ellipsis") {   // [aklight] native
                [LMenu.item(L("cs.ed.up", en: "Move up"), enabled: ti != 0) { update(s) { $0.themes.swapAt(ti, ti - 1) } },
                 LMenu.item(L("cs.ed.down", en: "Move down"), enabled: ti != s.themes.count - 1) { update(s) { $0.themes.swapAt(ti, ti + 1) } },
                 LMenu.divider,
                 LMenu.item(L("cs.ed.delTheme", en: "Delete theme"), enabled: s.themes.count > 1) { update(s) { $0.themes.remove(at: ti) } }]
            }
            .fixedSize()
        }
        .frame(height: 40)
    }

    /// The colours as the rig makes them: the wedges' recipe (amber / UV / white dies) and the bars' RGB.
    private func rigPreview(_ t: Lighting.ColorTheme) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 1) {
                ForEach(Array(t.colors.enumerated()), id: \.offset) { _, c in
                    Rectangle().fill(LColorSets.color(cs.ink(c)?.wedge_looks ?? c)).frame(width: 16, height: 9)
                        .help(recipe(cs.ink(c)))
                }
            }
            HStack(spacing: 1) {
                ForEach(Array(t.colors.enumerated()), id: \.offset) { _, c in
                    Rectangle().fill(LColorSets.color(cs.ink(c)?.bar_looks ?? c)).frame(width: 16, height: 5)
                }
            }
        }
        .overlay(alignment: .trailing) {
            if !t.colors.contains(where: { cs.ink($0)?.white == true }) {
                Text(L("cs.ed.plusWhite", en: "+ white")).font(Typo.label(8)).foregroundStyle(Tokens.faint).fixedSize().offset(x: 44)
                    .help(L("cs.ed.plusWhite.h", en: "No white listed: strobes and hits still flash white"))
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
