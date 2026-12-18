import Foundation
import QuartzCore

/// [blocks] Plays back a show sampled offline (perform/lighting/examples/show_frames.rs: the show evaluated on a
/// venue at named moments, nothing sent anywhere) — for snapshots of generated shows (`Summit --viz-show`).
/// Looks are per venue fixture in venue order: `[r, g, b, w, a, uv, intensity]` (0…255 colour, 0…1 level).
final class VizShowSource: LightingFrameSource, @unchecked Sendable {
    struct Frame: Decodable, Sendable { var name: String; var beat: Double; var t_ms: Double; var why: String?; var looks: [[Float]] }
    struct Doc: Decodable, Sendable { var track: String?; var title: String?; var bpm: Double?; var venue: String?; var fixtures: [UInt32]; var frames: [Frame] }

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

    init(venue: VizVenue, doc: Doc) {
        self.venue = venue
        self.doc = doc
        map = venue.fixtures.map { f in doc.fixtures.firstIndex(of: f.id) }
    }

    static func load(_ path: String, venue: VizVenue) throws -> VizShowSource {
        VizShowSource(venue: venue, doc: try JSONDecoder().decode(Doc.self, from: Data(contentsOf: URL(fileURLWithPath: path))))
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
        }
    }
}

private extension Array {
    subscript(safeIndex i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
