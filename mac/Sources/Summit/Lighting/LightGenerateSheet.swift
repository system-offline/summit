import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// [rows] The Generate / Regenerate sheet (Lighting settings review, 2026-12-20): five questions in the order you
/// think about a night (Feel · Busy · Flash · Colours · Effects), Fine tune and Variation folded below, the rest in
/// the Expert sheet. Regenerate opens with that show's settings and changes only that show; your defaults for new
/// shows change only with "Use these for every new show". Cancel changes nothing.
struct LightGenerateSheet: View {
    let ids: [String]
    /// The window's height when known (tests, snapshots); else the key window's.
    var windowHeight: CGFloat? = nil
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var p = LightModel.shared.sheetStart ?? LightModel.shared.params
    @State private var remember = false
    @State private var expert = false
    @AppStorage("light.sheet.fine") private var fineOpen = false
    @AppStorage("light.sheet.variation") private var variationOpen = false
    @AppStorage("light.sheet.moves") private var movesOpen = false
    /// [seeds] the first track's show: its variation (nil = no show / made before params were stored)
    @State private var stored: LightStoredVariation?
    /// [rows] this show's Big moments: picked, and left out with why (single track with a show)
    @State private var ideasReport: LightIdeasReport?
    @State private var momentsOpen = false
    /// [rig] The settings' height when the sheet opened, kept until it closes: opening Fine tune, the moves or a banner
    /// scrolls inside the sheet and never changes its size (nil = not measured yet).
    @State private var contentH: CGFloat?
    private var m: LightModel { LightModel.shared }

    static let width: CGFloat = 660
    static let labelW: CGFloat = 84

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1).truncationMode(.middle)
                .help(title)
            LightRowsPreview(p: p).uiAnchor("lsheet.preview")
            Hairline()
            ScrollViewReader { reader in
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    main.uiAnchor("lsheet.main")
                    Hairline()
                    effects.uiAnchor("lsheet.effects")
                    Hairline()
                    folds.uiAnchor("lsheet.folds")
                }
                .padding(.trailing, 6)
                .uiAnchor("light.sheet.content")   // [lightfit] the settings' own height (the sheet scrolls when capped)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { if contentH == nil, $0 > 100 { contentH = $0 } }
            }
            .scrollIndicators(.automatic)
            .onChange(of: fineOpen) { _, on in if on { withAnimation(.easeOut(duration: 0.15)) { reader.scrollTo("fine", anchor: .bottom) } } }
            .onChange(of: variationOpen) { _, on in if on { withAnimation(.easeOut(duration: 0.15)) { reader.scrollTo("variation", anchor: .bottom) } } }
            }
            .frame(minHeight: 200, idealHeight: contentH ?? 560, maxHeight: contentH ?? 560)
            .uiAnchor("lsheet.scroll")
            Hairline()
            footer.uiAnchor("lsheet.footer")
        }
        .padding(.horizontal, 22).padding(.vertical, 18)
        .frame(width: Self.width)
        .frame(maxHeight: maxSheetHeight)
        .fixedSize(horizontal: true, vertical: false)
        .background(Tokens.panel)
        .uiAnchor("lsheet")
        .onAppear {
            if ids.count == 1 { stored = LightStoredVariation.load(ids[0]); ideasReport = LightIdeasReport.load(ids[0]) }
            if p.rows == nil { p.rows = LightEffectRows() }
        }
        .sheet(isPresented: $expert) { LightExpertSheet(p: $p) }
    }

    /// The sheet never grows past its window, so the buttons stay on screen; the main sections fit at 1512×945.
    private var maxSheetHeight: CGFloat {
        // The window the sheet sits over, never the sheet itself: while the sheet is open it is the key window, and
        // measuring it made every click or slider move shrink the sheet by 40 pt down to the floor.
        let win = windowHeight ?? Self.hostWindowHeight() ?? NSScreen.main?.visibleFrame.height ?? 900
        return max(480, win - 40)
    }

    /// Height of the app window under the sheet (a sheet's own window is resolved to its parent).
    static func hostWindowHeight(main: NSWindow? = NSApp.mainWindow, key: NSWindow? = NSApp.keyWindow) -> CGFloat? {
        func host(_ w: NSWindow?) -> NSWindow? {
            var w = w
            while let s = w?.sheetParent { w = s }
            return w
        }
        return (host(main) ?? host(key))?.frame.height
    }

    // MARK: Feel · Busy · Flash · Colours

    @ViewBuilder private var main: some View {
        VStack(alignment: .leading, spacing: 9) {
            row(L("lsheet.feel", en: "Feel")) {
                VStack(alignment: .leading, spacing: 3) {
                    Segmented(selection: Binding(get: { p.style }, set: { p = p.withFeel($0) }),
                              options: LightGenParams.styles.map { ($0, LightNames.style($0)) }, compact: true)
                        .fixedSize()
                    HStack(spacing: 6) {
                        Text(feelLine).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).truncationMode(.tail)
                            .help(feelLine)
                        let n = p.feelChanges.count
                        if n > 0 {
                            Text(L("lsheet.changes", en: "{n} changes from {f}", ["n": n, "f": LightNames.style(p.style)]))
                                .font(Typo.small).foregroundStyle(Color.orange.opacity(0.9)).lineLimit(1).fixedSize()
                            Button(L("lsheet.reset", en: "Reset")) { p = resetToFeel() }
                                .buttonStyle(.plain).font(Typo.small).foregroundStyle(Tokens.cyan).fixedSize()
                                .help(L("lsheet.reset.h", en: "Every control back to the {f} feel, every effect on Auto (the colors and the variation stay)", ["f": LightNames.style(p.style)]))
                        }
                    }
                    .frame(height: 15, alignment: .leading)
                }
            }
            scale(L("lsheet.busy", en: "Busy"), $p.movement, lo: L("lsheet.calm", en: "Calm"), hi: L("lsheet.busyHi", en: "Busy"),
                  help: busyHelp, changed: p.feelChanges.contains("busy"), anchor: "lsheet.busy", tip: busyTip)
            scale(L("lsheet.flash", en: "Flash"), $p.strobe, lo: L("lsheet.none", en: "None"), hi: L("lsheet.every", en: "Every hit"),
                  help: flashHelp, changed: p.feelChanges.contains("flash"), anchor: "lsheet.flash")
            row(L("lsheet.colours", en: "Colors")) {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 10) {
                        LightColoursPicker(p: $p)
                        Spacer(minLength: 8)
                        Text(L("lsheet.change", en: "Change")).font(Typo.small).foregroundStyle(Tokens.muted)
                        Segmented(selection: Binding(get: { LightGenParams.changeBucket(p.colour_variety) },
                                                     set: { p.colour_variety = LightGenParams.changeValue($0) }),
                                  options: [("track", L("lsheet.perTrack", en: "Per track")),
                                            ("section", L("lsheet.perSection", en: "Per section")),
                                            ("phrase", L("lsheet.perPhrase", en: "Per phrase"))], compact: true)
                            .fixedSize()
                            .help(p.palette != "auto"
                                  ? L("lsheet.change.hp", en: "How often the palette moves on: one for the track, per section, or per phrase")
                                  : L("lsheet.change.hs", en: "With schemes: per track = one scheme; per section = a second scheme for the drops; per phrase = also one for the breakdowns"))
                        dot(p.feelChanges.contains("change"))
                    }
                    Text(LightColoursPicker.help(p)).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).truncationMode(.tail)
                        .frame(height: 15, alignment: .leading)
                    LColorSetPicker(p: $p, inline: true)   // [colorsets] "Generate with <colour set>" (LightColorSets.swift)
                }
            }
        }
    }

    private var feelLine: String {
        switch p.style {
        case "chill": L("lsheet.f.chill", en: "Chill: soft pulses and washes, no strobe, colors change slowly.")
        case "party": L("lsheet.f.party", en: "Party: busy chases and runs, more strobe, colors change every phrase.")
        case "big_room": L("lsheet.f.big", en: "Big room: big moves from the center, strobe on every drop, long builds.")
        case "restraint": L("lsheet.f.restraint", en: "Restraint: whites until color is earned, slow sheets, one light in the quiet parts.")
        default: L("lsheet.f.club", en: "Club: driving chases on the beat, strobe on drop hits, colors change per section.")
        }
    }

    /// Busy does more than "busy": the line says what this value does (the Effects Guide has every threshold).
    private var busyHelp: String {
        switch p.movement {
        case ..<0.15: L("lsheet.busy.0", en: "Still washes: no chases and no moves at all")
        case ..<0.3: L("lsheet.busy.1", en: "Slow pulses and washes, a few moves, no fills at phrase ends")
        case ..<0.55: L("lsheet.busy.2", en: "On the beat; a move in about half the phrases")
        case ...0.8: L("lsheet.busy.3", en: "Chases and moves most of the time; quiet parts stay calm")
        default: L("lsheet.busy.4", en: "Everything on 8ths, a move in nearly every phrase, short drop phrases")
        }
    }

    private var busyTip: String {
        L("lsheet.busy.tip", en: "Busy steers the motif (wash below 15 %, steps on 8ths above 80 %), the phrase-end fills (from 30 %), how many phrases move, how bold the Big moments are and how much the bars run patterns.")
    }

    private var flashHelp: String {
        switch p.strobe {
        case ..<0.01: L("lsheet.flash.0", en: "No strobe at all")
        case ..<0.6: L("lsheet.flash.1", en: "Strobe on drop hits and build ends")
        case ..<0.76: L("lsheet.flash.2", en: "Strobe on drop hits, build ends and every impact")
        default: L("lsheet.flash.3", en: "Longer, faster strobes on drops, builds and every impact")
        }
    }

    private func resetToFeel() -> LightGenParams {
        var q = LightGenParams.fresh(p.style)
        q.palette = p.palette; q.scheme = p.scheme; q.colorset = p.colorset
        q.seed = p.seed; q.locks = p.locks
        q.accents.safe = p.accents.safe
        return q
    }

    // MARK: Effects

    private var rows: Binding<LightEffectRows> {
        Binding(get: { p.rows ?? LightEffectRows() }, set: { p.rows = $0 })
    }

    @ViewBuilder private var effects: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(L("lsheet.effects", en: "Effects")).labelStyle(10)
                Text(L("lsheet.effects.h", en: "Every light on the rig comes from exactly one row"))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer(minLength: 8)
                Button { EGWindow.shared.open(entry: "settings.row.chases") } label: {
                    Text(L("lsheet.guide", en: "What each effect does ›")).font(Typo.small).foregroundStyle(Tokens.cyan)
                }
                .buttonStyle(.plain).fixedSize()
                .help(L("lsheet.guide.h", en: "The Effects Guide: what each row lights, where, and the names it used to have"))
            }
            if p.usesHandPicked {
                HStack(spacing: 8) {
                    Image(systemName: "hand.raised").font(.system(size: 10)).foregroundStyle(Color.orange)
                    Text(L("lsheet.hand", en: "Using your hand-picked ideas: Auto is off for Big moments"))
                        .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                    Spacer(minLength: 4)
                    Button(L("lsheet.hand.auto", en: "Use Auto")) { rows.wrappedValue.moments = "auto"; p.ideas.mode = "auto" }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                    Button(L("lsheet.hand.edit", en: "Edit…")) { expert = true }
                        .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                }
                .uiAnchor("lsheet.handBanner")
            }
            ForEach(LightRow.allCases) { r in
                effectRow(r)
                if r == .moves && movesOpen && rows.wrappedValue.moves != "off" { moveChips }
            }
        }
    }

    private func effectRow(_ r: LightRow) -> some View {
        let v = rows.wrappedValue[r]
        let off = v == "off"
        return HStack(alignment: .center, spacing: 10) {
            Text(r.name).font(Typo.small).foregroundStyle(off ? Tokens.faint : Tokens.hi)
                .frame(width: 138, alignment: .leading).lineLimit(1)
            Segmented(selection: Binding(get: { v == "hand" ? "auto" : v }, set: { rows.wrappedValue[r] = $0 }),
                      options: [("auto", L("lsheet.auto", en: "Auto")), ("on", L("lsheet.on", en: "On")), ("off", L("lsheet.off", en: "Off"))],
                      compact: true)
                .fixedSize()
                .opacity(v == "hand" ? 0.45 : 1)
            Text(r.whereShown).font(Typo.mono(9)).foregroundStyle(Tokens.muted).frame(width: 24, alignment: .leading)
                .help(L("lsheet.wb", en: "Where it shows: W = wedges, B = bars"))
            EGLink("settings.row.\(r.rawValue)")   // [guide] this row's entry in the Effects Guide
            if r == .moves && !off {
                Button { movesOpen.toggle() } label: {
                    Text(L("lsheet.moves.n", en: "{n} of {t} moves {a}", ["n": LightMotionMoves.all.count - p.motion.off.count,
                                                                         "t": LightMotionMoves.all.count, "a": movesOpen ? "⌃" : "›"]))
                        .font(Typo.small).foregroundStyle(Tokens.cyan)
                }
                .buttonStyle(.plain).fixedSize()
                .help(L("lsheet.moves.h", en: "Show the single moves: click one to leave it out"))
            }
            if r == .moments && !off, let rep = ideasReport {
                Button { momentsOpen.toggle() } label: {
                    Text(L("lsheet.moments.n", en: "{p} picked · {n} left out ›", ["p": rep.picked.filter(\.signature).count, "n": rep.notes.count]))
                        .font(Typo.small).foregroundStyle(Tokens.cyan)
                }
                .buttonStyle(.plain).fixedSize()
                .framedPopover("light moments", isPresented: $momentsOpen) { LightMomentsCard(report: rep) }
                .help(L("lsheet.moments.h", en: "What Auto picked for this show, and what it left out and why"))
            }
            Text(r.about).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
            dot(p.feelChanges.contains(r.rawValue))
        }
        .frame(height: 22)
        .contentShape(Rectangle())
        .help(r.name + ": " + r.about + "\n" + r.oldNames)
        .uiAnchor("lsheet.row.\(r.rawValue)")
    }

    private var moveChips: some View {
        Flow(spacing: 4) {
            ForEach(LightMotionMoves.all) { mv in
                let out = p.motion.off.contains(mv.id)
                Button {
                    if out { p.motion.off.removeAll { $0 == mv.id } } else { p.motion.off.append(mv.id) }
                } label: {
                    HStack(spacing: 4) {
                        Circle().fill(out ? Tokens.line : mv.color.opacity(0.85)).frame(width: 5, height: 5)
                        Text(mv.name).font(Typo.small).strikethrough(out)
                    }
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .foregroundStyle(out ? Tokens.faint : Tokens.hi)
                    .overlay(Capsule().stroke(out ? Tokens.line : Tokens.muted.opacity(0.6), lineWidth: 0.5))
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .help(mv.about + "\n" + (out ? L("mo.chip.on", en: "Off: click to use it again") : L("mo.chip.off", en: "Click to leave this move out")))
            }
        }
        .padding(.leading, 148)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: Fine tune · Variation · Expert

    @ViewBuilder private var folds: some View {
        VStack(alignment: .leading, spacing: 6) {
            fold(open: $fineOpen, L("lsheet.fine", en: "Fine tune"),
                 L("lsheet.fine.h", en: "brightness, chase speed, build length, dark intros, photosensitive-safe"))
            if fineOpen {
                VStack(alignment: .leading, spacing: 6) {
                    slider(L("lsheet.bright", en: "Brightness"), $p.intensity, 0.2...1,
                           help: L("lsheet.bright.h", en: "This show only. Low / High on the Lighting screen turn the whole night down."),
                           changed: p.feelChanges.contains("brightness"))
                    slider(L("lsheet.chase", en: "Chase speed"), $p.chase_speed, 0.25...4,
                           help: L("light.sheet.chase.h", en: "× the beat (snaps to musical steps)"),
                           changed: p.feelChanges.contains("chase"), format: { String(format: "×%.2g", $0) })
                    slider(L("lsheet.buildLen", en: "Build length"), $p.build_drama, 0...1,
                           help: L("lsheet.buildLen.h2", en: "0 = no build effect · short: the last 4 bars · above 75 %: the last 8 bars"),
                           changed: p.feelChanges.contains("build"))
                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(L("light.sheet.dark", en: "Keep quiet intros dark"), isOn: $p.dark_intro)
                        LAccentSafeRow(p: $p)
                    }
                    .toggleStyle(.checkbox).font(Typo.small).padding(.leading, Self.labelW + 12)
                }
                .uiAnchor("lsheet.fineBody")
                .id("fine")
            }
            fold(open: $variationOpen, L("lsheet.variation", en: "Variation {n}", ["n": String(p.seed)]),
                 p.locks.seed ? L("lsheet.locked", en: "Locked") : L("lsheet.varHelp", en: "same number + same settings = the same show"))
            if variationOpen {
                LVariationRow(p: $p, ids: ids, stored: stored).id("variation")
            }
            HelpHint(L("lsheet.hint", en: "Every light comes from one Effects row. On the show timeline, right-click a lane and choose Why is this here? to see which, and to leave it out."))
            Button { expert = true } label: {
                HStack(spacing: 4) {
                    Image(systemName: "slider.horizontal.below.square.filled.and.square").font(.system(size: 9))
                    Text(L("lsheet.expert", en: "Expert…")).font(Typo.small)
                    Text(L("lsheet.expert.h", en: "every building block by hand, bar pattern amount and variety"))
                        .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                }
                .foregroundStyle(Tokens.muted).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private func fold(open: Binding<Bool>, _ title: String, _ help: String) -> some View {
        Button { open.wrappedValue.toggle() } label: {
            HStack(spacing: 5) {
                Image(systemName: open.wrappedValue ? "chevron.down" : "chevron.right").font(.system(size: 8, weight: .semibold))
                Text(title).font(Typo.small).foregroundStyle(Tokens.text)
                Text("·  " + help).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
            }
            .foregroundStyle(Tokens.muted).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: footer

    @ViewBuilder private var footer: some View {
        HStack(spacing: 10) {
            Toggle(L("lsheet.remember", en: "Use these for every new show"), isOn: $remember)
                .toggleStyle(.checkbox).font(Typo.small)
                .help(L("lsheet.remember.h", en: "New shows start from these settings. Without the tick, only these tracks change."))
                .uiAnchor("lsheet.remember")
            Spacer()
            Button(L("cancel", en: "Cancel")) { dismiss() }
                .buttonStyle(FlatButtonStyle(.outline)).keyboardShortcut(.cancelAction)
            Button { go(newVariation: true) } label: { Text(L("lsheet.another", en: "Try another")) }
                .buttonStyle(FlatButtonStyle(.outline))
                .disabled(ids.isEmpty || (ids.count == 1 && p.locks.seed))
                .help(ids.count == 1 && p.locks.seed ? L("lv.locked", en: "The variation is locked")
                                                     : L("lsheet.another.h", en: "A new variation with these settings (Keep this look / colors stay)"))
            Button { go(newVariation: false) } label: {
                Text(ids.count <= 1 ? L("light.sheet.go", en: "Generate") : L("light.sheet.goN", en: "Generate {n}", ["n": ids.count]))
            }
            .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.defaultAction)
            .disabled(ids.isEmpty)
            .help(hasShows ? L("lv.keep", en: "Keeps this variation: only what you changed differs") : "")
        }
    }

    private var hasShows: Bool { ids.contains { m.shows[$0] != nil } }

    private func go(newVariation: Bool) {
        if remember { m.params = p }   // [rows] the only way the defaults change from here
        m.generate(ids, params: p, newVariation: newVariation)
        dismiss()
    }

    private var title: String {
        if ids.count == 1, let t = app.library.track(id: ids[0]) {
            return (m.shows[ids[0]] == nil ? L("light.sheet.t1", en: "Light show for “{t}”", ["t": t.title])
                                           : L("light.sheet.re1", en: "Regenerate “{t}”", ["t": t.title]))
        }
        return L("light.sheet.tN", en: "Light shows for {n} tracks", ["n": ids.count])
    }

    // MARK: building blocks

    private func row<C: View>(_ label: String, @ViewBuilder _ c: () -> C) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label).labelStyle(10).frame(width: Self.labelW, alignment: .leading)
            c()
            Spacer(minLength: 0)
        }
    }

    private func dot(_ on: Bool) -> some View {
        Circle().fill(Color.orange).frame(width: 5, height: 5).opacity(on ? 1 : 0)
            .help(on ? L("lsheet.dot", en: "Changed from {f}", ["f": LightNames.style(p.style)]) : "")
    }

    /// A Calm ↔ Busy style slider: words at both ends, a fixed one-line help (the sheet never changes height while
    /// you drag).
    private func scale(_ label: String, _ v: Binding<Double>, lo: String, hi: String, help: String, changed: Bool, anchor: String, tip: String = "") -> some View {
        row(label) {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 8) {
                    Text(lo).font(Typo.small).foregroundStyle(Tokens.faint).frame(width: 34, alignment: .trailing)
                    Slider(value: v, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 260)
                    Text(hi).font(Typo.small).foregroundStyle(Tokens.faint).frame(width: 60, alignment: .leading)
                    dot(changed)
                }
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).frame(height: 15, alignment: .leading)
                    .padding(.leading, 42)
            }
            .help(tip.isEmpty ? help : tip)
            .uiAnchor(anchor)
        }
    }

    private func slider(_ label: String, _ v: Binding<Double>, _ r: ClosedRange<Double>, help: String, changed: Bool,
                        format: @escaping (Double) -> String = { "\(Int(($0 * 100).rounded()))%" }) -> some View {
        row(label) {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 8) {
                    Slider(value: v, in: r).controlSize(.small).tint(Tokens.sign).frame(width: 240)
                    Text(format(v.wrappedValue)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 44, alignment: .trailing)
                    dot(changed)
                }
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).frame(height: 15, alignment: .leading)
            }
        }
    }
}

// MARK: - Colours: one picker

/// Auto from the music, a scheme, or a classic palette: one list, so nothing silently cancels anything.
struct LightColoursPicker: View {
    @Binding var p: LightGenParams
    private let cat = LSchemeCatalog.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 8) {
            LNativePopUp(title: label) { [p = $p, cat] in   // [aklight] native, built when it opens
                var i = [LMenu.item(L("lc.auto", en: "Auto: chosen from the music"), checked: p.wrappedValue.colours == "auto") { p.wrappedValue.colours = "auto" }]
                if let cat {
                    i += [LMenu.divider, LMenu.header(L("lc.schemes", en: "Color schemes"))]
                    i += cat.schemes.map { s in
                        LMenu.item("\(LSchemeCatalog.name(s))  ·  \(LSchemeCatalog.kind(s.kind))", checked: p.wrappedValue.colours == "scheme:" + s.id) { p.wrappedValue.colours = "scheme:" + s.id }
                    }
                }
                i += [LMenu.divider, LMenu.header(L("lc.palettes", en: "Classic palettes"))]
                i += LightGenParams.palettes.filter { $0 != "auto" }.map { pal in
                    LMenu.item(LightNames.palette(pal), checked: p.wrappedValue.colours == "palette:" + pal) { p.wrappedValue.colours = "palette:" + pal }
                }
                return i
            }
            .fixedSize()
            .uiAnchor("lsheet.colours")
            if p.colours.hasPrefix("scheme:"), let s = cat?.scheme(p.scheme) { LSchemeSwatches(scheme: s) }
        }
    }

    private var label: String {
        let c = p.colours
        if c.hasPrefix("palette:") { return L("lc.pal", en: "{p} palette", ["p": LightNames.palette(p.palette)]) }
        if c.hasPrefix("scheme:") { return cat?.scheme(p.scheme).map(LSchemeCatalog.name) ?? p.scheme }
        return L("lc.autoS", en: "Auto from the music")
    }

    @MainActor static func help(_ p: LightGenParams) -> String {
        let c = p.colours
        if c.hasPrefix("palette:") { return L("lc.pal.h", en: "The {p} palette on every track (the music doesn't choose)", ["p": LightNames.palette(p.palette)]) }
        if c.hasPrefix("scheme:"), let s = LSchemeCatalog.shared?.scheme(p.scheme) { return LSchemeCatalog.summary(s) }
        return L("lc.auto.h", en: "Per track and per drop from energy, key and mood; the timeline says why")
    }
}

// MARK: - Expert

/// Every building block by hand, and the bar pattern amount / variety. Nothing here switches Auto off by itself:
/// "Use my hand-picked ideas" does, visibly, and the sheet shows a banner while it is on.
struct LightExpertSheet: View {
    @Binding var p: LightGenParams
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 10) {
            Text(L("lx.title", en: "Expert: building blocks by hand")).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi)
            Toggle(L("lx.use", en: "Use my hand-picked ideas instead of Auto (Big moments)"),
                   isOn: Binding(get: { p.rows?.moments == "hand" },
                                 set: { var r = p.rows ?? LightEffectRows(); r.moments = $0 ? "hand" : "auto"; p.rows = r; p.ideas.mode = $0 ? "manual" : "auto" }))
                .toggleStyle(.checkbox).font(Typo.small)
            Text(p.usesHandPicked
                 ? L("lx.on.h", en: "The blocks below are what plays; Auto is off for Big moments until you switch this off.")
                 : L("lx.off.h", en: "Off: Auto picks the Big moments from the music; the settings below wait until you switch this on."))
                .font(Typo.small).foregroundStyle(p.usesHandPicked ? Color.orange.opacity(0.9) : Tokens.faint)
                .fixedSize(horizontal: false, vertical: true)
            if !p.ideas.without.isEmpty || !p.motion.off.isEmpty {
                // "Never use it" from the timeline, visible and undoable here
                HStack(spacing: 8) {
                    Text(L("lx.never", en: "Left out: {n}", ["n": (p.ideas.without.map { LightMomentNames.name($0) }
                                                                  + p.motion.off.compactMap { LightMotionMoves.name("motion_" + $0) }).joined(separator: ", ")]))
                        .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
                    Spacer(minLength: 4)
                    Button(L("lx.never.clear", en: "Use them again")) { p.ideas.without = []; p.motion.off = [] }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                }
            }
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Text(L("lx.px", en: "Bar patterns")).labelStyle(10).frame(width: 110, alignment: .leading)
                        Slider(value: LightPixelStyle.amount($p), in: 0...1).controlSize(.small).frame(width: 200)
                        Text(L("lx.pxv", en: "Variety")).font(Typo.small).foregroundStyle(Tokens.muted)
                        Slider(value: LightPixelStyle.variety($p), in: 0...1).controlSize(.small).frame(width: 140)
                    }
                    .help(L("lx.px.h", en: "Along the bars: how much of the show the bars spend in patterns, and how varied (Busy sets the amount otherwise)"))
                    LightBlocksSection(p: $p)
                    LB2GenerateSection(p: $p)
                }
                .padding(.trailing, 8)
            }
            Hairline()
            HStack {
                Spacer()
                Button(L("lx.done", en: "Done")) { dismiss() }
                    .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 620, height: 640)
        .background(Tokens.panel)
    }
}

// MARK: - preview

/// A small picture of the rig with these settings: one bar of one section (Intro / Groove / Build / Drop) of a
/// stand-in track, generated by the engine (`rows.preview`) a moment after a control changes.
struct LightRowsPreview: View {
    let p: LightGenParams
    @AppStorage("light.sheet.previewSection") private var section = "drop"
    @State private var data: Preview?
    @State private var frame = 0
    @State private var busy = false
    @State private var failed: String?

    struct Preview: Decodable, Equatable {
        struct Frame: Decodable, Equatable { var wedges: [[Double]]; var bars: [[Double]] }
        var section: String?
        var motif: String?
        var lanes: [String]?
        var along: Bool?
        var frames: [Frame]
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(alignment: .center, spacing: 14) {
            rig.frame(width: 250, height: 74).background(Color.black)
                .overlay(alignment: .bottomTrailing) {
                    if busy { ProgressView().controlSize(.mini).padding(4) }
                }
            VStack(alignment: .leading, spacing: 4) {
                Text(L("lp.title", en: "Preview · {s}", ["s": data?.section ?? sectionName(section)]))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                Text(line).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2).truncationMode(.tail)
                    .frame(maxWidth: .infinity, minHeight: 30, maxHeight: 30, alignment: .topLeading)
                HStack(spacing: 6) {
                    ForEach(["intro", "groove", "build", "drop"], id: \.self) { s in
                        Button { section = s } label: {
                            Text(sectionName(s)).font(Typo.small).foregroundStyle(s == section ? Tokens.hi : Tokens.faint)
                                .padding(.horizontal, 6).padding(.vertical, 1)
                                .overlay(Capsule().stroke(s == section ? Tokens.muted : Tokens.line, lineWidth: 0.5))
                                .contentShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .frame(height: 74)
        .task(id: key) { await load() }
        .task(id: data?.frames.count ?? 0) {
            // one bar, looping (8 frames a second): cheap, and only while the sheet is open
            guard let n = data?.frames.count, n > 1 else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(120))
                frame = (frame + 1) % n
            }
        }
    }

    /// Sorted keys: the same settings must give the same key, or every redraw restarts the preview.
    private var key: String {
        let e = JSONEncoder(); e.outputFormatting = .sortedKeys
        return section + "|" + ((try? String(decoding: e.encode(p), as: UTF8.self)) ?? p.style)
    }

    private func sectionName(_ s: String) -> String {
        switch s {
        case "intro": L("lp.intro", en: "Intro")
        case "groove": L("lp.groove", en: "Groove")
        case "build": L("lp.build", en: "Build")
        default: L("lp.drop", en: "Drop")
        }
    }

    private var line: String {
        if data == nil, let failed { return L("lp.failed", en: "No preview: {e}", ["e": failed]) }
        guard let d = data else { return L("lp.wait", en: "Making a preview…") }
        var parts: [String] = []
        if let mo = d.motif, !mo.isEmpty { parts.append(L("lp.motif", en: "Motif: {m}", ["m": mo])) }
        let names = (d.lanes ?? []).compactMap { LightMotionMoves.name($0) ?? LightMomentNames.plain[$0] }
        if !names.isEmpty { parts.append(names.joined(separator: ", ")) }
        parts.append((d.along ?? false) ? L("lp.along", en: "bars light along their length")
                                        : L("lp.whole", en: "each bar lights whole"))
        return parts.joined(separator: " · ")
    }

    @ViewBuilder private var rig: some View {
        Canvas { ctx, size in
            guard let fs = data?.frames, fs.indices.contains(frame) else { return }
            let f = fs[frame]
            let along = data?.along ?? false
            // 5 bars above, 10 wedges below
            let bw: CGFloat = 7, bh: CGFloat = 40, gap = (size.width - 5 * bw) / 6
            for (i, c) in f.bars.enumerated() {
                let x = gap + CGFloat(i) * (bw + gap)
                let col = rgb(c)
                if along {
                    // a level running up and down the bar (what "along the bars" looks like)
                    let ph = (Double(frame) / Double(max(1, data?.frames.count ?? 1)) + Double(i) * 0.2).truncatingRemainder(dividingBy: 1)
                    let top = abs(ph * 2 - 1)
                    for k in 0..<10 {
                        let y0 = 6 + bh - CGFloat(k + 1) * bh / 10
                        let lit = Double(k) / 10 <= top
                        ctx.fill(Path(CGRect(x: x, y: y0 + 0.5, width: bw, height: bh / 10 - 1)), with: .color(col.opacity(lit ? 1 : 0.12)))
                    }
                } else {
                    ctx.fill(Path(CGRect(x: x, y: 6, width: bw, height: bh)), with: .color(col))
                }
            }
            let ww: CGFloat = 16, wgap = (size.width - 10 * ww) / 11
            for (i, c) in f.wedges.enumerated() {
                let x = wgap + CGFloat(i) * (ww + wgap), y = size.height - 16
                var path = Path()
                path.move(to: CGPoint(x: x + ww * 0.2, y: y)); path.addLine(to: CGPoint(x: x + ww * 0.8, y: y))
                path.addLine(to: CGPoint(x: x + ww, y: y + 9)); path.addLine(to: CGPoint(x: x, y: y + 9)); path.closeSubpath()
                ctx.fill(path, with: .color(rgb(c)))
            }
        }
    }

    private func rgb(_ c: [Double]) -> Color {
        let r = c.count > 0 ? c[0] : 0, g = c.count > 1 ? c[1] : 0, b = c.count > 2 ? c[2] : 0
        let floor = 0.06
        return Color(red: max(floor, r), green: max(floor, g), blue: max(floor, b))
    }

    private func load() async {
        try? await Task.sleep(for: .milliseconds(250))   // a moment after the last change
        guard !Task.isCancelled else { return }
        let m = LightModel.shared
        let w: Engine
        do { w = try m.acquireWorker() } catch { failed = "\(error)"; return }
        defer { m.releaseWorker() }
        busy = true
        defer { busy = false }
        let lighting = w.lighting
        let params: LightJSON = .object(["params": .from(p), "section": .string(section), "frames": .number(16)])
        let res: Result<Preview, Error> = await Task.detached(priority: .userInitiated) {
            Result {
                guard let v = try lighting.call("rows.preview", params, as: Preview.self) else { throw CocoaError(.coderValueNotFound) }
                return v
            }
        }.value
        guard !Task.isCancelled else { return }
        switch res {
        case .success(let got): data = got; failed = nil
        case .failure(let e): failed = "\(e)"; return
        }
        frame = 0
    }
}

/// [rows] Big moments for this show: what Auto picked (and why), and what it left out (and why).
struct LightMomentsCard: View {
    let report: LightIdeasReport
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 6) {
            Text(L("lmc.title", en: "Big moments in this show")).font(Typo.body(12, .semibold)).foregroundStyle(Tokens.hi)
            let sig = report.picked.filter(\.signature)
            if sig.isEmpty { Text(L("lmc.none", en: "None picked: nothing in this track called for one.")).font(Typo.small).foregroundStyle(Tokens.muted) }
            ForEach(sig) { pk in
                VStack(alignment: .leading, spacing: 1) {
                    Text(LightMomentNames.name(pk.id, research: pk.name) + "  ·  " + pk.name).font(Typo.small.weight(.semibold)).foregroundStyle(Tokens.text)
                    Text(pk.why).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
            }
            if !report.notes.isEmpty {
                Hairline()
                Text(L("lmc.left", en: "Left out")).font(Typo.small).foregroundStyle(Tokens.faint)
                ForEach(report.notes, id: \.self) { Text($0).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true) }
            }
        }
        .padding(12)
        .frame(width: 360, alignment: .leading)
    }
}
