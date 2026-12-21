import SummitKit
import SummitUI
import SwiftUI

// [rows] "Why is this here?" on the show timeline (Lighting settings review, picture 05): right-click a lane, and a
// popover says what the light is, why the generator put it there, which Effects row it comes from, and offers to
// leave it out of this show or never use it.

/// What can be left out from the popover.
enum LightWhyChange: Equatable, Sendable {
    /// A whole Effects row Off.
    case row(LightRow)
    /// One move (Sweeps & moves) left out.
    case move(String)
    /// One Big moment (an idea) left out.
    case idea(String)

    /// Applies the change to generation params.
    func apply(_ p: inout LightGenParams) {
        if p.rows == nil { p.rows = LightEffectRows() }
        switch self {
        case .row(let r): p.rows?[r] = "off"
        case .move(let id): if !p.motion.off.contains(id) { p.motion.off.append(id) }
        case .idea(let id): if !p.ideas.without.contains(id) { p.ideas.without.append(id) }
        }
    }
}

/// The popover's content for one clicked spot.
struct LightWhyTarget: Equatable, Identifiable, Sendable {
    var id: String { title + "@\(at)" }
    var title: String
    var what: String
    var why: String
    /// "Effects › Sweeps & moves › Centre out (wedges)" lines.
    var from: [String]
    /// (label, change) for "Leave out of this show".
    var leaveOut: LightWhyChange?
    var leaveOutName: String
    /// "Keep it on the wedges, not on the bars" (Along the bars Off for this show).
    var wedgesOnly = false
    /// Show units of the click (the popover's anchor).
    var at: Double
}

@MainActor enum LightWhy {
    /// Lane kinds the timeline draws.
    enum Lane { case sections, builds, blocks, accents, group(String) }

    static func target(_ doc: LightShowDoc, lane: Lane, u: Double) -> LightWhyTarget? {
        let sec = doc.sections?.first { $0.start <= u && u < $0.end }
        let secName = sec.map { LightNames.sectionTitle($0.kind, $0.label) } ?? ""
        switch lane {
        case .sections:
            guard let s = sec else { return nil }
            return LightWhyTarget(title: secName, what: L("lw.sec", en: "A section of the track: its level and looks follow the music."),
                                  why: s.why ?? "", from: [L("lw.feel", en: "Feel and Colours (the whole show)")],
                                  leaveOut: nil, leaveOutName: "", at: u)
        case .builds:
            return LightWhyTarget(title: L("lw.build", en: "Build · {s}", ["s": secName]),
                                  what: L("lw.build.what", en: "The chase speeds up into the drop, the strobe ramps and the colours wash towards white."),
                                  why: sec?.why ?? "", from: [path(.builds)],
                                  leaveOut: .row(.builds), leaveOutName: LightRow.builds.name, at: u)
        case .blocks:
            guard let b = (doc.blocks ?? []).first(where: { $0.start <= u && u < $0.end }) else { return nil }
            let row = LightRow.of(lane: b.block)
            let name = LightMotionMoves.name(b.block) ?? LightSpatialNames.name(b.block) ?? LightMomentNames.name(b.block, research: research(doc, b.block))
            let about = LightMotionMoves.about(b.block) ?? research(doc, b.block).map { L("lw.research", en: "In the effects guide: {n}", ["n": $0]) } ?? ""
            var from = [row.map { path($0, name) } ?? L("lw.colours", en: "Colours (Auto from the music)")]
            if row == .moves { from.append(path(.bars) + " " + L("lw.barPart", en: "(the bar part)")) }
            let change: LightWhyChange? = b.block.hasPrefix("motion_") ? .move(String(b.block.dropFirst(7)))
                : row == .moments ? .idea(b.block) : row.map { .row($0) }
            return LightWhyTarget(title: "\(name) · \(secName)", what: about, why: b.why, from: from,
                                  leaveOut: change, leaveOutName: name, wedgesOnly: row == .moves, at: u)
        case .accents:
            return LightWhyTarget(title: L("lw.acc", en: "Accents · {s}", ["s": secName]),
                                  what: L("lw.acc.what", en: "Single hits on the track's accents: vocal chops, stabs, risers, impacts."),
                                  why: doc.accents?.why ?? "", from: [path(.accents)],
                                  leaveOut: .row(.accents), leaveOutName: LightRow.accents.name, at: u)
        case .group(let g):
            let cues = (doc.tracks ?? []).filter { $0.group == g }.flatMap(\.cues).filter { $0.start <= u && u < $0.end }
            guard let c = cues.last else { return nil }
            return cueTarget(doc, c, group: g, sec: secName, why: sec?.why ?? "", u: u)
        }
    }

    private static func cueTarget(_ doc: LightShowDoc, _ c: LightShowDoc.Cue, group g: String, sec: String, why: String, u: Double) -> LightWhyTarget {
        let onBars = g == "bars"
        let place = onBars ? L("lw.onBars", en: "(bars)") : g == "wedges" ? L("lw.onWedges", en: "(wedges)") : ""
        func t(_ title: String, _ what: String, _ rows: [LightRow], _ change: LightWhyChange?, _ name: String, wedgesOnly: Bool = false) -> LightWhyTarget {
            LightWhyTarget(title: "\(title) · \(sec)", what: what, why: why, from: rows.map { path($0) + " " + place },
                           leaveOut: change, leaveOutName: name, wedgesOnly: wedgesOnly, at: u)
        }
        guard let e = c.effect else {
            if g == "all", c.strobe != nil {
                return c.intensity_to != nil
                    ? t(L("lw.ramp", en: "Strobe ramp"), L("lw.ramp.what", en: "The strobe speeds up at the end of the build."), [.builds], .row(.builds), LightRow.builds.name)
                    : LightWhyTarget(title: L("lw.hit", en: "White hit · {s}", ["s": sec]), what: L("lw.hit.what", en: "A white strobe hit on the drop."),
                                     why: why, from: [L("lw.flash", en: "Flash (the slider)")], leaveOut: nil, leaveOutName: "", at: u)
            }
            if g == "all", (c.intensity ?? 1) <= 0 {
                return t(L("lw.black", en: "Blackout"), L("lw.black.what", en: "One dark beat, then the drop."), [.blackout], .row(.blackout), LightRow.blackout.name)
            }
            return LightWhyTarget(title: L("lw.wash", en: "Wash · {s}", ["s": sec]), what: L("lw.wash.what", en: "Plain colour under everything."),
                                  why: why, from: [L("lw.feelColours", en: "Feel and Colours")], leaveOut: nil, leaveOutName: "", at: u)
        }
        switch e.type {
        case "motif":
            let pulse = e.family == "pulse"
            let wash = e.family == "wash"
            if wash {
                return LightWhyTarget(title: L("lw.motifWash", en: "The motif, as a wash · {s}", ["s": sec]), what: doc.motif?.name ?? "",
                                      why: doc.motif?.why ?? why, from: [L("lw.feelColours", en: "Feel and Colours")], leaveOut: nil, leaveOutName: "", at: u)
            }
            let r: LightRow = pulse ? .pulses : .chases
            return LightWhyTarget(title: "\(doc.motif?.name ?? r.name) · \(sec)", what: r.about, why: doc.motif?.why ?? why,
                                  from: [path(r) + " " + place], leaveOut: .row(r), leaveOutName: r.name, at: u)
        case "motion":
            let lane = "motion_" + (e.shape ?? "")
            let name = LightMotionMoves.name(lane) ?? L("lw.move", en: "A move")
            var rows: [LightRow] = [.moves]
            if onBars, let b = e.bars, b != "across" { rows.append(.bars) }
            return t(name, LightMotionMoves.about(lane) ?? LightRow.moves.about, rows,
                     e.shape.map { .move($0) } ?? .row(.moves), name, wedgesOnly: rows.contains(.bars))
        case "pixel": return t(L("lw.px", en: "Bar pattern"), LightRow.bars.about, [.bars], .row(.bars), LightRow.bars.name)
        case "sweep": return t(L("lw.sweep", en: "Mirror sweep"), LightRow.moves.about, [.moves], .idea("pair_sweeps"), L("lw.sweeps", en: "Mirror sweeps"))
        case "build": return t(L("lw.build2", en: "Build"), LightRow.builds.about, [.builds], .row(.builds), LightRow.builds.name)
        case "accent": return t(L("lw.acc2", en: "Accent"), LightRow.accents.about, [.accents], .row(.accents), LightRow.accents.name)
        case "chase", "run", "alternate", "sparkle", "rainbow": return t(LightRow.chases.name, LightRow.chases.about, [.chases], .row(.chases), LightRow.chases.name)
        case "pulse": return t(LightRow.pulses.name, LightRow.pulses.about, [.pulses], .row(.pulses), LightRow.pulses.name)
        default:
            return t(LightRow.moments.name, LightRow.moments.about, [.moments], .row(.moments), LightRow.moments.name)
        }
    }

    private static func research(_ doc: LightShowDoc, _ id: String) -> String? {
        doc.ideas?.picked.first { $0.id == id }?.name
    }

    static func path(_ r: LightRow, _ item: String? = nil) -> String {
        L("lw.effects", en: "Effects") + " › " + r.name + (item.map { $0 == r.name ? "" : " › " + $0 } ?? "")
    }
}

/// The popover (closes on Esc and a click outside: a transient popover).
struct LightWhyCard: View {
    let target: LightWhyTarget
    var act: (LightWhyChange, _ everywhere: Bool) -> Void = { _, _ in }
    var close: () -> Void = {}

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(target.title).font(Typo.body(12, .semibold)).foregroundStyle(Tokens.hi).lineLimit(2)
                Spacer(minLength: 6)
                Button(action: close) { Image(systemName: "xmark").font(.system(size: 9, weight: .semibold)) }
                    .buttonStyle(.plain).foregroundStyle(Tokens.muted).keyboardShortcut(.cancelAction)
                    .help(L("lw.close", en: "Close (Esc)"))
            }
            if !target.what.isEmpty {
                Text(target.what).font(Typo.small).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
            }
            if !target.why.isEmpty {
                Text(L("lw.why", en: "Why: {w}", ["w": target.why])).font(Typo.small).foregroundStyle(Tokens.muted)
                    .lineLimit(5).fixedSize(horizontal: false, vertical: true)
            }
            Hairline()
            Text(L("lw.from", en: "Comes from")).font(Typo.small).foregroundStyle(Tokens.faint)
            ForEach(target.from, id: \.self) { Text($0).font(Typo.small).foregroundStyle(Tokens.cyan) }
            if let c = target.leaveOut {
                Hairline()
                VStack(alignment: .leading, spacing: 4) {
                    action(L("lw.leave", en: "Leave out of this show (regenerates, undo ⌘Z)")) { act(c, false) }
                    action(L("lw.never2", en: "Never use {n}: leave it out here and in every new show", ["n": target.leaveOutName])) { act(c, true) }
                        .help(L("lw.never.h", en: "Also changes your settings for new shows (like ticking 'Use these for every new show'). Undo: switch it back on in the Generate sheet."))
                    if target.wedgesOnly {
                        action(L("lw.wedges", en: "Keep it on the wedges, not on the bars")) { act(.row(.bars), false) }
                    }
                }
            }
        }
        .padding(12)
        .frame(width: 320, alignment: .leading)
        .uiAnchor("lwhy.card")
    }

    private func action(_ label: String, _ go: @escaping () -> Void) -> some View {
        Button(action: go) {
            Text(label).font(Typo.small).foregroundStyle(Tokens.text).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

extension LightModel {
    /// "Leave out of this show" / "Never use it": regenerate this show (same variation) with the change; "never" also
    /// writes it into the defaults for new shows (an explicit choice, like the sheet's tick).
    func leaveOut(_ id: String, _ change: LightWhyChange, everywhere: Bool) {
        let st = LightStoredVariation.load(id)
        var p = LightSettingsStore().sheetStart(stored: st, defaults: params, generatedStyle: nil)
        change.apply(&p)
        if everywhere {
            var d = params
            change.apply(&d)
            params = d
        }
        generate([id], params: p)
    }
}
