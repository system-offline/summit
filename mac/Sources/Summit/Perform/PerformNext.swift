import AppKit
import SummitKit
import SummitUI

// [swperf] "Next": what could follow the deck you're hearing, in the order the DJ thinks: tracks they paired with it, then
// feeling / colour (Sound, Mood, Texture tags), then groove (Groove, Beat, Feel tags), then whether tempo and key fit. Only
// the user's own tags and pairs count: nothing is guessed or tagged. Tracks played tonight and tracks on a deck are left out.

struct PerformNextQuery: Sendable {
    var refID: String
    var refTitle: String
    var match: PerformMatchRef?
    var tags: TagSnapshot?
    var partners: Set<String>
    var skip: Set<String>
}

enum PerformNextRank {
    static let feeling: Set<String> = ["sound", "mood", "texture"]
    static let groove: Set<String> = ["groove", "beat", "feel"]

    struct Fit: Equatable, Sendable {
        var score: Double
        var pair = false
        var feeling: [String] = []
        var groove: [String] = []
        var bpm = false
        var key = false
    }

    /// Shared share of one group of tags: 1 = exactly the same tags, 0 = none in common.
    static func overlap(_ a: Set<Int>, _ b: Set<Int>) -> Double {
        let n = a.intersection(b).count
        return n == 0 ? 0 : Double(n) / Double(a.union(b).count)
    }

    struct Ref {
        var feeling: Set<Int>
        var groove: Set<Int>
    }
    static func ref(_ id: String, _ tags: TagSnapshot?) -> Ref {
        guard let tags else { return Ref(feeling: [], groove: []) }
        return Ref(feeling: tags.tagIDs(id, in: feeling), groove: tags.tagIDs(id, in: groove))
    }

    /// nil = nothing in common (a fitting tempo or key alone isn't a reason: Matches shows those).
    static func fit(_ t: Track, _ q: PerformNextQuery, _ r: Ref) -> Fit? {
        guard t.id != q.refID, !q.skip.contains(t.id) else { return nil }
        let pair = q.partners.contains(t.id)
        let has = q.tags?.confirmed[t.id] != nil
        guard pair || has else { return nil }
        let theirs = has ? ref(t.id, q.tags) : Ref(feeling: [], groove: [])
        let f = overlap(r.feeling, theirs.feeling), g = overlap(r.groove, theirs.groove)
        guard pair || f > 0 || g > 0 else { return nil }
        var out = Fit(score: 0, pair: pair)
        out.feeling = q.tags?.names(r.feeling.intersection(theirs.feeling)) ?? []
        out.groove = q.tags?.names(r.groove.intersection(theirs.groove)) ?? []
        out.bpm = performBPMMatches(t.bpm.map(Double.init), q.match?.bpm)
        out.key = PerformCamelot.compatible(t.key, q.match?.key)
        // Feeling slightly ahead of groove; tempo and key only settle near-ties (0.4 at most).
        out.score = (pair ? 10 : 0) + 1.15 * f + g + (out.bpm ? 0.25 : 0) + (out.key ? 0.15 : 0)
        return out
    }

    static func rank(_ ts: [Track], _ q: PerformNextQuery) -> [Track] {
        let r = ref(q.refID, q.tags)
        return ts.compactMap { t in fit(t, q, r).map { ($0.score, t) } }
            .sorted { $0.0 != $1.0 ? $0.0 > $1.0 : $0.1.index < $1.1.index }.map(\.1)
    }
}

@MainActor enum PerfNextS {
    static var title: String { L("perform.next", en: "Next") }
    static var help: String { L("perform.next.help", en: "What could follow the deck you're hearing, best first: tracks you paired with it, then the same feeling / colour, then the same groove, then tempo and key. Uses only your own tags and pairs; leaves out tracks already played tonight. Hover a row to see why.") }
    static var noDeck: String { L("perform.next.noDeck", en: "Load a track onto a deck first: Next follows it") }
    static func legend(_ d: Int) -> String { L("perform.next.legend", en: "Feels like deck {d}", ["d": performDeckLetter(d)]) }
    static var noneTitle: String { L("perform.next.noneTitle", en: "Nothing to go on yet") }
    static func none(_ title: String, tagged: Bool) -> String {
        tagged ? L("perform.next.none", en: "No other track here shares a feeling or groove tag with “{t}”. Try All tracks, or Matches for tempo and key.", ["t": title])
            : L("perform.next.untagged", en: "“{t}” has no feeling or groove tags and no pairs. Tag it (right-click › Tags, or ⌘T) and Next lists what feels like it. Matches works from tempo and key alone.", ["t": title])
    }
    static var off: String { L("perform.next.off", en: "Turn off Next") }
    static func why(_ f: PerformNextRank.Fit) -> String {
        var p: [String] = []
        if f.pair { p.append(L("perform.next.pair", en: "you paired them")) }
        if !f.feeling.isEmpty { p.append(L("perform.next.feeling", en: "same feeling: {t}", ["t": f.feeling.joined(separator: ", ")])) }
        if !f.groove.isEmpty { p.append(L("perform.next.groove", en: "same groove: {t}", ["t": f.groove.joined(separator: ", ")])) }
        p.append(f.bpm ? L("perform.next.bpm", en: "tempo fits") : L("perform.next.noBpm", en: "tempo is more than 6% away"))
        p.append(f.key ? L("perform.next.key", en: "key fits") : L("perform.next.noKey", en: "key may clash"))
        let s = p.joined(separator: " · ")
        return s.prefix(1).uppercased() + s.dropFirst()
    }
}
