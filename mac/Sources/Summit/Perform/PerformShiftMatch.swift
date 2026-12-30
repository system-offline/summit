import AppKit
import Observation
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [shift-match] "Shift match": tracks that land in a fitting key when played at the deck's tempo with keylock off
// (perform/core/src/shift.rs, `shift.matches`). Slower tracks sped up are favoured. Shared by the Perform and
// Lighting browsers (both embed PerformBrowserPane).

/// The highlight colour: lilac, apart from Matches' green and the selection blue.
enum PerformShiftColor {
    static let color = Color(hex: 0xC6A2FF)
    static let ns = NSColor(color)
    /// 30–50 cents: borderline.
    static let borderline = Color(hex: 0xFFC46B)
    static func cents(_ c: Double) -> Color { abs(c) <= 30 ? color : borderline }
}

/// One candidate (`shift.matches` row).
struct PerformShiftHit: Decodable, Equatable, Sendable {
    let uid: String
    let bpm: Double
    let ratio: Double
    let tempoPct: Double
    let timeMult: Double
    let semitones: Double
    let transpose: Int
    let cents: Double
    let centsOff: Double
    let key: String
    let effectiveKey: String
    let refKey: String
    let relation: String
    let score: Double

    var pctText: String { String(format: "%+.1f%%", tempoPct) }
    var keyText: String { "\(key) → \(effectiveKey)" }
}

/// What the hits were computed against: the deck you're hearing, or a track picked with "Find shift matches".
struct PerformShiftRef: Hashable {
    /// nil = a pinned track (its own tempo and key).
    var deck: Int?
    var uid: String
    var bpm: Double?
    var key: String?
    var pitch: Double
    var heardKey: String?
    var title: String
}

/// What the browser table needs (compared by version only, so updates stay cheap).
struct PerformShiftTable: Equatable {
    var version = 0
    var hits: [String: PerformShiftHit] = [:]
    var ref: PerformShiftRef?
    static func == (a: Self, b: Self) -> Bool { a.version == b.version && a.ref == b.ref }
}

@MainActor @Observable
final class PerformShiftStore {
    static let shared = PerformShiftStore()

    var speedUpOnly = UserDefaults.standard.bool(forKey: "perform.shift.upOnly") {
        didSet { UserDefaults.standard.set(speedUpOnly, forKey: "perform.shift.upOnly") }
    }
    var maxUp: Double = UserDefaults.standard.object(forKey: "perform.shift.maxUp") as? Double ?? 8 {
        didSet { UserDefaults.standard.set(maxUp, forKey: "perform.shift.maxUp") }
    }
    var maxDown: Double = UserDefaults.standard.object(forKey: "perform.shift.maxDown") as? Double ?? 4 {
        didSet { UserDefaults.standard.set(maxDown, forKey: "perform.shift.maxDown") }
    }
    var extended = UserDefaults.standard.bool(forKey: "perform.shift.extended") {
        didSet { UserDefaults.standard.set(extended, forKey: "perform.shift.extended") }
    }
    /// A track picked with "Find shift matches for this track" (instead of the deck).
    var pinned: String?
    /// Bumped by "Find shift matches" so open browsers switch to Shift match.
    private(set) var pinRequest = 0

    private(set) var table = PerformShiftTable()
    /// Score order (best first).
    private(set) var ranked: [String] = []
    private(set) var rank: [String: Int] = [:]
    /// Deck offers dismissed (deck, track) this session.
    var dismissedOffers: Set<String> = []

    @ObservationIgnored private var done: Query?

    func pin(_ uid: String) {
        pinned = uid
        pinRequest += 1
    }

    var hits: [String: PerformShiftHit] { table.hits }
    var ref: PerformShiftRef? { table.ref }

    /// The reference to use now.
    func reference(_ model: PerformModel, _ lib: LibraryStore) -> PerformShiftRef? {
        if let uid = pinned, let t = lib.track(id: uid) {
            return PerformShiftRef(deck: nil, uid: uid, bpm: nil, key: nil, pitch: 0, heardKey: t.key, title: t.title)
        }
        guard let d = model.reference, let id = model.trackIDs[d], let t = lib.track(id: id), let k = t.key,
              let bpm = model.decks[d].bpm, bpm > 0 else { return nil }
        let rate = model.decks.knobs(d).settledRate > 0 ? model.decks.knobs(d).settledRate : 1
        let pitch = model.shiftHeard(d)
        return PerformShiftRef(deck: d, uid: id, bpm: (bpm * rate * 100).rounded() / 100, key: k,
                               pitch: (pitch * 100).rounded() / 100, heardKey: model.key(of: d).shifted ?? k, title: t.title)
    }

    struct Query: Encodable, Hashable {
        struct R: Encodable, Hashable { var uid: String; var bpm: Double?; var key: String?; var pitch: Double }
        struct O: Encodable, Hashable {
            var maxUpPct: Double
            var maxDownPct: Double
            var speedUpOnly: Bool
            var preferSpeedUp = true
            var maxCents = 50.0
            var extended: Bool
        }
        var ref: R
        var limit = 2000
        var opts: O
        var revision: Int
    }

    func query(for r: PerformShiftRef, revision: Int) -> Query {
        Query(ref: .init(uid: r.uid, bpm: r.bpm, key: r.key, pitch: r.pitch),
              opts: .init(maxUpPct: maxUp, maxDownPct: speedUpOnly ? 0 : maxDown, speedUpOnly: speedUpOnly, extended: extended),
              revision: revision)
    }

    /// Recompute when the reference, the options or the library changed (a few ms in the core, off the main thread).
    func refresh(_ r: PerformShiftRef?, revision: Int, core: SummitCore?) async {
        guard let r else {
            if table.ref != nil { set([], ref: nil) }
            done = nil
            return
        }
        let q = query(for: r, revision: revision)
        guard q != done else { return }
        guard let core else { return }
        let hits = await Task.detached(priority: .userInitiated) {
            (try? core.call("shift.matches", q, as: [PerformShiftHit].self)) ?? []
        }.value
        guard !Task.isCancelled else { return }
        done = q
        set(hits, ref: r)
    }

    func set(_ hits: [PerformShiftHit], ref: PerformShiftRef?) {
        var m: [String: PerformShiftHit] = [:]
        for h in hits { m[h.uid] = h }
        ranked = hits.map(\.uid)
        rank = Dictionary(uniqueKeysWithValues: ranked.enumerated().map { ($1, $0) })
        table = PerformShiftTable(version: table.version + 1, hits: m, ref: ref)
    }

    /// Decks (other than the reference) holding a shift match that isn't tempo-matched with keylock off yet.
    func offers(_ model: PerformModel) -> [(deck: Int, hit: PerformShiftHit)] {
        guard let ref = table.ref, let rd = ref.deck else { return [] }
        return (0..<model.deckCount).compactMap { d in
            // Never the deck the room hears.
            guard d != rd, !model.onAir[d], let id = model.trackIDs[d], let h = table.hits[id], model.decks[d].loaded,
                  !(Self.target(d, rd, model).map { abs($0.rate - model.decks.knobs(d).settledRate) < 0.0005 } == true && !model.decks[d].keylock),
                  !dismissedOffers.contains("\(d):\(id)") else { return nil }
            return (d, h)
        }
    }

    /// Snapshots (SUMMIT_SHIFT_DEMO=1): deck A plays a 120–130 BPM track, deck B gets its best shift match (not yet
    /// tempo-matched, so the offer shows). The output is null in snapshot runs.
    @ObservationIgnored private var demoRan = false
    static let demoRequested = ProcessInfo.processInfo.environment["SUMMIT_SHIFT_DEMO"] != nil
    func runDemo(_ model: PerformModel, _ lib: LibraryStore) async {
        guard Self.demoRequested, !demoRan else { return }
        demoRan = true
        let ok = Set(["mp3", "aiff", "aif", "wav", "m4a", "flac"])
        let pool = lib.tracks.filter { ($0.bpm ?? 0) >= 122 && ($0.bpm ?? 0) <= 130 && $0.key != nil && ok.contains($0.ext.lowercased()) && $0.dur > 150 }
        guard let a = pool.dropFirst(pool.count / 3).first else { return }
        if model.trackIDs[0] == nil { model.load(a.id, deck: 0, announce: false) }
        for _ in 0..<200 where !model.decks[0].loaded { try? await Task.sleep(for: .milliseconds(25)) }
        model.send(.seek(deck: 0, seconds: 60))
        model.send(.play(deck: 0))
        for _ in 0..<200 where table.ref?.deck != 0 || ranked.isEmpty { try? await Task.sleep(for: .milliseconds(25)) }
        if let best = ranked.first(where: { lib.track(id: $0).map { ok.contains($0.ext.lowercased()) } == true }) {
            model.load(best, deck: 1, announce: false)
            // SUMMIT_SHIFT_DEMO=apply: also press "Match tempo, keylock off".
            if ProcessInfo.processInfo.environment["SUMMIT_SHIFT_DEMO"] == "apply" {
                for _ in 0..<200 where !(model.decks[1].loaded && model.trackIDs[1] == best) { try? await Task.sleep(for: .milliseconds(25)) }
                apply(1, model, toasts: nil)
            }
        }
    }

    /// "Match tempo, keylock off": keylock off, then sync (the engine picks ½ / 2× the same way). Undo restores both.
    /// The rate that puts deck `d` on the reference deck `rd`'s heard tempo (½ / 1 / 2× whichever is closest, as the
    /// match was scored), and the narrowest pitch range (6 / 10 / 16 / 100 %) that reaches it.
    static func target(_ d: Int, _ rd: Int, _ model: PerformModel) -> (rate: Double, range: Double)? {
        guard let mine = model.decks[d].bpm, mine > 0, let theirs = model.decks[rd].bpm, theirs > 0 else { return nil }
        let heard = theirs * (model.decks.knobs(rd).settledRate > 0 ? model.decks.knobs(rd).settledRate : 1)
        let rate = [1.0, 2.0, 0.5].map { heard / (mine * $0) }.min { abs(log($0)) < abs(log($1)) } ?? 1
        let range = ([model.decks[d].pitchRange] + [6.0, 10.0, 16.0, 100.0]).first { abs(rate - 1) * 100 <= $0 * 0.999 } ?? 100.0
        return (rate, range)
    }

    /// "Match tempo, keylock off": a one-shot tempo set against the reference deck itself (not the tempo master, so
    /// it's right with four decks too), keylock off. Undo restores the pitch, its range and keylock.
    func apply(_ d: Int, _ model: PerformModel, toasts: ToastCenter?) {
        guard let rd = table.ref?.deck, let t = Self.target(d, rd, model) else { return }
        guard !model.onAir[d] else { model.refuse(d, PerfShiftS.onAir(d)); return }
        let id = model.trackIDs[d]
        let before = (pitch: model.decks[d].pitch, range: model.decks[d].pitchRange, keylock: model.decks[d].keylock)
        model.setKeylock(d, false)
        if t.range != before.range { model.setPitchRange(d, t.range) }
        model.setPitch(d, (t.rate - 1) * 100 / t.range)
        toasts?.show(PerfShiftS.applied(d), undo: { [weak model] in
            guard let model else { return }
            guard model.trackIDs[d] == id, !model.onAir[d] else { model.refuse(d, model.trackIDs[d] == id ? PerfShiftS.onAir(d) : PerfS.undoDeckChanged(d)); return }
            if model.decks[d].pitchRange != before.range { model.setPitchRange(d, before.range) }
            model.setPitch(d, before.pitch)
            model.setKeylock(d, before.keylock)
        })
    }
}

// MARK: - strings

@MainActor
enum PerfShiftS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("perform.shift." + k, en: en, v)
    }
    static var title: String { t("title", "Shift match") }
    static var help: String {
        t("help", "Tracks that land in a fitting key when you play them at the deck's tempo with keylock off — no keylock, cleaner sound. Slower tracks sped up come first.")
    }
    static func onAir(_ d: Int) -> String { t("onAir", "Deck {d} is playing to the room: its tempo stays. Bring its fader down first", ["d": performDeckLetter(d)]) }
    static var noDeck: String { t("noDeck", "Load a track onto a deck first: Shift match compares with it") }
    static var noCore: String { t("noCore", "Shift match needs Summit's library database") }
    static var column: String { t("column", "Shift") }
    static func legend(_ ref: PerformShiftRef) -> String {
        if let d = ref.deck { return t("legend", "Lilac = fits deck {d} when shifted", ["d": performDeckLetter(d)]) }
        return t("legendPinned", "Lilac = fits “{t}” when shifted", ["t": ref.title])
    }
    static func legendHelp(_ ref: PerformShiftRef) -> String {
        t("legendHelp", "Lilac rows fit {r} ({k}) once played at its tempo without keylock. The Shift column shows the tempo change, the key it becomes, and how far off pitch it lands (dot in the middle = in tune).",
          ["r": refName(ref), "k": ref.heardKey ?? "—"])
    }
    static func refName(_ ref: PerformShiftRef) -> String {
        if let d = ref.deck { return t("refDeck", "deck {d}", ["d": performDeckLetter(d)]) }
        return "“\(ref.title)”"
    }
    static func pinned(_ title: String) -> String { t("pinned", "Shift matches for “{t}”", ["t": title]) }
    static var unpin: String { t("unpin", "Back to the deck") }
    static var options: String { t("options", "Shift match options") }
    static var upOnly: String { t("upOnly", "Speed-ups only") }
    static var upOnlyHelp: String { t("upOnlyHelp", "Only tracks that get faster (slower songs sped up)") }
    static var maxUp: String { t("maxUp", "Speed up at most") }
    static var maxDown: String { t("maxDown", "Slow down at most") }
    static var extended: String { t("extended", "Also energy boost (+2) and diagonal moves") }
    static var cleanerNote: String {
        t("cleanerNote", "1% tempo ≈ 17 cents of pitch; a semitone is ±5.9%. Speed-ups are ranked first; under 30 cents is good, 30–50 is borderline (amber).")
    }
    static var noFitsTitle: String { t("noFitsTitle", "Nothing fits when shifted") }
    static var noFits: String {
        t("noFits", "No track here lands in a fitting key at this tempo. Allow a bigger tempo change in the options, or turn Shift match off.")
    }
    static var off: String { t("off", "Turn off Shift match") }
    static var find: String { t("find", "Find Shift Matches") }
    static var match: String { t("match", "Match tempo, keylock off") }
    static func offer(_ d: Int, _ h: PerformShiftHit) -> String {
        h.tempoPct >= 0
            ? t("offerUp", "Deck {d} fits when sped up {p} ({k}, {c} c)",
                ["d": performDeckLetter(d), "p": h.pctText, "k": h.keyText, "c": h.centsOff.rounded().trapFreeInt()])
            : t("offerDown", "Deck {d} fits when slowed {p} ({k}, {c} c)",
                ["d": performDeckLetter(d), "p": h.pctText, "k": h.keyText, "c": h.centsOff.rounded().trapFreeInt()])
    }
    static func applied(_ d: Int) -> String { t("applied", "Deck {d}: tempo matched, keylock off", ["d": performDeckLetter(d)]) }
    static var dismiss: String { t("dismiss", "Dismiss") }

    static func relation(_ r: String) -> String {
        switch r {
        case "same": return t("rel.same", "same key")
        case "relative": return t("rel.relative", "relative major/minor")
        case "up": return t("rel.up", "one step up the wheel")
        case "down": return t("rel.down", "one step down the wheel")
        case "boost": return t("rel.boost", "energy boost (+2)")
        default: return t("rel.diagonal", "diagonal move")
        }
    }

    /// "Speed up 5.2% without keylock → key becomes 9A, 12 cents off; fits deck A's 9A (same key)."
    static func tooltip(_ h: PerformShiftHit, _ ref: PerformShiftRef) -> String {
        let pct = String(format: "%.1f%%", abs(h.tempoPct))
        let c = h.centsOff.rounded().trapFreeInt()
        let cents = c < 5 ? t("inTune", "in tune")
            : (c > 30 ? t("centsBorder", "{c} cents off (borderline)", ["c": c]) : t("cents", "{c} cents off", ["c": c]))
        let fits: String
        if let d = ref.deck {
            fits = t("fitsDeck", "fits deck {d}'s {k}", ["d": performDeckLetter(d), "k": h.refKey])
        } else {
            fits = t("fitsTrack", "fits “{t}” ({k})", ["t": ref.title, "k": h.refKey])
        }
        var s = h.tempoPct >= 0
            ? t("tipUp", "Speed up {p} without keylock → key becomes {k}, {c}; {f} ({r}).",
                ["p": pct, "k": h.effectiveKey, "c": cents, "f": fits, "r": relation(h.relation)])
            : t("tipDown", "Slow down {p} without keylock → key becomes {k}, {c}; {f} ({r}).",
                ["p": pct, "k": h.effectiveKey, "c": cents, "f": fits, "r": relation(h.relation)])
        if h.timeMult == 2 {
            let b = PracticeMode.shared.enabled ? PracticeMode.placeholder : fmt(h.bpm)
            let x = PracticeMode.shared.enabled ? PracticeMode.placeholder : fmt(h.bpm * 2)
            s += " " + t("double", "Counted at double time ({b} BPM → {x}).", ["b": b, "x": x])
        }
        if h.timeMult == 0.5 {
            let b = PracticeMode.shared.enabled ? PracticeMode.placeholder : fmt(h.bpm)
            let x = PracticeMode.shared.enabled ? PracticeMode.placeholder : fmt(h.bpm / 2)
            s += " " + t("half", "Counted at half time ({b} BPM → {x}).", ["b": b, "x": x])
        }
        return s
    }
    private static func fmt(_ b: Double) -> String { b.rounded() == b ? String(Int(b)) : String(format: "%.1f", b) }
}

// MARK: - header controls

/// The Shift match toggle, its options popover and the legend (next to Matches in the browser header).
struct PerformShiftControls: View {
    let model: PerformModel
    @Bindable var state: PerformBrowserState
    @Bindable var store = PerformShiftStore.shared
    let reference: PerformShiftRef?
    var compact = false
    @State private var showOptions = false
    @Environment(LibraryStore.self) private var library
    @Environment(AppModel.self) private var app

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        let reason: String? = app.core.core == nil ? PerfShiftS.noCore : reference == nil ? PerfShiftS.noDeck : nil
        HStack(spacing: 4) {
            PerformDeckButton(title: compact ? "" : PerfShiftS.title, icon: "arrow.up.and.down.text.horizontal", lit: state.onlyShift, color: PerformShiftColor.color,
                              reason: reason, help: PerfShiftS.help, height: 24,
                              onRefuse: { model.refuse(nil, $0) }) { state.onlyShift.toggle() }
            IconButton("slider.horizontal.3", size: 11, help: PerfShiftS.options) { showOptions.toggle() }
                .framedPopover("shift options", isPresented: $showOptions) { options }
        }
        .task { await store.runDemo(model, library) }
    }

    private var options: some View { PerformShiftOptions() }
}

/// [aklower] Shift match options (the header's ⚙ popover; shared by the SwiftUI and AppKit headers).
struct PerformShiftOptions: View {
    @Bindable var store = PerformShiftStore.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(PerfShiftS.options).font(Typo.body(12, .semibold)).foregroundStyle(Tokens.hi)
            Toggle(PerfShiftS.upOnly, isOn: $store.speedUpOnly).help(PerfShiftS.upOnlyHelp)
            stepper(PerfShiftS.maxUp, value: $store.maxUp, range: 1...16)
            stepper(PerfShiftS.maxDown, value: $store.maxDown, range: 0...12).disabled(store.speedUpOnly)
                .opacity(store.speedUpOnly ? 0.4 : 1)
            Toggle(PerfShiftS.extended, isOn: $store.extended)
            Hairline()
            Text(PerfShiftS.cleanerNote).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(Typo.body(12))
        .toggleStyle(.checkbox)
        .padding(Tokens.s4)
        .frame(width: 300)
    }

    private func stepper(_ title: String, value: Binding<Double>, range: ClosedRange<Double>) -> some View {
        HStack {
            Text(title).foregroundStyle(Tokens.text)
            Spacer()
            Text(String(format: "%.0f%%", value.wrappedValue)).font(.system(size: 12, design: .monospaced)).foregroundStyle(Tokens.hi)
            Stepper("", value: value, in: range, step: 1).labelsHidden()
        }
    }
}

/// Under the header, only when there's something to say: the pinned reference ("Shift matches for …") and decks
/// holding a shift match that aren't tempo-matched yet ("Match tempo, keylock off").
struct PerformShiftBar: View {
    let model: PerformModel
    @Bindable var state: PerformBrowserState
    /// What to show: the pinned track (above the list: the user asked for it), or the offers that come by themselves
    /// (below it, so that no row moves under the pointer).
    var pin = true, offered = true
    /// One row with its line.
    static let rowHeight: CGFloat = 31
    @Bindable var store = PerformShiftStore.shared
    @Environment(AppModel.self) private var app
    @State private var width: CGFloat = 1000
    @State private var practiceMode = PracticeMode.shared.enabled

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let offers = offered ? store.offers(model) : []
        let pinned = !pin ? nil : store.pinned.flatMap { app.library.track(id: $0) }
        Group {
            if pinned != nil || !offers.isEmpty {
                VStack(spacing: 0) {
                    if let t = pinned {
                        row {
                            Image(systemName: "pin.fill").font(.system(size: 9)).foregroundStyle(PerformShiftColor.color)
                            Text(PerfShiftS.pinned(t.title)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.middle)
                            if let k = t.key { Text("\(practiceMode ? PracticeMode.placeholder : (t.bpm.map(String.init) ?? "—")) BPM · \(k)").foregroundStyle(Tokens.muted).lineLimit(1) }
                            Spacer(minLength: 0)
                            FlatButton(PerfShiftS.unpin, icon: "xmark", kind: .ghost, compact: true) { store.pinned = nil }
                        }
                    }
                    ForEach(offers, id: \.deck) { o in
                        row {
                            Circle().fill(PerformShiftColor.color).frame(width: 6, height: 6)
                            Text(PerfShiftS.offer(o.deck, o.hit)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.tail)
                                .help(store.ref.map { PerfShiftS.tooltip(o.hit, $0) } ?? "")
                            Spacer(minLength: 0)
                            FlatButton(width < 640 ? "" : PerfShiftS.match, icon: "metronome", compact: true) {
                                store.apply(o.deck, model, toasts: app.toasts)
                            }
                            .help(PerfShiftS.match)
                            IconButton("xmark", size: 9, help: PerfShiftS.dismiss) {
                                if let id = model.trackIDs[o.deck] { store.dismissedOffers.insert("\(o.deck):\(id)") }
                            }
                        }
                    }
                }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: PracticeMode.changedNotification)) { _ in
            practiceMode = PracticeMode.shared.enabled
        }
    }

    private func row(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(spacing: 0) {
            Hairline()
            HStack(spacing: Tokens.s2) { content() }
                .font(Typo.body(11.5))
                .padding(.horizontal, Tokens.s3)
                .frame(height: Self.rowHeight - 1)
        }
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }, action: { width = $0 })
    }
}

// MARK: - table cell

/// The Shift column: "+5.2%  1A → 8A" and a small cents gauge (dot in the middle = in tune; amber past 30 c).
final class PerformShiftCell: NSTableCellView {
    private let label = NSTextField(labelWithString: "")
    private let gauge = PerformCentsGauge()

    override init(frame: NSRect) {
        super.init(frame: frame)
        label.lineBreakMode = .byTruncatingTail
        addSubview(label)
        addSubview(gauge)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var hit: PerformShiftHit?
    private var shownMode: Int?

    func set(_ h: PerformShiftHit?, tip: String?) {
        toolTip = tip
        gauge.isHidden = h == nil
        hit = h
        shownMode = nil
        render()
        needsLayout = true
    }

    /// Narrow column (the Lighting screen's browser): "+5.3% → 6A" without the original key.
    private func text(_ h: PerformShiftHit, _ mode: Int) -> NSAttributedString {
        let a = NSMutableAttributedString(string: h.pctText, attributes: [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .medium),
            .foregroundColor: h.tempoPct >= 0 ? NSColor.white : NSTokens.muted,
        ])
        a.append(NSAttributedString(string: mode == 0 ? "  \(h.key) → " : mode == 1 ? " → " : " ", attributes: [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .regular), .foregroundColor: NSTokens.muted,
        ]))
        a.append(NSAttributedString(string: h.effectiveKey, attributes: [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .semibold), .foregroundColor: PerformShiftColor.ns,
        ]))
        return a
    }

    /// As much as fits: "+5.2%  1A → 8A" + gauge, "+5.2% → 8A" + gauge, or "+5.2% 8A" (narrow Lighting browser).
    private func render() {
        guard bounds.width > 0 else { return }
        guard let h = hit else { label.stringValue = ""; shownMode = 2; return }
        var mode = 2
        for m in 0...1 where text(h, m).size().width <= bounds.width - 58 { mode = m; break }
        guard shownMode != mode else { return }
        shownMode = mode
        label.attributedStringValue = text(h, mode)
        gauge.cents = h.cents
        gauge.isHidden = mode == 2
    }

    override func layout() {
        super.layout()
        render()
        let gw: CGFloat = shownMode == 2 ? -14 : 26
        gauge.frame = NSRect(x: bounds.width - gw - 8, y: (bounds.height - 10) / 2, width: gw, height: 10)
        label.frame = NSRect(x: 8, y: (bounds.height - 16) / 2, width: max(0, bounds.width - gw - 22), height: 16)
    }
}

/// ±50 cents: a hairline, a centre tick, a dot where the track lands.
final class PerformCentsGauge: NSView {
    var cents = 0.0 { didSet { needsDisplay = true } }
    override func draw(_ r: NSRect) {
        let mid = bounds.midY
        NSTokens.lineSoft.withAlphaComponent(0.35).setFill()
        NSRect(x: 0, y: mid - 0.5, width: bounds.width, height: 1).fill()
        NSTokens.faint.setFill()
        NSRect(x: bounds.midX - 0.5, y: mid - 3, width: 1, height: 6).fill()
        let x = bounds.midX + CGFloat(max(-50, min(50, cents)) / 50) * (bounds.width / 2 - 3)
        NSColor(PerformShiftColor.cents(cents)).setFill()
        NSBezierPath(ovalIn: NSRect(x: x - 3, y: mid - 3, width: 6, height: 6)).fill()
    }
}
