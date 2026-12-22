import AppKit
import PerformEngine
import SummitCoreKit
import SummitUI
import SwiftUI

// [swperf] Song sections on the decks: "BREAK · DROP in 8 bars" in the time row (counts down with the playhead), and a
// thin ribbon of the whole song's sections under the overview. Read once per load from the library's own analysis
// (`segments.list`), never written. The countdown is a frame sink that only builds a string when what it says changes.

/// One stretch of a song (neighbours of the same kind joined).
struct PerformSection: Equatable, Sendable {
    var start: Double
    var end: Double
    var kind: String
}

struct PerformSectionTimeline: Equatable, Sendable {
    var sections: [PerformSection]

    init(_ raw: [PerformSection]) {
        var out: [PerformSection] = []
        for s in raw.sorted(by: { $0.start < $1.start }) where s.start.isFinite && s.end.isFinite && s.end > s.start {
            if let l = out.last, l.kind == s.kind, s.start - l.end < 1 { out[out.count - 1].end = max(l.end, s.end) } else { out.append(s) }
        }
        sections = out
    }

    /// What the playhead is in, what comes next and how many beats away it is (track time, so a tempo change doesn't
    /// move it). `next` nil: the last section, counted to its end.
    struct Now: Equatable {
        var kind: String
        var next: String?
        var beats: Int
        /// The deck loops: the next section isn't coming, so nothing is counted.
        var holding = false
    }

    func now(at t: Double, bpm: Double?) -> Now? {
        guard t.isFinite, let bpm, bpm > 0, let i = sections.lastIndex(where: { $0.start <= t + 0.02 }), t < sections[i].end else { return nil }
        let next = i + 1 < sections.count ? sections[i + 1] : nil
        // 0.1 beat of slack: exactly on a beat counts that beat, not one more.
        let beats = ((next?.start ?? sections[i].end) - t) * bpm / 60 - 0.1
        guard beats.isFinite, beats < 100_000 else { return nil }
        return Now(kind: sections[i].kind, next: next?.kind, beats: max(Int(beats.rounded(.up)), 1))
    }
}

@MainActor enum PerfSectionS {
    /// "BREAK · DROP in 8 bars"; the last bar counts beats.
    static func text(_ n: PerformSectionTimeline.Now) -> String {
        let here = LightNames.sectionKind(n.kind).uppercased()
        let far: String
        if n.beats <= 4 { far = n.beats == 1 ? L("perform.sec.beat", en: "1 beat") : L("perform.sec.beats", en: "{n} beats", ["n": n.beats]) }
        else { far = L("perform.sec.bars", en: "{n} bars", ["n": (n.beats + 3) / 4]) }
        if n.holding { return here }
        guard let next = n.next else { return L("perform.sec.ends", en: "{k} · ends in {n}", ["k": here, "n": far]) }
        return L("perform.sec.next", en: "{k} · {x} in {n}", ["k": here, "x": LightNames.sectionKind(next).uppercased(), "n": far])
    }
    static var help: String { L("perform.sec.help", en: "Where the song is and what comes next, in bars (Summit's own analysis; edit the grid if the count is off). It lights up for the last 8 bars. While the deck loops it shows only the section.") }
    static func ribbonHelp(_ t: PerformSectionTimeline) -> String {
        L("perform.sec.ribbon", en: "The song's sections") + "\n" + t.sections.map { "\(PerformTimeText.precise($0.start))  \(LightNames.sectionKind($0.kind))" }.joined(separator: "\n")
    }
}

/// The loaded tracks' sections. Views read `timeline(uid)` under observation; a miss starts the read off main.
@MainActor @Observable final class PerformSectionStore {
    static let shared = PerformSectionStore()
    private(set) var byUID: [String: PerformSectionTimeline] = [:]
    @ObservationIgnored private var loading: Set<String> = []
    @ObservationIgnored private var asked: [Int: String] = [:]
    @ObservationIgnored private var token: NSObjectProtocol?

    /// The track on deck `d` (its load generation makes a re-load read again: the analysis may have improved since).
    func timeline(deck d: Int, uid: String?, gen: UInt64, core: SummitCore?) -> PerformSectionTimeline? {
        guard let uid else { asked[d] = nil; return nil }
        let have = byUID[uid]
        let key = "\(uid)|\(gen)"
        if asked[d] != key, let core { asked[d] = key; read(uid, core) }
        return have
    }

    /// The library's analysis moved on: read this track's sections again (the ones shown stay until the answer is in).
    func refresh(_ uid: String, core: SummitCore) { read(uid, core) }

    private func read(_ uid: String, _ core: SummitCore) {
        guard !loading.contains(uid) else { return }
        loading.insert(uid)
        Task.detached(priority: .userInitiated) {
            let segs = (try? core.call("segments.list", ["uid": CoreJSON.string(uid)], as: [GESegment].self)) ?? []
            let t = PerformSectionTimeline(segs.filter { $0.level == "section" }.compactMap { s in
                s.kind.map { PerformSection(start: s.startMs / 1000, end: s.endMs / 1000, kind: $0) }
            })
            await MainActor.run { self.store(uid, t) }
        }
    }

    func store(_ uid: String, _ t: PerformSectionTimeline) {
        loading.remove(uid)
        if byUID[uid] != t { byUID[uid] = t }
        if byUID.count > 24 {
            let keep = Set(PerformModel.shared.trackIDs.compactMap { $0 } + [uid])
            for k in byUID.keys where !keep.contains(k) { byUID[k] = nil }
        }
    }
}

extension PerformModel {
    /// [swperf] Summit's analysis changed something (a background job ended, or "Analyze now" in the Grid editor): tracks
    /// on the decks show their new sections without a reload. A deck standing still without a loop also takes the new
    /// grid; on a playing or looping deck a new grid would jump the beat phase, so it gets that with its next load.
    func analysisChanged(core: SummitCore) {
        for uid in Set(trackIDs.compactMap { $0 }) { PerformSectionStore.shared.refresh(uid, core: core) }
        guard let api else { return }
        for d in 0..<Self.maxDecks where canTakeGrid(d) {
            guard let uid = trackIDs[d], let e = engineForGrid else { continue }
            let gen = e.snapshot().deck(d).loadGen
            Task { [weak self] in
                guard let grids = try? await api.performTrack(uid).grids, grids != .null, let self, self.canTakeGrid(d), self.trackIDs[d] == uid,
                      let e = self.engineForGrid, e.snapshot().deck(d).loadGen == gen else { return }
                if let s = Self.sentGrids[d], s.gen == gen, s.grids == grids { return }
                Self.sendGrids(e, d, gen: gen, grids)
            }
        }
    }
    func canTakeGrid(_ d: Int) -> Bool { decks[d].loaded && !decks[d].playing && decks[d].loopBeats == nil && loadingIDs[d] == nil }
}

/// The countdown label's text, rebuilt only when the section, the bar (or the last bar's beat) changes.
@MainActor final class PerformSectionCountdown {
    var timeline: PerformSectionTimeline? { didSet { if timeline != oldValue { last = nil; shown = ("", .clear) } } }
    private var last: PerformSectionTimeline.Now?
    private var shown: (String, NSColor) = ("", .clear)
    /// Strings built (tests: a steady playhead builds one a bar, not one a frame).
    private(set) var builds = 0

    /// The text on screen now (tests).
    var current: String { shown.0 }

    func text(at t: Double, bpm: Double?, looping: Bool = false) -> (String, NSColor) {
        guard let timeline, var n = timeline.now(at: t, bpm: bpm) else {
            if last != nil { last = nil; shown = ("", .clear) }
            return shown
        }
        if looping { n = .init(kind: n.kind, next: nil, beats: 0, holding: true) } else if n.beats > 4 { n.beats = (n.beats + 3) / 4 * 4 }   // whole bars: changes once a bar
        if n == last { return shown }
        last = n
        builds += 1
        let soon = !n.holding && n.beats <= 32
        shown = (PerfSectionS.text(n), soon ? Self.color(n.next) : PKColor.muted)
        return shown
    }
    /// Intro / outro are too dark as text and a groove's blue looks like the far-away grey-blue: those light up white.
    static func color(_ kind: String?) -> NSColor {
        guard let kind, !["intro", "outro", "verse"].contains(kind) else { return PKColor.hi }
        return NSColor(LightNames.sectionColor(kind))
    }
}

/// The song's sections as a 3 pt ribbon (plain layers: nothing is drawn per frame).
@MainActor final class PKSectionRibbon: PKTipView {
    private var bars: [CALayer] = []
    private(set) var timeline: PerformSectionTimeline?
    private var duration = 0.0

    func set(_ t: PerformSectionTimeline?, duration: Double) {
        guard t != timeline || duration != self.duration else { return }
        timeline = t; self.duration = duration
        tip = t.map { t in { PerfSectionS.ribbonHelp(t) } }
        needsLayout = true
    }
    var count: Int { bars.filter { !$0.isHidden }.count }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let ss = duration > 0 ? timeline?.sections ?? [] : []
        while bars.count < ss.count { let l = CALayer(); bars.append(l); layer?.addSublayer(l) }
        for (i, l) in bars.enumerated() {
            guard i < ss.count else { l.isHidden = true; continue }
            let x0 = (bounds.width * min(max(ss[i].start / duration, 0), 1)).rounded(), x1 = (bounds.width * min(max(ss[i].end / duration, 0), 1)).rounded()
            l.isHidden = false
            l.backgroundColor = NSColor(LightNames.sectionColor(ss[i].kind)).withAlphaComponent(0.85).cgColor
            l.frame = CGRect(x: x0, y: 0, width: max(x1 - x0 - 1, 1), height: bounds.height)
        }
    }
}
