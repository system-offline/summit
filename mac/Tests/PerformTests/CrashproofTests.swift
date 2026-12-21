import PerformEngine
import Foundation
import QuartzCore
import SummitKit
import Testing
@testable import Summit

// [crashproof] One test per crash signature seen in ~/Library/Logs/DiagnosticReports (2026-12-18), plus the trap
// classes found by the audit: out-of-range deck / pad indices, Int() of NaN / inf, concurrent array mutation.

@MainActor
@Suite struct CrashproofTests {
    /// Summit-2026-12-18-122448 / 122534 / 122647: heap corruption in VizRenderer.makeNoise (concurrentPerform
    /// workers each mutating one Swift array). Build it many times on all cores; it must match a serial build.
    @Test func noiseVolumeIsRaceFree() {
        let a = VizRenderer.noiseVolume(32)
        #expect(a.count == 32 * 32 * 32)
        for _ in 0..<40 { #expect(VizRenderer.noiseVolume(32) == a) }
        #expect(VizRenderer.noiseVolume(0).isEmpty)
        #expect(Set(a).count > 16, "noise, not a constant")
    }

    /// Summit-2026-12-18-010919: index out of range in VizDemoSource.fill (a look index from a bad time).
    @Test func demoSourceSurvivesBadTimes() {
        for bpm in [126.0, 0, -50, .nan, .infinity] {
            let s = VizDemoSource(bpm: bpm)
            let f = VizFrame(venue: .main)
            for t in [-1e9, -1, 0, 1, 1e12, .nan, .infinity, -.infinity] {
                s.fill(f, at: t)
                s.frozenTime = t
                s.fill(f, at: 0)
                s.frozenTime = nil
            }
        }
    }

    /// Summit-2026-12-18-055206 / 055318 class: a deck or pad index the arrays don't have. Every public deck
    /// entry point must ignore it instead of trapping.
    @Test func badDeckIndicesAreIgnored() {
        let m = PerformModel()
        for d in [-1, 4, 5, 99, Int.min, Int.max] {
            m.togglePlay(d); m.cue(d, down: true); m.sync(d)
            m.setPFL(d, true); m.setKeylock(d, true); m.setPitchRange(d, 8)
            m.setVolume(d, 1); m.setEQ(d, .low, 0.2); m.setFilter(d, 0.7); m.setPitch(d, 0.3)
            m.loop(d, beats: 4); m.hotcue(d, 0); m.clearHotcue(d, 0)
            m.jump(d, to: 10); m.scrub(d, to: 10); m.beatJump(d, 1); m.cycleJump(d)
            m.eject(d); m.refuse(d, "x"); m.setSyncGrid(d, dynamic: true)
            m.load("nope", deck: d)
            #expect(m.syncLeader(of: d) == nil)
            #expect(m.key(of: d).key == nil)
            m.instantDouble(d, from: 0); m.instantDouble(0, from: d)
            PerformStemsModel.shared.deckLoaded(d, path: "/nope", gen: 1)
            PerformStemsModel.shared.prepareDeck(d)
            #expect(PerformStemsModel.shared.attachState(d) == nil)
            #expect(PerformStemsModel.shared.ahead(d) == 0)
        }
        for i in [-1, 8, 99] { m.hotcue(0, i); m.clearHotcue(0, i) }
        for t in [Double.nan, .infinity, -.infinity] { m.jump(0, to: t); m.scrub(0, to: t) }
    }

    /// The remaining-time label is computed every frame from (duration - playhead) / rate: NaN or a huge value
    /// must not trap in Int().
    @Test func timeTextNeverTraps() {
        for v in [Double.nan, .infinity, -.infinity, 1e300, -1e300, 0, 59.9, 3600] {
            _ = PerformTimeText.short(v)
            _ = PerformTimeText.precise(v)
        }
        #expect(PerformTimeText.short(.nan) == "0:00")
        #expect(PerformTimeText.short(65) == "1:05")
    }

    @Test func trapFreeInt() {
        #expect(Double.nan.trapFreeInt(7) == 7)
        #expect(Double.infinity.trapFreeInt() == 4_503_599_627_370_496)
        #expect((-Double.infinity).trapFreeInt() == -4_503_599_627_370_496)
        #expect((3.9 as Double).trapFreeInt() == 3)
        #expect((-3.9 as Double).trapFreeInt() == -3)
        #expect(Float.nan.trapFreeInt() == 0)
        #expect([1, 2, 3][ifIn: 3] == nil)
        #expect([1, 2, 3][ifIn: -1] == nil)
        #expect([1, 2, 3][ifIn: 2] == 3)
    }
}

/// [crashproof] Background analysis is held from the first deck playing until a while after the last one stops.
@MainActor
@Suite struct BackgroundHoldTests {
    @Test func holdsWhilePlayingAndResumesAfterQuiet() async throws {
        let h = PerformBackgroundHold()   // its own hold: decks playing in parallel tests drive the shared one
        var sent: [Bool] = []
        h.onSend = { sent.append($0) }
        h.resumeAfter = 0.2
        defer { h.onSend = nil; h.resumeAfter = 20 }
        h.playbackChanged(anyPlaying: true)
        #expect(sent == [true] && h.held)
        h.playbackChanged(anyPlaying: true)   // a second deck starts: no repeat
        h.playbackChanged(anyPlaying: false)
        h.playbackChanged(anyPlaying: true)   // cueing again within the quiet time: stays held, no thrash
        #expect(sent == [true])
        h.playbackChanged(anyPlaying: false)
        // Poll: on a loaded machine the 0.2 s quiet timer can fire well after 0.5 s.
        for _ in 0..<100 where sent != [true, false] { try await Task.sleep(for: .milliseconds(50)) }
        #expect(sent == [true, false] && !h.held)
    }

    /// [perflib] The same hold holds background stem separation (batch waits; a deck's Prepare stems still runs).
    @Test func holdsBatchStemsWhilePlaying() async throws {
        let h = PerformBackgroundHold()   // its own hold: decks playing in parallel tests drive the shared one
        h.resumeAfter = 0.2
        defer { h.resumeAfter = 20; Stems.setHeld(false) }
        h.playbackChanged(anyPlaying: true)
        #expect(Stems.status()?.held == true)
        h.playbackChanged(anyPlaying: false)
        for _ in 0..<100 where Stems.status()?.held != false { try await Task.sleep(for: .milliseconds(50)) }
        #expect(Stems.status()?.held == false)
    }
}
