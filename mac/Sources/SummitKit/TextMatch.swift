import Foundation

/// [swlib] Forgiving text search: punctuation doesn't matter ("dont" finds "Don't", "jay z" and "jayz" find "Jay-Z"),
/// and a query that matches nothing can be spelled the way the library spells it ("beyonse" -> "beyonce").
/// All text here is already folded (`LibraryStore.fold`).
enum TextMatch {
    static func isMark(_ c: UInt8) -> Bool { !(c >= 0x80 || (c >= 0x30 && c <= 0x39) || (c >= 0x61 && c <= 0x7A) || (c >= 0x41 && c <= 0x5A) || c == 0x20 || c == 0x23) }   // # stays (F#)
    /// Typographic marks as ASCII ones.
    static func ascii(_ s: String) -> String {
        guard s.utf8.contains(where: { $0 == 0xE2 || $0 == 0xC2 }) else { return s }
        return String(s.map { c in
            switch c {
            case "\u{2018}", "\u{2019}", "\u{00B4}", "\u{2032}": return "'"
            case "\u{201C}", "\u{201D}": return "\""
            case "\u{2010}", "\u{2011}", "\u{2012}", "\u{2013}", "\u{2014}": return "-"
            default: return c
            }
        })
    }
    /// The text again with marks removed ("jayz") and as spaces ("jay z"); empty when it has none.
    static func plain(_ text: String) -> String {
        let t = ascii(text)
        guard t.utf8.contains(where: isMark) else { return "" }
        let joined = t.utf8.filter { !isMark($0) }, spaced = t.utf8.map { isMark($0) ? 0x20 : $0 }
        return "\n" + (t == text ? "" : t + "\n") + String(decoding: joined, as: UTF8.self) + "\n" + String(decoding: spaced, as: UTF8.self)
    }
    /// The words of a text, marks removed.
    static func words(_ text: String) -> [String] {
        let t = ascii(text)
        let bytes = t.utf8.contains(where: isMark) ? String(decoding: t.utf8.filter { !isMark($0) }, as: UTF8.self) : t
        return bytes.split(separator: " ").filter { $0.utf8.count >= 4 }.map(String.init)
    }

    /// Words that name a fact instead of text: one tempo range ("124-128") and a key ("8A").
    struct Facts: Sendable {
        var tempo: ClosedRange<Int>?
        var key: String?
        var rest: [String] = []
        var any: Bool { tempo != nil || key != nil }
        init(_ words: [String]) {
            for w in words {
                if tempo == nil, let r = Self.range(w) { tempo = r }
                else if key == nil, Self.isKey(w) { key = w }
                else { rest.append(w) }
            }
        }
        /// 40 to 250, the lower one first: "99-problems" and years stay text.
        static func range(_ w: String) -> ClosedRange<Int>? {
            let p = TextMatch.ascii(w).split(separator: "-", omittingEmptySubsequences: false)
            guard p.count == 2, let a = Int(p[0]), let b = Int(p[1]), a >= 40, b <= 250, a <= b else { return nil }
            return a...b
        }
        static func isKey(_ w: String) -> Bool {
            guard let l = w.last, l == "a" || l == "b", let n = Int(w.dropLast()), w.first != "0", w.first != "+" else { return false }
            return (1...12).contains(n)
        }
        func hit(_ t: Track) -> Bool {
            if let tempo { guard let b = t.bpm, tempo.contains(b) else { return false } }
            if let key { guard t.key?.lowercased() == key else { return false } }
            return true
        }
    }

    /// A query's words as bytes: every word as typed, or every word without its marks.
    struct Needles: Sendable {
        let typed: [[UInt8]]
        let bare: [[UInt8]]?
        init(_ words: [String]) {
            typed = words.map { Array($0.utf8) }
            let a = words.map(TextMatch.ascii)
            let b = a.flatMap { w -> [[UInt8]] in
                // An apostrophe joins (don't -> dont), other marks separate (jay-z -> jay z).
                w.utf8.filter { $0 != 0x27 }.split(whereSeparator: TextMatch.isMark).map(Array.init)
            }
            bare = b.isEmpty || b == typed ? nil : b
        }
        func hit(_ hay: [UInt8]) -> Bool {
            LibraryStore.contains(hay, all: typed) || (bare.map { LibraryStore.contains(hay, all: $0) } ?? false)
        }
    }

    /// The words of the library's titles and artists, for finding the closest spelling.
    struct Spelling: Sendable {
        let words: [[UInt8]]
        let uses: [Int]
        init(_ v: [String: Int]) {
            words = v.keys.map { Array($0.utf8) }
            uses = v.values.map { $0 }
        }
        func correct(_ query: String) -> String? {
            let q = TextMatch.ascii(query).split(whereSeparator: \.isWhitespace).map { Array($0.utf8.filter { !TextMatch.isMark($0) }) }.filter { !$0.isEmpty }
            guard !q.isEmpty, !words.isEmpty else { return nil }
            var out: [String] = [], changed = false
            for w in q {
                var use = w
                let digits = w.allSatisfy { $0 >= 0x30 && $0 <= 0x39 }
                if w.count >= 4, !digits, !words.contains(where: { LibraryStore.contains($0, all: [w]) }) {
                    guard let c = nearest(w) else { return nil }
                    use = c; changed = true
                }
                out.append(String(decoding: use, as: UTF8.self))
            }
            return changed ? out.joined(separator: " ") : nil
        }
        /// The closest word: one slip for 4 to 7 letters, two from 8. Ties: the word used most.
        private func nearest(_ w: [UInt8]) -> [UInt8]? {
            let most = w.count >= 8 ? 2 : 1
            var best: (Int, Int, Int)?   // slips, letters still to type, -uses
            var at = -1
            for (i, v) in words.enumerated() where v.count >= w.count - most {
                guard v[0] == w[0] || v[1] == w[0] || v[0] == w[1] else { continue }
                guard let (d, rest) = TextMatch.slips(w, v, most) else { continue }
                let s = (d, rest, -uses[i])
                if best == nil || s < best! { best = s; at = i }
            }
            return at < 0 ? nil : words[at]
        }
    }

    /// Slips (a letter wrong, missing, extra, or two swapped) between a typed word and the start of `v`, at most `most`;
    /// and how many letters of `v` are left after it.
    static func slips(_ w: [UInt8], _ v: [UInt8], _ most: Int) -> (Int, Int)? {
        let n = w.count, m = min(v.count, n + most)
        var pp = [Int](repeating: 0, count: m + 1), p = Array(0...m), c = p
        for i in 1...n {
            c[0] = i
            var low = i
            for j in 1...max(m, 1) where j <= m {
                var x = min(p[j] + 1, c[j - 1] + 1, p[j - 1] + (w[i - 1] == v[j - 1] ? 0 : 1))
                if i > 1, j > 1, w[i - 1] == v[j - 2], w[i - 2] == v[j - 1] { x = min(x, pp[j - 2] + 1) }
                c[j] = x; low = min(low, x)
            }
            if low > most { return nil }
            (pp, p, c) = (p, c, pp)
        }
        var best: (Int, Int)?
        for j in max(0, n - most)...m where p[j] <= most {
            let s = (p[j], v.count - j)
            if best == nil || s < best! { best = s }
        }
        return best
    }
}
