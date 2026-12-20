import Foundation
@testable import Summit
import Testing

/// [guide] The Effects Guide's data (perform/lighting/guide/effects.json) loads in the app, and the links the
/// Generate sheet, the Ideas chips and the timeline use land on an entry.
@Suite struct EffectsGuideTests {
    @Test func loadsAndLinksResolve() throws {
        let g = try #require(EGSource.load(bundle: Bundle(for: Marker.self)))
        #expect(g.entries.count > 60)
        #expect(!g.sections.isEmpty)
        // every entry sits in a section; the sheet's links exist
        let sections = Set(g.sections.map(\.id))
        #expect(g.entries.allSatisfy { sections.contains($0.section) })
        for id in ["settings.setting.motion", "pixels.setting.pixel_fx", "colour.scheme.auto", "settings.setting.ideas"] {
            #expect(g.entries.contains { $0.id == id }, "\(id)")
        }
        // timeline: motif ids and block lanes
        #expect(g.entry(motif: "chase/linear")?.code.key == "chase")
        #expect(g.entry(block: "motion_comet")?.code.key == "comet")
        #expect(g.entry(block: "freeze")?.code.kind == "idea")
        #expect(g.entry(block: "pixel_waterfall") != nil)
        #expect(g.entry(block: "accent_punct") != nil)
        // filtering
        let chase = try #require(g.entry(kind: "motif_family", key: "chase"))
        #expect(chase.matches("chase"))
        #expect(!chase.matches("zzzz-no-such-word"))
    }

    private final class Marker {}
}
