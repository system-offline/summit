import Foundation

/// [swlib] "Set check": what stands out when a playlist is played in order. Facts only (tempo, repeats), no rating.
/// "Bridge songs": for one step, songs whose tempo lies between the two and which sound like both.
public enum SetCheck {
    public enum Note: Hashable, Sendable {
        /// Tempo step in percent (signed), the nearest way: half and double time count as the same tempo.
        case tempo(Double)
        /// The same artist again, this many songs after the last time (1 = the next song).
        case artist(String, Int)
        /// The same song again (title and artist): first at this row.
        case song(Int)
    }
    public struct Item: Hashable, Sendable {
        /// The row the note is about; a tempo step is from the row before it.
        public var row: Int
        public var note: Note
        public init(row: Int, note: Note) { self.row = row; self.note = note }
    }
    /// A tempo step bigger than this (percent) is listed: more than a ±6 % pitch fader covers.
    public static let tempoLimit = 6.0

    /// Percent from `a` to `b`, the nearest of straight, half and double time. Nil without tempos.
    public static func step(_ a: Int?, _ b: Int?) -> Double? { nearest(a, b)?.percent }
    /// The same with how the second song is counted: 1 straight, 2 double time, 0.5 half time.
    public static func nearest(_ a: Int?, _ b: Int?) -> (percent: Double, times: Double)? {
        guard let a, let b, a > 0, b > 0 else { return nil }
        return [1.0, 2, 0.5].map { ((Double(b) * $0 / Double(a) - 1) * 100, $0) }.min { abs($0.0) < abs($1.0) }
    }

    public static func items(_ tracks: [Track], artistWithin: Int = 3) -> [Item] {
        var out: [Item] = []
        var lastArtist: [String: Int] = [:], firstSong: [String: Int] = [:]
        for (k, t) in tracks.enumerated() {
            if k > 0, let s = step(tracks[k - 1].bpm, t.bpm), abs(s) > tempoLimit { out.append(Item(row: k, note: .tempo(s))) }
            let song = TreeState.songKey(title: t.title, artist: t.artist)
            let again = t.title.isEmpty ? nil : firstSong[song]
            if let f = again { out.append(Item(row: k, note: .song(f))) } else { firstSong[song] = k }
            var near: (String, Int)?
            for a in LibraryStore.splitArtists(t.artist) {
                let key = LibraryStore.fold(a)
                if let l = lastArtist[key], l < k, k - l <= artistWithin, near == nil || k - l < near!.1 { near = (a, k - l) }
                lastArtist[key] = k
            }
            if again == nil, let near { out.append(Item(row: k, note: .artist(near.0, near.1))) }
        }
        return out
    }

    /// Songs to put between `a` and `b`. `nearA` / `nearB`: the library rows that sound most like each, best first.
    /// Both steps must be smaller than the one they replace; those within the limit come first, then the best sound match.
    public static func bridges(from a: Track, to b: Track, nearA: [Int], nearB: [Int], tracks: [Track],
                               exclude: Set<String>, limit: Int = 12) -> [Track] {
        let whole = abs(step(a.bpm, b.bpm) ?? 0)
        var rank: [Int: Int] = [:]
        let miss = max(nearA.count, nearB.count) + 1
        let ra = Dictionary(nearA.enumerated().map { ($1, $0) }, uniquingKeysWith: min)
        let rb = Dictionary(nearB.enumerated().map { ($1, $0) }, uniquingKeysWith: min)
        for i in Set(nearA).union(nearB) { rank[i] = (ra[i] ?? miss) + (rb[i] ?? miss) }
        var songs = Set([a, b].map { TreeState.songKey(title: $0.title, artist: $0.artist) })
        let found = rank.compactMap { i, r -> (Int, Int, Int)? in
            guard tracks.indices.contains(i), !exclude.contains(tracks[i].id), tracks[i].id != a.id, tracks[i].id != b.id,
                  let x = step(a.bpm, tracks[i].bpm), let y = step(tracks[i].bpm, b.bpm) else { return nil }
            let worst = max(abs(x), abs(y))
            guard worst <= tempoLimit || worst < whole * 0.75 else { return nil }
            return (worst > tempoLimit ? 1 : 0, r, i)
        }.sorted { $0 < $1 }
        var out: [Track] = []
        for f in found where out.count < limit {
            let t = tracks[f.2]
            if songs.insert(TreeState.songKey(title: t.title, artist: t.artist)).inserted { out.append(t) }
        }
        return out
    }
}
