// [tagui] The app's TagStore on a real core database (temp copy): batch add / remove, partial states, one undo step
// per batch (undo and redo), rejected stays rejected, filters (any / all / exclude / BPM range with half-double),
// groups, "More like this" and tag management with undo.
import Foundation
import SQLite3
import SummitKit
import Testing
@testable import SummitCoreKit

@MainActor private func started() async throws -> (URL, CoreModel, APIClient, TagStore, UndoManager) {
    let (dir, core, api) = try setup()
    core.analysisEnabled = false
    await core.start(api: api)
    let s = TagStore(api: api)
    let um = UndoManager()
    um.groupsByEvent = false
    s.undoManager = um
    await s.load()
    return (dir, core, api, s, um)
}

/// Read the core database directly (read-only) for what the store wrote.
private func dbStatus(_ dir: URL, uid: String, tag: Int) -> String? {
    var db: OpaquePointer?
    sqlite3_open_v2(dir.appendingPathComponent("summit-core.db").path, &db, SQLITE_OPEN_READONLY, nil)
    defer { sqlite3_close(db) }
    var st: OpaquePointer?
    sqlite3_prepare_v2(db, "SELECT x.status || '/' || x.source FROM track_tags x JOIN tracks k ON k.id = x.track_id WHERE k.uid = ? AND x.tag_id = ?", -1, &st, nil)
    defer { sqlite3_finalize(st) }
    sqlite3_bind_text(st, 1, uid, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
    sqlite3_bind_int(st, 2, Int32(tag))
    guard sqlite3_step(st) == SQLITE_ROW, let c = sqlite3_column_text(st, 0) else { return nil }
    return String(cString: c)
}

@Suite(.serialized) @MainActor struct TagStoreTests {
    @Test func batchAddRemoveUndoRedo() async throws {
        let (dir, core, _, s, um) = try await started()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        #expect(!s.categories.isEmpty, "a fresh database gets the default categories")
        let feel = try #require(s.category(named: "Feel"))
        let rolling = try #require(await s.create(name: "Rolling", category: feel.id))
        #expect(await s.create(name: "rolling", category: feel.id) == rolling, "same name: the same tag")

        // Batch add to 3 tracks, one already has it.
        um.beginUndoGrouping(); #expect(s.add(rolling, to: ["t0"]) == 1); um.endUndoGrouping()
        await s.settle()
        um.removeAllActions()
        um.beginUndoGrouping()
        let n = s.add(rolling, to: ["t0", "t1", "t2"])
        um.endUndoGrouping()
        #expect(n == 2)
        // Instant: the local state changed before the write finished.
        #expect(s.coverage(["t0", "t1", "t2", "t3"])[rolling] == 3, "3 of 4")
        #expect(s.count(of: rolling) == 3)
        await s.settle()
        #expect(dbStatus(dir, uid: "t1", tag: rolling) == "confirmed/user")
        #expect(um.canUndo)

        // One undo removes the whole batch (t0 keeps it: it had it before).
        um.undo(); await s.settle()
        #expect(s.coverage(["t0", "t1", "t2"])[rolling] == 1)
        #expect(dbStatus(dir, uid: "t1", tag: rolling) == nil)
        #expect(dbStatus(dir, uid: "t0", tag: rolling) == "confirmed/user")
        // Redo puts it back.
        #expect(um.canRedo)
        um.redo(); await s.settle()
        #expect(s.coverage(["t0", "t1", "t2"])[rolling] == 3)
        #expect(dbStatus(dir, uid: "t2", tag: rolling) == "confirmed/user")

        // Remove from a partial selection: only the ones that had it change; no row for t3.
        um.beginUndoGrouping()
        #expect(s.remove(rolling, from: ["t2", "t3"]) == 1)
        um.endUndoGrouping()
        await s.settle()
        #expect(dbStatus(dir, uid: "t2", tag: rolling) == "rejected/user")
        #expect(dbStatus(dir, uid: "t3", tag: rolling) == nil)
        // Nothing to do: no undo step.
        um.removeAllActions()
        #expect(s.remove(rolling, from: ["t3"]) == 0)
        #expect(!um.canUndo)

        // A reload agrees with the local state.
        let before = s.confirmed
        await s.load()
        #expect(s.confirmed == before)
    }

    /// [tagpanel] The tag panel's checkboxes: all / some / none across a selection; a click on mixed or empty adds to
    /// all, on checked removes from all; each click one undo step.
    @Test func panelTriStateToggle() async throws {
        #expect(TagCheck(0, of: 3) == .off && TagCheck(2, of: 3) == .mixed && TagCheck(3, of: 3) == .on && TagCheck(1, of: 1) == .on)
        #expect(TagCheck(0, of: 0) == .off && TagCheck.mixed.clickAdds && TagCheck.off.clickAdds && !TagCheck.on.clickAdds)
        let (dir, core, _, s, um) = try await started()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        let feel = try #require(s.category(named: "Feel"))
        let tag = try #require(await s.create(name: "Rolling", category: feel.id))
        let sel = ["t0", "t1", "t2"]
        um.beginUndoGrouping(); s.add(tag, to: ["t0"]); um.endUndoGrouping()
        await s.settle()
        um.removeAllActions()
        #expect(s.checks(sel)[tag] == .mixed)
        #expect(s.checks(["t0"])[tag] == .on)
        #expect(s.checks(["t1"])[tag] == nil, "none: no entry (off)")
        // Mixed → all.
        um.beginUndoGrouping(); #expect(s.toggle(tag, for: sel) == 2); um.endUndoGrouping()
        #expect(s.checks(sel)[tag] == .on, "instant, before the write")
        await s.settle()
        #expect(dbStatus(dir, uid: "t2", tag: tag) == "confirmed/user")
        // Checked → none.
        um.beginUndoGrouping(); #expect(s.toggle(tag, for: sel) == 3); um.endUndoGrouping()
        #expect(s.checks(sel)[tag] == nil)
        await s.settle()
        // One undo each: back to all, then back to mixed.
        um.undo(); await s.settle()
        #expect(s.checks(sel)[tag] == .on)
        um.undo(); await s.settle()
        #expect(s.checks(sel)[tag] == .mixed)
        #expect(dbStatus(dir, uid: "t1", tag: tag) == nil)
        // A big selection is one batch: one undo step.
        let many = (0..<100).map { "t\($0)" }
        um.removeAllActions()
        um.beginUndoGrouping(); s.toggle(tag, for: many); um.endUndoGrouping()
        #expect(s.checks(many)[tag] == .on || s.checks(many)[tag] == .mixed)
        await s.settle()
        um.undo(); await s.settle()
        #expect(s.checks(sel)[tag] == .mixed)
        #expect(!um.canUndo)
        // A tag in a new category (made by name).
        let fresh = try #require(await s.create(name: "Glassy", categoryName: "Texture"))
        #expect(s.category(named: "Texture") != nil && s.tag(fresh)?.name == "Glassy")
    }

    @Test func rejectedStaysRejected() async throws {
        let (dir, core, api, s, um) = try await started()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        let beat = try #require(s.tags.first { $0.name == "four-on-the-floor" })
        // An imported tag (e.g. a rekordbox My Tag) on t1.
        _ = try await api.post("/api/tags/restore", ["rows": [["uid": "t1", "tag": .number(Double(beat.id)),
                                                               "row": ["status": "confirmed", "source": "imported", "updated_at": 0]]]]) as Int
        await s.load()
        #expect(s.has("t1", beat.id))
        um.beginUndoGrouping(); s.remove(beat.id, from: ["t1"]); um.endUndoGrouping()
        await s.settle()
        #expect(dbStatus(dir, uid: "t1", tag: beat.id) == "rejected/user")
        await s.load()
        #expect(!s.has("t1", beat.id), "a removed tag doesn't come back on reload")
        // Undo restores the imported row exactly.
        um.undo(); await s.settle()
        #expect(dbStatus(dir, uid: "t1", tag: beat.id) == "confirmed/imported")
    }

    @Test func filtersGroupsAndSimilar() async throws {
        let s = TagStore(api: APIClient())
        s.setForTesting(categories: [TagCategory(id: 1, name: "Beat", position: 0), TagCategory(id: 2, name: "Sound", position: 1),
                                     TagCategory(id: 3, name: "Era", position: 2, exclusive: true)],
                        tags: [TagInfo(id: 10, category: 1, name: "Driving", position: 0), TagInfo(id: 11, category: 1, name: "Bouncing", position: 1),
                               TagInfo(id: 20, category: 2, name: "Tight"), TagInfo(id: 21, category: 2, name: "Spaced"),
                               TagInfo(id: 30, category: 3, name: "90s")],
                        confirmed: ["a": [10, 20], "b": [10, 21], "c": [11, 21], "d": [30], "e": [10, 20, 30]])
        func tr(_ id: String, _ bpm: Int?) -> Track { Track(id: id, artist: "", title: id, bpm: bpm) }
        let all = [tr("a", 128), tr("b", 64), tr("c", 140), tr("d", 120), tr("e", 126)]
        func ids(_ f: TrackFilter) -> [String] { s.filter(all, f).map(\.id) }
        #expect(ids(TrackFilter(include: [10, 11])) == ["a", "b", "c", "e"], "any")
        #expect(ids(TrackFilter(include: [10, 20], mode: .all)) == ["a", "e"], "all")
        #expect(ids(TrackFilter(include: [10], exclude: [30])) == ["a", "b"], "exclude")
        #expect(ids(TrackFilter(bpm: BPMRange.around(126, 4))) == ["a", "e"])
        #expect(ids(TrackFilter(bpm: BPMRange.around(126, 4, halfDouble: true))) == ["a", "b", "e"], "64 matches at double time")
        #expect(ids(TrackFilter(include: [10], bpm: BPMRange(min: 120, max: 130))) == ["a", "e"], "tags and BPM combine")
        #expect(!TrackFilter().isActive && TrackFilter(bpm: .around(120)).count == 1)
        // Groups by a category's tags, untagged last.
        let g = s.groups(all, in: 1)
        #expect(g.first?.group.key == "Driving" && g.first?.count == 3)
        #expect(g.last?.group.key == "—")
        #expect(s.groupSort(all, in: 1).map(\.id) == ["a", "b", "e", "c", "d"])
        #expect(ids(TrackFilter(group: "Bouncing", groupCategory: 1)) == ["c"])
        // More like this: shared tags (Era ignored).
        #expect(s.similar(to: "a", in: all).map(\.id) == ["e", "b"])
        #expect(s.similar(to: "d", in: all).isEmpty, "only an Era tag: nothing to go on")
        // Exclusive categories replace locally too.
        s.setForTesting(categories: [TagCategory(id: 3, name: "Era", exclusive: true)],
                        tags: [TagInfo(id: 30, category: 3, name: "90s"), TagInfo(id: 31, category: 3, name: "2000s")],
                        confirmed: ["d": [30]])
        s.add(31, to: ["d"])
        #expect(s.confirmed["d"] == [31])
    }

    @Test func manageWithUndo() async throws {
        let (dir, core, _, s, um) = try await started()
        defer { core.stop(); try? FileManager.default.removeItem(at: dir) }
        let feel = try #require(s.category(named: "Feel"))
        let beatCat = try #require(s.category(named: "Beat"))
        let a = try #require(await s.create(name: "Pressing", category: feel.id))
        let b = try #require(await s.create(name: "Pressing hard", category: feel.id))
        um.beginUndoGrouping(); s.add(a, to: ["t0", "t1"]); um.endUndoGrouping()
        um.beginUndoGrouping(); s.add(b, to: ["t1", "t2"]); um.endUndoGrouping()
        await s.settle()
        // Rename + undo.
        #expect(await s.update(a, name: "Driving"))
        #expect(s.tag(a)?.name == "Driving")
        um.undo(); await s.settle()
        #expect(s.tag(a)?.name == "Pressing")
        um.redo(); await s.settle()
        #expect(s.tag(a)?.name == "Driving", "redo renames again")
        um.undo(); await s.settle()
        // Move to another category.
        #expect(await s.update(b, category: beatCat.id))
        #expect(s.tag(b)?.category == beatCat.id)
        // Merge b into a, then undo.
        #expect(await s.merge(b, into: a))
        #expect(s.tag(b) == nil)
        #expect(s.coverage(["t0", "t1", "t2"])[a] == 3)
        um.undo(); await s.settle()
        #expect(s.tag(b) != nil)
        #expect(s.coverage(["t0", "t1", "t2"])[a] == 2)
        um.redo(); await s.settle()
        #expect(s.tag(b) == nil, "redo merges again")
        um.undo(); await s.settle()
        #expect(s.tag(b) != nil)
        // Delete, then undo: same id, same tracks.
        #expect(await s.delete(a))
        #expect(s.tag(a) == nil && s.coverage(["t0", "t1"])[a] == nil)
        um.undo(); await s.settle()
        #expect(s.tag(a)?.name == "Pressing")
        #expect(s.coverage(["t0", "t1"])[a] == 2)
        // Renaming onto an existing name in the same category is refused (merge instead).
        _ = await s.create(name: "Laidback", category: feel.id)
        var err: Error?
        s.onError = { err = $0 }
        #expect(await s.update(a, name: "laidback") == false)
        #expect(err != nil)
    }
}
