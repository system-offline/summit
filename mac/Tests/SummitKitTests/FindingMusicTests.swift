import Foundation
import Testing
@testable import SummitKit

/// [swlib] Forgiving search, Set check / bridge songs, and undo / failure cases of likes, tags and playlists.
private func T(_ i: Int, _ title: String, _ artist: String, _ bpm: Int? = 128) -> Track {
    Track(id: "t\(i)", artist: artist, title: title, bpm: bpm, key: "8A", index: i)
}

@Suite @MainActor struct ForgivingSearchTests {
    let lib: LibraryStore = {
        let l = LibraryStore(api: mockAPI("fs"))
        l.apply(LibraryPayload(tracks: [T(0, "Don\u{2019}t Stop", "Beyoncé"), T(1, "99 Problems", "Jay-Z"), T(2, "Paper Planes", "M.I.A."),
                                        T(3, "Strobe", "deadmau5"), T(4, "Dont Look", "Jay Z Tribute"), T(5, "Innerbloom", "RÜFÜS DU SOL")]))
        return l
    }()
    @Test func punctuationDoesNotMatter() {
        #expect(lib.filter("dont") == [0, 4])
        #expect(lib.filter("don't") == [0, 4])
        #expect(lib.filter("don\u{2019}t stop") == [0])
        #expect(lib.filter("jayz") == [1])
        #expect(lib.filter("jay z") == [1, 4])
        #expect(lib.filter("jay-z") == [1, 4])
        #expect(lib.filter("mia") == [2])
        #expect(lib.filter("8a 128").count == 6)
        #expect(lib.songs("jayz") == [1])
    }
    @Test func closestSpelling() {
        let s = lib.snapshot
        #expect(s.closest("beyonse") == "beyonce")
        #expect(s.closest("deadmaus") == "deadmau5")
        #expect(s.closest("inerbloom") == "innerbloom")
        #expect(s.closest("storbe") == "strobe", "two letters swapped")
        #expect(s.closest("rufus inerbl") == "rufus innerbloom")
        #expect(s.closest("strobe") == nil, "spelled right")
        #expect(s.closest("zzzqqq") == nil)
        #expect(s.closest("1234") == nil, "numbers aren't words")
        #expect(s.closest("") == nil && s.closest("--") == nil)
    }
    @Test func tempoRangesAndKeys() {
        let l = LibraryStore(api: mockAPI("facts"))
        var t = [T(0, "A", "x", 123), T(1, "B", "x", 124), T(2, "C", "y", 128), T(3, "D 124-128", "y", 90), T(4, "E", "y", nil), T(5, "8a street", "z", 126)]
        t[1].key = "9B"; t[2].key = "9b"; t[4].key = nil
        l.apply(LibraryPayload(tracks: t))
        #expect(l.filter("124-128") == [1, 2, 5])
        #expect(l.filter("124-") == [1, 3], "half a range is text")
        #expect(l.filter("124\u{2013}128 y") == [2], "a long dash, with a word")
        #expect(l.filter("9B") == [1, 2] && l.filter("124-128 9b") == [1, 2])
        #expect(l.filter("8a") == [0, 3, 5])
        #expect(l.filter("200-210").isEmpty, "no such tempo and no such text")
        #expect(l.filter("128-124") == [3] && !LibraryStore.hasFacts("99-problems 13a 0a") && LibraryStore.hasFacts("x 8A"))
        #expect(l.filter("124-128", in: [5, 2, 0]) == [5, 2], "keeps the list's order")
    }
    /// 100,000 tracks: a filter, and a misspelt one (off the main thread in the app).
    @Test func hundredThousand() {
        let syl = ["ka", "lo", "mi", "ren", "tos", "vel", "dra", "sun", "bei", "nox", "fal", "ori"]
        func word(_ n: Int) -> String { var n = n, s = ""; for _ in 0..<4 { s += syl[n % 12]; n /= 12 }; return s }
        let tracks = (0..<100_000).map { T($0, "\(word($0)) Don't \(word($0 &* 7919 % 20_736))", word($0 / 9), 100 + $0 % 60) }
        let clock = ContinuousClock()
        let l = LibraryStore(api: mockAPI("fs100k"))
        let build = clock.measure { l.apply(LibraryPayload(tracks: tracks)) }
        let s = l.snapshot
        let plain = clock.measure { _ = s.filter("kalo dont") }
        var fix: String?
        let near = clock.measure { fix = s.closest("kalomirne") }
        print("swlib 100k: index \(build), filter \(plain), closest spelling \(near), words \(s.spelling.words.count)")
        #expect(fix != nil)
        #if !DEBUG
        #expect(plain < .milliseconds(120)); #expect(near < .milliseconds(120)); #expect(build < .seconds(6))
        #endif
    }
}

@Suite @MainActor struct SetCheckTests {
    @Test func stepsAndRepeats() throws {
        let t = [T(0, "A", "X", 128), T(1, "B", "Y", 64), T(2, "C", "X ft. Z", 140), T(3, "D", "Z", 141), T(4, "a", "x", 141), T(5, "E", "Q", nil)]
        let items = SetCheck.items(t)
        #expect(items.count == 4)
        #expect(items[0].row == 2)
        guard case .tempo(let p) = items[0].note else { Issue.record("no tempo step"); return }
        #expect(abs(p - 9.375) < 0.001, "64 → 140 is 128 → 140")
        #expect(items[1] == .init(row: 2, note: .artist("X", 2)))
        #expect(items[2] == .init(row: 3, note: .artist("Z", 1)))
        #expect(items[3] == .init(row: 4, note: .song(0)), "the same song, not also the same artist")
        #expect(SetCheck.items([]).isEmpty && SetCheck.step(nil, 120) == nil && SetCheck.step(0, 120) == nil)
        // Up to 8 % is no jump, 16 hides the 9 % one; each kind can be off (the same song twice always shows).
        #expect(SetCheck.items([T(0, "A", "X", 100), T(1, "B", "Y", 108)]).isEmpty && SetCheck.items([T(0, "A", "X", 100), T(1, "B", "Y", 109)]).count == 1)
        #expect(SetCheck.items(t, .init(limit: 16)).count == 3)
        #expect(SetCheck.items(t, .init(tempo: false)).count == 3)
        #expect(SetCheck.items(t, .init(artists: false)).map(\.row) == [2, 4])
        #expect(SetCheck.items(t, .init(tempo: false, artists: false)).map(\.row) == [4])
    }
    /// Three or more in a row are one line at the first of them; two stay "twice in a row"; a gap starts over.
    @Test func songsInARowByOneArtistAreOneLine() {
        func check(_ a: [String]) -> [SetCheck.Item] { SetCheck.items(a.enumerated().map { T($0, "Song \($0)", $1) }) }
        #expect(check(["A", "X", "X & B", "C ft. X", "D"]) == [.init(row: 1, note: .run("X", 3))])
        #expect(check(["X", "X"]) == [.init(row: 1, note: .artist("X", 1))])
        #expect(check(["X", "X", "X", "X", "D", "X"]) == [.init(row: 0, note: .run("X", 4)), .init(row: 5, note: .artist("X", 2))])
#expect(check(["B & X", "B & X", "X", "X"]) == [.init(row: 0, note: .run("X", 4))], "whoever is in all of them")
        #expect(check(["X", "X", "X & Y", "Y", "Y"]) == [.init(row: 0, note: .run("X", 3)), .init(row: 2, note: .run("Y", 3))])
        #expect(check(["X", "X", "Y", "Y", "Y"]) == [.init(row: 1, note: .artist("X", 1)), .init(row: 2, note: .run("Y", 3))])
        // A tempo jump inside a run keeps its own line, in row order.
        let t = [T(0, "a", "X", 100), T(1, "b", "X", 100), T(2, "c", "X", 120)]
        #expect(SetCheck.items(t).map(\.row) == [0, 2] && SetCheck.items(t)[0].note == .run("X", 3))
    }
    @Test func bridgesLieBetweenAndSoundLikeBoth() {
        let lib = [T(0, "A", "a", 120), T(1, "B", "b", 134), T(2, "Mid both", "c", 127), T(3, "Mid one", "d", 126), T(4, "Too fast", "e", 160),
                   T(5, "In the playlist", "f", 127), T(6, "No tempo", "g", nil), T(7, "mid BOTH", "C", 127), T(8, "Near A only", "h", 118)]
        let r = SetCheck.bridges(from: lib[0], to: lib[1], nearA: [3, 2, 5, 7, 6, 8, 1], nearB: [2, 4, 5, 7, 0], tracks: lib, exclude: ["t0", "t1", "t5"])
        #expect(r.map(\.track.id) == ["t2", "t3"], "best for both first; no duplicate song, none outside the two tempos")
        // Can't be halved within 8 %: songs that make it clearly smaller still count.
        let far = [T(0, "A", "a", 90), T(1, "B", "b", 115), T(2, "M", "c", 102), T(3, "N", "d", 92)]
        #expect(SetCheck.bridges(from: far[0], to: far[1], nearA: [2, 3], nearB: [2, 3], tracks: far, exclude: []).map(\.track.id) == ["t2"])
    }
    /// 143 → 90 is 143 → 180: every tempo offered is in that count and between them (76 counts as 152).
    @Test func bridgesCountLikeTheTwoSongs() {
        let t = [T(0, "A", "a", 143), T(1, "B", "b", 90), T(2, "C", "c", 161), T(3, "D", "d", 80), T(4, "E", "e", 120), T(5, "F", "f", 100), T(6, "G", "g", 185)]
        let r = SetCheck.bridges(from: t[0], to: t[1], nearA: [2, 3, 4, 5, 6], nearB: [2, 3, 4, 5, 6], tracks: t, exclude: [])
        #expect(r.map(\.bpm) == [161, 160] && r.map(\.track.id) == ["t2", "t3"])
        #expect(r.allSatisfy { (143...180).contains($0.bpm) })
        #expect(SetCheck.counted(85, after: 134) == 170 && SetCheck.counted(170, after: 86) == 85 && SetCheck.counted(130, after: 128) == 130)
    }
}

@Suite(.serialized) @MainActor struct LibraryUndoTests {
    @Test func undoOfAnUnlikeGoesBackToItsPlace() async throws {
        MockProtocol.set("likeplace.test") { r in
            let liked = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data()))?["liked"]
            return (200, Data((liked == .bool(false) ? #"{"id":"t1","liked":false,"at":1700}"# : #"{"id":"t1","liked":true}"#).utf8))
        }
        let lib = LibraryStore(api: mockAPI("likeplace"))
        var p = LibraryPayload(tracks: (0..<3).map { i in var t = T(i, "s\(i)", "a"); t.liked = true; return t })
        p.liked = ["t0", "t1", "t2"]
        lib.apply(p)
        let um = UndoManager(); um.groupsByEvent = false; lib.undoManager = um
        lib.setLiked("t1", false)
        #expect(lib.liked == ["t0", "t2"])
        um.undo()
        #expect(lib.liked == ["t0", "t1", "t2"])
        for _ in 0..<200 where MockProtocol.requests("likeplace.test").count < 2 { try await Task.sleep(for: .milliseconds(10)) }
        let last = try JSONDecoder().decode(JSONValue.self, from: MockProtocol.requests("likeplace.test").last?.httpBody ?? Data())
        #expect(last["at"]?.int == 1700, "the core gets the old time back, so the place survives a restart")
    }

    private func tags(_ host: String, _ h: @escaping (URLRequest) -> (Int, Data)) -> TagStore {
        MockProtocol.set("\(host).test", h)
        let s = TagStore(api: mockAPI(host))
        s.setForTesting(categories: [TagCategory(id: 1, name: "Beat")], tags: [TagInfo(id: 5, category: 1, name: "Driving"), TagInfo(id: 6, category: 1, name: "Loose")],
                        confirmed: ["a": [6]])
        return s
    }
    @Test func aRefusedTagWriteIsTakenBack() async throws {
        let s = tags("tagfail") { _ in (500, Data(#"{"detail":"disk full"}"#.utf8)) }
        var errors = 0
        s.onError = { _ in errors += 1 }
        #expect(s.add(5, to: ["a", "b"]) == 2)
        #expect(s.count(of: 5) == 2)
        for _ in 0..<200 where s.count(of: 5) != 0 { try await Task.sleep(for: .milliseconds(10)) }
        #expect(errors == 1)
        #expect(s.confirmed == ["a": [6]] && s.count(of: 5) == 0 && s.count(of: 6) == 1)
    }
    @Test func aQuickAddAndRemoveNeverFlashesBack() async throws {
        let s = tags("tagflash") { r in
            let b = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data())) ?? [:]
            let adding = !(b["add"]?.array ?? []).isEmpty
            Thread.sleep(forTimeInterval: 0.05)
            let row = #"{"status":"\#(adding ? "confirmed" : "rejected")","source":"user","updated_at":1}"#
            return (200, Data(#"{"before":[],"after":[{"uid":"b","tag":5,"row":\#(row)}],"changed":1}"#.utf8))
        }
        var seen: [Bool] = []
        s.onChange = [{ [weak s] in seen.append(s?.has("b", 5) == true) }]
        s.add(5, to: ["b"]); s.remove(5, from: ["b"])
        await s.settle()
        try await Task.sleep(for: .milliseconds(50))
        #expect(seen == [true, false], "one change per click, nothing from the answers: \(seen)")
        // One tag = one revision (filtered lists compute once).
        let r = s.revision
        s.add(5, to: ["b"]); await s.settle(); try await Task.sleep(for: .milliseconds(50))
        #expect(s.revision == r + 1)
        #expect(s.count(of: 5) == 1)
    }

    /// One tag on one track with 100,000 tagged tracks: no recount of the whole library on the main thread.
    @Test func taggingCostDoesNotGrowWithTheLibrary() {
        let s = tags("tagcost") { _ in (200, Data(#"{"before":[],"after":[],"changed":1}"#.utf8)) }
        var confirmed: [String: Set<Int>] = [:]
        for i in 0..<100_000 { confirmed["t\(i)"] = i % 2 == 0 ? [5] : [5, 6] }
        s.setForTesting(categories: s.categories, tags: s.tags, confirmed: confirmed)
        let clock = ContinuousClock()
        var worst = Duration.zero
        for i in 0..<20 { worst = max(worst, clock.measure { s.add(6, to: ["t\(i * 2)"]) }) }
        let recount = clock.measure { var n: [Int: Int] = [:]; for (_, x) in confirmed { for t in x { n[t, default: 0] += 1 } }; #expect(n[5] == 100_000) }
        print("swlib tag one of 100k: worst \(worst); the recount it did before: \(recount), twice per tag")
        #expect(s.count(of: 6) == 50_020)
        #if !DEBUG
        #expect(worst < .milliseconds(4))
        #endif
    }

    @Test func undoKeepsWorkingPastADelete() async throws {
        nonisolated(unsafe) var id = 76
        MockProtocol.set("undopast.test") { r in
            if r.httpMethod == "POST" { id += 1; return (200, Data(#"{"id":\#(id),"version":1}"#.utf8)) }
            if r.httpMethod == "PUT" {
                let b = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data())) ?? [:]
                let p = Playlist(id: Int(r.url!.lastPathComponent) ?? 0, name: b["name"]?.string ?? "Gig", ids: b["ids"]?.array?.compactMap(\.string) ?? ["a", "b", "c"], version: 9)
                return (200, try! JSONEncoder().encode(p))
            }
            return (200, Data(#"{"ok":true}"#.utf8))
        }
        let s = PlaylistStore(api: mockAPI("undopast"))
        let um = UndoManager(); um.groupsByEvent = false; s.undoManager = um
        s.apply(LibraryPayload(tracks: [], playlists: [Playlist(id: 1, name: "Gig", ids: ["a", "b"], version: 3)], folders: []))
        s.add(["c"], to: 1)
        await s.settle()
        s.delete(1)
        um.undo()
        await s.settle()
        #expect(s.playlist(77)?.ids == ["a", "b", "c"])
        #expect(s.live(1) == 77, "a route naming the old id finds it")
        um.undo()   // the add, made while it was playlist 1
        #expect(s.playlist(77)?.ids == ["a", "b"])
        await s.settle()
    }

    /// Playlists as the core keeps them: a new id per create, one version per edit, `data` stored as sent.
    final class FakeCore: @unchecked Sendable {
        var lists: [Int: Playlist] = [:], next = 77, delay = 0.0
        func answer(_ r: URLRequest) -> (Int, Data) {
            if delay > 0 { Thread.sleep(forTimeInterval: delay) }
            let b = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data())) ?? [:]
            if r.httpMethod == "POST" {
                let id = next; next += 1
                lists[id] = Playlist(id: id, name: b["name"]?.string ?? "", data: b["data"]?.object == nil ? nil : b["data"], ids: b["ids"]?.array?.compactMap(\.string) ?? [], version: 1)
                return (200, Data(#"{"id":\#(id),"version":1}"#.utf8))
            }
            let id = Int(r.url!.lastPathComponent) ?? 0
            guard var p = lists[id] else { return (404, Data(#"{"detail":"no such playlist"}"#.utf8)) }
            if r.httpMethod == "DELETE" { lists[id] = nil; return (200, Data(#"{"ok":true}"#.utf8)) }
            if let n = b["name"]?.string { p.name = n }
            if let i = b["ids"]?.array { p.ids = i.compactMap(\.string) }
            if b["data"]?.object != nil { p.data = b["data"] }
            p.version += 1
            lists[id] = p
            return (200, try! JSONEncoder().encode(p))
        }
    }
    private func store(_ host: String, _ p: Playlist, delay: Double = 0) -> (PlaylistStore, UndoManager, FakeCore) {
        let core = FakeCore(); core.lists[p.id] = p; core.delay = delay
        MockProtocol.set("\(host).test") { core.answer($0) }
        let s = PlaylistStore(api: mockAPI(host))
        let um = UndoManager(); um.groupsByEvent = false; s.undoManager = um
        s.apply(LibraryPayload(tracks: [], playlists: [p], folders: []))
        return (s, um, core)
    }

    /// ⌘Z ⌘Z right after a delete: the second one ran before the playlist was back and was lost. Redo the same way.
    @Test func fastUndoAndRedoAcrossADelete() async throws {
        let (s, um, core) = store("fastundo", Playlist(id: 1, name: "Gig", ids: ["a"], version: 3), delay: 0.03)
        s.add(["b"], to: 1); s.rename(1, to: "Gig 2"); s.delete(1)
        um.undo(); um.undo(); um.undo()
        #expect(s.playlists.first?.ids == ["a"] && s.playlists.first?.name == "Gig", "on screen at once")
        await s.settle()
        #expect(core.lists.values.map(\.ids) == [["a"]] && core.lists.values.map(\.name) == ["Gig"], "and in the core: \(core.lists)")
        #expect(s.playlists.map(\.id) == Array(core.lists.keys) && s.playlist(s.live(1))?.ids == ["a"])
        um.redo(); um.redo(); um.redo()
        #expect(s.playlists.isEmpty)
        await s.settle()
        #expect(core.lists.isEmpty)
        um.undo(); um.undo()   // back, and the rename undone, over the second new id
        await s.settle()
        #expect(core.lists.values.map(\.name) == ["Gig"] && core.lists.values.map(\.ids) == [["a", "b"]])
        #expect(s.playlists.map(\.id) == Array(core.lists.keys))
    }

    /// Adding to a playlist that follows rekordbox stops that; Undo brings the following back, in the app and the core.
    @Test func undoRestoresTheRekordboxMirror() async throws {
        let data: JSONValue = ["rekordbox": ["Micros"], "key": "k", "total": 2, "v": 4]
        let (s, um, core) = store("mirror", Playlist(id: 1, name: "Micros", data: data, ids: ["a", "b"], version: 4))
        func follows(_ p: Playlist?) -> Bool { p.flatMap { PlaylistLogic.mirror(of: $0, rb: []) }?.following == true }
        #expect(follows(s.playlist(1)))
        s.add(["c"], to: 1)
        #expect(!follows(s.playlist(1)), "said at once")
        await s.settle()
        #expect(!follows(core.lists[1]) && !follows(s.playlist(1)))
        um.undo()
        #expect(follows(s.playlist(1)))
        await s.settle()
        #expect(follows(core.lists[1]) && follows(s.playlist(1)) && core.lists[1]?.ids == ["a", "b"])
        #expect(core.lists[1]?.data?["key"] == "k" && core.lists[1]?.data?["total"]?.int == 2)
        um.redo(); await s.settle()
        #expect(!follows(core.lists[1]) && !follows(s.playlist(1)))
        um.undo(); await s.settle()
        #expect(follows(core.lists[1]))
        // Quickly: add and take back before the first write is answered.
        s.add(["c"], to: 1); um.undo(); await s.settle()
        #expect(follows(core.lists[1]) && follows(s.playlist(1)) && core.lists[1]?.ids == ["a", "b"])
        // Two edits, one undone: still changed by hand. Both undone: follows.
        s.add(["c"], to: 1); s.rename(1, to: "Mine"); um.undo(); await s.settle()
        #expect(!follows(core.lists[1]))
        um.undo(); await s.settle()
        #expect(follows(core.lists[1]) && core.lists[1]?.name == "Micros")
        // Deleted and back.
        s.delete(1); um.undo(); await s.settle()
        #expect(core.lists.count == 1 && follows(core.lists.values.first) && follows(s.playlists.first))
    }
}
