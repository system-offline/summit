import Foundation
import QuartzCore

/// [blocks] Plays back a show sampled offline (perform/lighting/examples/show_frames.rs: the show evaluated on a
/// venue at named moments, nothing sent anywhere) — for snapshots of generated shows (`Summit --viz-show`).
/// Looks are per venue fixture in venue order: `[r, g, b, w, a, uv, intensity]` (0…255 colour, 0…1 level).
final class VizShowSource: LightingFrameSource, @unchecked Sendable {
    /// [spatial] `cells`: per-cell `[r, g, b, intensity]` (`max(1, cells)` per fixture, doc order), as the live
    /// renderer publishes them (examples/live_frames.rs); empty = no pixel fixtures.
    struct Frame: Decodable, Sendable { var name: String; var beat: Double; var t_ms: Double; var why: String?; var looks: [[Float]]; var cells: [[Float]]? }
    struct Doc: Decodable, Sendable { var track: String?; var title: String?; var bpm: Double?; var venue: String?; var fixtures: [UInt32]; var cells: [Int]?; var frames: [Frame] }

    let venue: VizVenue
    let venueRevision = 1
    let doc: Doc
    private let lock = NSLock()
    private var _index = 0
    /// Index into `doc.frames` (fixtures matched by id, so a venue file edited since still lines up).
    var index: Int {
        get { lock.lock(); defer { lock.unlock() }; return _index }
        set { lock.lock(); _index = max(0, min(doc.frames.count - 1, newValue)); lock.unlock() }
    }
    private let map: [Int?]
    /// [spatial] first cell of each doc fixture in `Frame.cells`
    private let docCellStart: [Int]

    init(venue: VizVenue, doc: Doc) {
        self.venue = venue
        self.doc = doc
        map = venue.fixtures.map { f in doc.fixtures.firstIndex(of: f.id) }
        var s = 0
        docCellStart = (doc.cells ?? doc.fixtures.map { _ in 1 }).map { c in defer { s += max(1, c) }; return s }
    }

    static func load(_ path: String, venue: VizVenue) throws -> VizShowSource {
        VizShowSource(venue: venue, doc: try JSONDecoder().decode(Doc.self, from: Data(contentsOf: URL(fileURLWithPath: path))))
    }

    /// [spatial] On the venue the frames were rendered on (`doc.venue`, read-only), else MAIN.
    static func load(_ path: String) throws -> VizShowSource {
        let doc = try JSONDecoder().decode(Doc.self, from: Data(contentsOf: URL(fileURLWithPath: path)))
        return VizShowSource(venue: doc.venue.flatMap { VizVenue.load(named: $0) } ?? .main, doc: doc)
    }

    func fill(_ frame: VizFrame, at t: CFTimeInterval) {
        frame.time = t
        frame.reset()
        guard let f = doc.frames[safeIndex: index] else { return }
        for i in frame.states.indices {
            guard let j = map[safeIndex: i] ?? nil, let l = f.looks[safeIndex: j], l.count >= 7 else { continue }
            var s = VizFixtureState()
            s.color = SIMD3(l[0], l[1], l[2]) / 255
            s.white = l[3] / 255
            s.amber = l[4] / 255
            s.uv = l[5] / 255
            s.intensity = l[6]
            frame.states[i] = s
            // [spatial] per-cell colours (pixel bars), relative to the fixture intensity as VizEngineSource does
            let n = venue.fixtures[i].cellCount
            guard n > 1, let cl = f.cells, let dc = doc.cells?[safeIndex: j], dc == n else { continue }
            let src = docCellStart[j], dst = frame.cellStart[i]
            for k in 0..<n {
                guard let c = cl[safeIndex: src + k], c.count >= 4 else { continue }
                frame.cells[dst + k] = SIMD4(c[0] / 255, c[1] / 255, c[2] / 255, max(1e-6, s.intensity > 0 ? min(1, c[3] / s.intensity) : 0))
            }
        }
    }
}

private extension Array {
    subscript(safeIndex i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
