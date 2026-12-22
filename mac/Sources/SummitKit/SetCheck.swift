import Foundation

/// [swlib] "Set check": what stands out when a playlist is played in order. Facts only (tempo, repeats), no rating.
/// "Bridge songs": for one step, songs whose tempo lies between the two and which sound like both.
public enum SetCheck {
    public enum Note: Hashable, Sendable {
        /// Tempo step in percent (signed), the nearest way: half and double time count as the same tempo.
        case tempo(Double)
        /// The same artist again, this many songs after the last time (1 = the next song).
        case artist(String, Int)
        /// Three or more songs in a row by one artist (the row is the first of them).
        case run(String, Int)
        /// The same song again (title and artist): first at this row.
        case song(Int)
    }
    public struct Item: Hashable, Sendable {
        /// The row the note is about; a tempo step is from the row before it.
        public var row: Int
        public var note: Note
        public init(row: Int, note: Note) { self.row = row; self.note = note }
    }
    /// What to list. A tempo step bigger than `limit` percent is a jump: 8 is the decks' usual pitch range.
    public struct Options: Hashable, Sendable {
        public var limit: Double, tempo: Bool, artists: Bool
        public init(limit: Double = 8, tempo: Bool = true, artists: Bool = true) { self.limit = limit; self.tempo = tempo; self.artists = artists }
    }

    /// Percent from `a` to `b`, the nearest of straight, half and double time. Nil without tempos.
    public static func step(_ a: Int?, _ b: Int?) -> Double? { nearest(a, b)?.percent }
    /// The same with how the second song is counted: 1 straight, 2 double time, 0.5 half time.
    public static func nearest(_ a: Int?, _ b: Int?) -> (percent: Double, times: Double)? {
        guard let a, let b, a > 0, b > 0 else { return nil }
        return [1.0, 2, 0.5].map { ((Double(b) * $0 / Double(a) - 1) * 100, $0) }.min { abs($0.0) < abs($1.0) }
    }

    public static func items(_ tracks: [Track], _ o: Options = Options(), artistWithin: Int = 3) -> [Item] {
        var out: [Item] = []
        /// Songs in a row per artist, and the line of the song before (its first song, its place in `out`).
        var streak: [String: (start: Int, last: Int)] = [:], prev: (row: Int, start: Int, item: Int)?
        var lastArtist: [String: Int] = [:], firstSong: [String: Int] = [:]
        for (k, t) in tracks.enumerated() {
            if o.tempo, k > 0, let s = step(tracks[k - 1].bpm, t.bpm), abs(s) > o.limit + 0.001 { out.append(Item(row: k, note: .tempo(s))) }
            let song = TreeState.songKey(title: t.title, artist: t.artist)
            let again = t.title.isEmpty ? nil : firstSong[song]
            if let f = again { out.append(Item(row: k, note: .song(f))) } else { firstSong[song] = k }
            var near: (String, Int)?, best: (name: String, start: Int)?
            for a in LibraryStore.splitArtists(t.artist) {
                let key = LibraryStore.fold(a)
                if let l = lastArtist[key], l < k, k - l <= artistWithin, near == nil || k - l < near!.1 { near = (a, k - l) }
                lastArtist[key] = k
                let start = streak[key].map { $0.last >= k - 1 ? $0.start : k } ?? k
                streak[key] = (start, k)
                if start < best?.start ?? k { best = (a, start) }
            }
            guard o.artists, again == nil, let near else { continue }
            guard let best else { out.append(Item(row: k, note: .artist(near.0, near.1))); continue }
            let n = k - best.start + 1
            let item = n == 2 ? Item(row: k, note: .artist(best.name, 1)) : Item(row: best.start, note: .run(best.name, n))
            // The line of the same songs grows instead of a second one.
            if let p = prev, p.row == k - 1, p.start == best.start { out[p.item] = item; prev = (k, p.start, p.item) }
            else { out.append(item); prev = (k, best.start, out.count - 1) }
        }
        // A run stands at its first song: back in row order.
        return out.enumerated().sorted { ($0.element.row, $0.offset) < ($1.element.row, $1.offset) }.map(\.element)
    }

    /// A tempo as it counts next to `a`: 85 after 134 counts as 170.
    public static func counted(_ b: Int?, after a: Int?) -> Double? { nearest(a, b).map { Double(b!) * $0.times } }

    public struct Bridge: Hashable, Sendable {
        public var track: Track
        /// Its tempo in the count of the two songs around it.
        public var bpm: Double
    }

    /// Songs to put between `a` and `b`. `nearA` / `nearB`: the library rows that sound most like each, best first.
    /// Counted like the two songs, the tempo lies between them (for a step within the limit: near them), and both new
    /// steps are clearly smaller than the old one. Steps within the limit first, then the best sound match.
    public static func bridges(from a: Track, to b: Track, nearA: [Int], nearB: [Int], tracks: [Track],
                               exclude: Set<String>, tempo limit: Double = 8, limit most: Int = 12) -> [Bridge] {
        guard let start = a.bpm.map(Double.init), start > 0, let end = counted(b.bpm, after: a.bpm) else { return [] }
        let whole = abs(end / start - 1) * 100
        let slack = whole <= limit ? 1 + limit / 200 : 1
        let lo = min(start, end) / slack, hi = max(start, end) * slack
        let miss = max(nearA.count, nearB.count) + 1
        let ra = Dictionary(nearA.enumerated().map { ($1, $0) }, uniquingKeysWith: min)
        let rb = Dictionary(nearB.enumerated().map { ($1, $0) }, uniquingKeysWith: min)
        var songs = Set([a, b].map { TreeState.songKey(title: $0.title, artist: $0.artist) })
        var found: [(key: (Int, Int, Int), bpm: Double)] = []
        for i in Set(nearA).union(nearB) {
            guard tracks.indices.contains(i), !exclude.contains(tracks[i].id), tracks[i].id != a.id, tracks[i].id != b.id,
                  let own = tracks[i].bpm.map(Double.init), own > 0,
                  let t = [own, own * 2, own / 2].first(where: { $0 >= lo && $0 <= hi }) else { continue }
            let worst = max(abs(t / start - 1), abs(end / t - 1)) * 100
            guard worst <= limit || worst < whole * 0.75 else { continue }
            found.append(((worst > limit ? 1 : 0, (ra[i] ?? miss) + (rb[i] ?? miss), i), t))
        }
        var out: [Bridge] = []
        for f in found.sorted(by: { $0.key < $1.key }) where out.count < most {
            let t = tracks[f.key.2]
            if songs.insert(TreeState.songKey(title: t.title, artist: t.artist)).inserted { out.append(Bridge(track: t, bpm: f.bpm)) }
        }
        return out
    }
}
