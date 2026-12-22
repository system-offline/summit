import AppKit
import SummitUI

// [swperf] Tracks heard tonight: a deck that played 30 s with its fader (and the crossfader) open marks its track. The
// browser dims the title and adds a tick, so a track isn't played twice by accident. Kept for 10 hours across a relaunch (a
// crash mid-set keeps the marks); never written to the library.

@MainActor @Observable final class PerformPlayed {
    static let shared = PerformPlayed()
    static let need = 30.0, keep = 10 * 3600.0
    private static let key = "perform.playedTonight"

    /// uid → when it was marked (unix seconds).
    private(set) var at: [String: Double] = [:]
    private(set) var revision = 0
    @ObservationIgnored private var heard: [String: Double] = [:]
    @ObservationIgnored private let persists: Bool
    @ObservationIgnored private let clock: () -> Double

    init(persists: Bool = !PerformModel.isSnapshot && ProcessInfo.processInfo.environment["SUMMIT_UIQA"] == nil,
         clock: @escaping () -> Double = { Date().timeIntervalSince1970 }) {
        self.persists = persists; self.clock = clock
        if persists, let d = FastPrefs.store.dictionary(forKey: Self.key) as? [String: Double] {
            let now = clock()
            at = d.filter { now - $0.value < Self.keep }
        }
    }

    /// Called about 4× a second with the tracks the room hears now.
    func tick(_ audible: [String], seconds: Double) {
        guard seconds > 0, seconds < 5 else { return }   // a sleep or a stall isn't playing time
        for id in audible where at[id] == nil {
            let h = heard[id, default: 0] + seconds
            heard[id] = h
            if h >= Self.need { heard[id] = nil; at[id] = clock(); changed() }
        }
    }

    func forget(_ ids: [String]) {
        let had = ids.filter { at[$0] != nil }
        guard !had.isEmpty else { return }
        for id in had { at[id] = nil; heard[id] = nil }
        changed()
    }
    func forgetAll() { guard !at.isEmpty else { return }; at = [:]; heard = [:]; changed() }
    func restore(_ old: [String: Double]) { at.merge(old) { a, _ in a }; changed() }

    private func changed() {
        revision += 1
        if persists { FastPrefs.store.set(at, forKey: Self.key) }
    }

    func tip(_ id: String) -> String? {
        at[id].map { L("perform.played.tip", en: "Played tonight at {t}", ["t": Date(timeIntervalSince1970: $0).formatted(date: .omitted, time: .shortened)]) }
    }
    static var forgetTitle: String { L("perform.played.forget", en: "Not Played Tonight") }
    static var forgetAllTitle: String { L("perform.played.forgetAll", en: "Clear All Played Marks") }
    static var cleared: String { L("perform.played.cleared", en: "Played marks cleared") }
}
