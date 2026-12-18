import Foundation
import Testing
import PerformEngine

/// Lighting UI agent: does a Build actually change the rendered fixtures? Real engine (null audio), real
/// venue + a real generated show copied to a temp lighting dir, a real library track playing (read-only).
/// Prints a per-beat strip of the measured rig (mean intensity, whiteness, change between samples, dark
/// fraction) before, during and after each kind of build.
///
/// Opt in: PERFORM_LIGHT_BUILD_TEST=1 (needs ~/summit/data/lighting and the music library).
@Suite(.serialized) struct LightBuildRenderTests {
    static let enabled = ProcessInfo.processInfo.environment["PERFORM_LIGHT_BUILD_TEST"] == "1"
    static let showId = ProcessInfo.processInfo.environment["PERFORM_LIGHT_BUILD_SHOW"] ?? "fd4cb66844494a96"

    struct Meta: Decodable { var bpm: Double; var beat_offset_ms: Double?; var track_path: String }
    struct Doc: Decodable { var meta: Meta }

    /// One measured sample of the whole rig.
    struct Sample {
        var t: Double; var mean: Double; var white: Double; var dark: Double; var change: Double
    }

    static func setUpDir() throws -> URL {
        let src = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("summit/data/lighting")
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lightbuild-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("shows"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("venues"), withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: src.appendingPathComponent("venues/MAIN.json"), to: dir.appendingPathComponent("venues/MAIN.json"))
        try FileManager.default.copyItem(at: src.appendingPathComponent("shows/\(showId).json"), to: dir.appendingPathComponent("shows/\(showId).json"))
        setenv("SUMMIT_LIGHTING_DIR", dir.path, 1)
        return dir
    }

    /// Sample the rig every `step` s for `dur` s.
    static func sample(_ e: Engine, deck: Int = 0, dur: Double, step: Double = 0.02) async throws -> [Sample] {
        var buf = [LightFixture](repeating: LightFixture(), count: 64)
        var prev: [Double] = []
        var out: [Sample] = []
        let t0 = Date()
        while Date().timeIntervalSince(t0) < dur {
            let n = e.lighting.fixtures(into: &buf)
            var vals: [Double] = [], whites: [Double] = [], dark = 0
            for f in buf.prefix(n) {
                let i = Double(f.intensity)
                let mx = Double(max(f.r, f.g, f.b)), mn = Double(min(f.r, f.g, f.b))
                vals.append(i)
                if i > 0.05, mx > 0 { whites.append(mn / mx) }
                if i < 0.05 { dark += 1 }
            }
            let ch = prev.count == vals.count ? zip(prev, vals).map { abs($0 - $1) }.reduce(0, +) / Double(max(1, vals.count)) : 0
            prev = vals
            out.append(Sample(t: e.snapshot().a.position, mean: vals.reduce(0, +) / Double(max(1, n)),
                              white: whites.isEmpty ? 0 : whites.reduce(0, +) / Double(whites.count),
                              dark: Double(dark) / Double(max(1, n)), change: ch))
            try await Task.sleep(for: .seconds(step))
        }
        return out
    }

    /// Per-beat summary: mean intensity, whiteness, mean change per sample (chase/strobe activity), dark share.
    static func strip(_ s: [Sample], bpm: Double, offset: Double, label: String) {
        print("— \(label)")
        let spb = 60 / bpm
        let groups = Dictionary(grouping: s) { Int(floor(($0.t - offset) / spb)) }
        for b in groups.keys.sorted() {
            let g = groups[b]!
            let avg = { (k: KeyPath<Sample, Double>) in g.map { $0[keyPath: k] }.reduce(0, +) / Double(g.count) }
            print(String(format: "beat %4d  t=%6.2f  int %.2f  white %.2f  change %.3f  dark %.2f",
                         b, g[0].t, avg(\.mean), avg(\.white), avg(\.change), avg(\.dark)))
        }
    }

    @Test(.enabled(if: enabled)) func buildsChangeTheRenderedRig() async throws {
        let dir = try Self.setUpDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let doc = try JSONDecoder().decode(Doc.self, from: Data(contentsOf: dir.appendingPathComponent("shows/\(Self.showId).json")))
        let bpm = doc.meta.bpm, off = (doc.meta.beat_offset_ms ?? 0) / 1000
        let sec = { (beat: Double) in off + beat * 60 / bpm }

        let e = try Engine(.null)
        try e.send(.masterVolume(0)); try e.send(.headphoneVolume(0))
        try e.lighting.enable(venue: nil)
        try e.lighting.setOutput(.artNet(target: "127.0.0.1"))   // localhost only
        _ = try await e.load(deck: 0, path: doc.meta.track_path, bpm: bpm)
        #expect(try e.lighting.loadSavedShow(deck: 0, trackId: Self.showId))
        try e.send(.crossfader(0))

        // 1. Generated Build cue (beats 32–64 here): 4 beats before → 4 beats into the drop.
        try e.send(.seek(deck: 0, seconds: sec(24)))
        try e.send(.play(deck: 0))
        try await Task.sleep(for: .milliseconds(150))
        print("deck light:", e.lighting.frame().deckLight(0))
        let s1 = try await Self.sample(e, dur: sec(68) - sec(24))
        Self.strip(s1, bpm: bpm, offset: off, label: "generated build cue 32–64, drop at 64")

        // 2. Live Build button (tap) in a plain verse (beat 144+).
        try e.send(.seek(deck: 0, seconds: sec(148)))
        try await Task.sleep(for: .milliseconds(200))
        let pre = try await Self.sample(e, dur: 4 * 60 / bpm)
        try e.lighting.startBuild()
        try await Task.sleep(for: .milliseconds(100))
        if let st = try? e.lighting.liveStatus() { print("clock after press: deck \(st.clock.deck) beat \(st.clock.beat) bpm \(st.clock.bpm); playing \(e.snapshot().a.isPlaying) pos \(e.snapshot().a.position)") }
        let lf = e.lighting.liveFrame()
        print("live frame after startBuild: building \(lf.building) progress \(String(describing: lf.buildProgress)) beatsLeft \(String(describing: lf.buildBeatsLeft)) beat \(lf.beat) bpm \(lf.bpm)")
        let s2 = try await Self.sample(e, dur: 30 * 60 / bpm)
        Self.strip(pre + s2, bpm: bpm, offset: off, label: "live Build tap at ~beat 152")

        // 3. Build inserted in the timeline editor over a verse (beats 168–184), saved, rebound.
        _ = try e.lighting.openShow(trackId: Self.showId, reload: true)
        try e.lighting.applyEdit(trackId: Self.showId, .insertBuild(start: 168, end: 184), returnShow: false)
        try e.lighting.saveShowEdit(trackId: Self.showId)
        try e.lighting.closeShowEditor(trackId: Self.showId)
        #expect(try e.lighting.loadSavedShow(deck: 0, trackId: Self.showId))
        try e.send(.seek(deck: 0, seconds: sec(164)))
        try await Task.sleep(for: .milliseconds(150))
        let s3 = try await Self.sample(e, dur: sec(190) - sec(164))
        Self.strip(s3, bpm: bpm, offset: off, label: "timeline build 168–184 (+2 beat hit)")
        try e.send(.pause(deck: 0))
    }
}
