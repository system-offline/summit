import Foundation
import Testing
@testable import Summit

@Suite(.serialized)
@MainActor
struct LightingShowStoreTests {
    private static func tempStoreURL() -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-show-store-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("show-palettes.json")
    }

    @Test func seedsDefaultsSupportsCRUDAndPersistsToDisk() throws {
        let url = Self.tempStoreURL()
        defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        let catalog = ["ice_fire", "magenta_cyan", "sodium", "amber_white", "festival"]

        let store = LightingShowStore(storeURL: url, catalogIDs: catalog)
        #expect(store.shows.count >= 3)
        #expect(store.autoCycleEnabled == false)
        #expect(store.activeShow != nil)
        #expect(store.activeSchemeID == store.activeShow?.schemeIDs.first)

        let created = store.createShow(name: "Warehouse", schemeIDs: ["ice_fire", "sodium", "invalid_id"])
        #expect(created.name == "Warehouse")
        #expect(created.schemeIDs == ["ice_fire", "sodium"])

        store.renameShow(created.id, to: "Afterhours")
        #expect(store.show(id: created.id)?.name == "Afterhours")

        store.toggleScheme("festival", in: created.id)
        #expect(store.show(id: created.id)?.schemeIDs == ["ice_fire", "sodium", "festival"])
        store.toggleScheme("sodium", in: created.id)
        #expect(store.show(id: created.id)?.schemeIDs == ["ice_fire", "festival"])

        let copy = try #require(store.duplicateShow(created.id))
        #expect(copy.name == "Afterhours Copy")
        #expect(copy.schemeIDs == ["ice_fire", "festival"])

        store.selectShow(created.id, applyTo: nil)
        store.selectScheme("festival", applyTo: nil)
        store.setAutoCycle(true)

        // Reload from disk and verify exact round-trip.
        store.flushForTests()
        let reloaded = LightingShowStore(storeURL: url, catalogIDs: catalog)
        #expect(reloaded.activeShowID == created.id)
        #expect(reloaded.activeSchemeID == "festival")
        #expect(reloaded.autoCycleEnabled == true)
        #expect(reloaded.show(id: created.id)?.name == "Afterhours")
        #expect(reloaded.show(id: created.id)?.schemeIDs == ["ice_fire", "festival"])

        // Delete down to one show: last remaining show cannot be deleted.
        for sh in reloaded.shows.dropFirst() {
            reloaded.deleteShow(sh.id)
        }
        #expect(reloaded.shows.count == 1)
        let lastID = reloaded.shows[0].id
        reloaded.deleteShow(lastID)
        #expect(reloaded.shows.count == 1)
    }

    @Test func autoCycleRespectsToggleAndWrapsWithinActiveShow() {
        let url = Self.tempStoreURL()
        defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        let store = LightingShowStore(storeURL: url, catalogIDs: ["ice_fire", "magenta_cyan", "sodium"])

        let sh = store.createShow(name: "Two Scheme", schemeIDs: ["ice_fire", "magenta_cyan"])
        store.selectShow(sh.id, applyTo: nil)
        store.selectScheme("ice_fire", applyTo: nil)
        #expect(store.autoCycleEnabled == false)

        // Default manual mode never auto-cycles on lead-deck track changes.
        #expect(store.noteLeadTrackChange("t1", applyTo: nil) == false)
        #expect(store.noteLeadTrackChange("t2", applyTo: nil) == false)
        #expect(store.activeSchemeID == "ice_fire")

        // Enabling Auto-Cycle advances strictly through the active Show's schemes and wraps around.
        store.setAutoCycle(true)
        #expect(store.noteLeadTrackChange("t3", applyTo: nil) == true)
        #expect(store.activeSchemeID == "magenta_cyan")
        #expect(store.noteLeadTrackChange("t3", applyTo: nil) == false)
        #expect(store.activeSchemeID == "magenta_cyan")
        #expect(store.noteLeadTrackChange("t4", applyTo: nil) == true)
        #expect(store.activeSchemeID == "ice_fire")
    }

    @Test func openEditSwitchesModeTabAndSelection() {
        let m = LightModel.shared
        let priorMode = m.mode
        let priorTab = m.editTab
        let priorSel = m.selectedID
        let priorFilter = m.editPlaylistFilter
        defer {
            m.mode = priorMode
            m.editTab = priorTab
            m.selectedID = priorSel
            m.editPlaylistFilter = priorFilter
        }

        m.openEdit(trackID: "track-42", tab: .shows, playlistFilter: "pl:7")
        #expect(m.mode == .edit)
        #expect(m.editTab == .shows)
        #expect(m.selectedID == "track-42")
        #expect(m.editPlaylistFilter == "pl:7")
    }
}
