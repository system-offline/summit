import SummitUI
import SwiftUI

/// [perfui] `ViewThatFits(in: .horizontal)` for rows whose candidates' ideal widths only change with a few known
/// inputs (`key`): picks the first candidate whose ideal width fits the width offered, like ViewThatFits, but measures
/// the candidates once per key (cached process-wide), not on every layout pass. ViewThatFits measures every candidate
/// on every pass and each enclosing stack probes it again, which made the 2 <-> 4 deck switch take ~700 ms.
///
/// The row takes the whole width offered (the rows it replaces all end in a Spacer or a flexible title).
/// `CachedFitWidths` holds the measured ideals; a new key measures its candidates once, hidden, then shows the pick.
struct CachedFit<Content: View>: View {
    let key: String
    let count: Int
    @ViewBuilder let candidate: (Int) -> Content
    @State private var width: CGFloat?
    @State private var measured: [Int: CGFloat] = [:]
    @State private var measuredKey = ""

    init(key: String, count: Int, @ViewBuilder candidate: @escaping (Int) -> Content) {
        self.key = key
        self.count = count
        self.candidate = candidate
    }

    private var ideals: [CGFloat]? {
        if let c = CachedFitWidths.cache[key] { return c }
        if measuredKey == key, measured.count == count { return (0..<count).map { measured[$0] ?? 0 } }
        return nil
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let ideals = ideals
        let w = width ?? CachedFitWidths.lastWidth[key]
        let pick = CachedFitWidths.pick(ideals, width: w, count: count)
        candidate(pick)   // minWidth 0: the frame reports the width offered, never the candidate's overflow
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            .onGeometryChange(for: CGFloat.self, of: { ($0.size.width * 2).rounded() / 2 }) { v in
                if width != v { width = v }
                CachedFitWidths.lastWidth[key] = v
            }
            .background(alignment: .topLeading) {
                if ideals == nil {   // measure once per key: every candidate at its ideal width, hidden
                    ZStack(alignment: .topLeading) {
                        ForEach(0..<count, id: \.self) { i in
                            candidate(i).fixedSize()
                                .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { v in record(i, v) }
                        }
                    }
                    .hidden()
                    .environment(\.uiAnchorsOff, true)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
            }
    }

    private func record(_ i: Int, _ v: CGFloat) {
        if measuredKey != key { measuredKey = key; measured = [:] }
        measured[i] = v
        if measured.count == count {
            if CachedFitWidths.cache.count > 512 { CachedFitWidths.cache.removeAll(keepingCapacity: true) }   // bounded
            CachedFitWidths.cache[key] = (0..<count).map { measured[$0] ?? 0 }
        }
    }
}

@MainActor enum CachedFitWidths {
    /// key → each candidate's ideal width.
    static var cache: [String: [CGFloat]] = [:]
    /// key → the width last offered (a first guess for views created later, e.g. decks C and D).
    static var lastWidth: [String: CGFloat] = [:]

    /// The first candidate whose ideal fits `width` (0.5 pt slack), else the last; candidate 0 while unknown.
    static func pick(_ ideals: [CGFloat]?, width: CGFloat?, count: Int) -> Int {
        guard let ideals, let width else { return 0 }
        return ideals.firstIndex { $0 <= width + 0.5 } ?? count - 1
    }
}
