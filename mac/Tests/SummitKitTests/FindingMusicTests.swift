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
    }
    @Test func bridgesLieBetweenAndSoundLikeBoth() {
        let lib = [T(0, "A", "a", 120), T(1, "B", "b", 134), T(2, "Mid both", "c", 127), T(3, "Mid one", "d", 126), T(4, "Too fast", "e", 160),
                   T(5, "In the playlist", "f", 127), T(6, "No tempo", "g", nil), T(7, "mid BOTH", "C", 127), T(8, "Near A only", "h", 118)]
        let r = SetCheck.bridges(from: lib[0], to: lib[1], nearA: [3, 2, 5, 7, 6, 8, 1], nearB: [2, 4, 5, 7, 0], tracks: lib, exclude: ["t0", "t1", "t5"])
        #expect(r.map(\.id) == ["t2", "t3"], "best for both first; no duplicate song, no jump as big as the old one")
        // 90 → 128 can't be halved within 6 %: songs that make it clearly smaller still count.
        let far = [T(0, "A", "a", 90), T(1, "B", "b", 115), T(2, "M", "c", 102), T(3, "N", "d", 92)]
        #expect(SetCheck.bridges(from: far[0], to: far[1], nearA: [2, 3], nearB: [2, 3], tracks: far, exclude: []).map(\.id) == ["t2"])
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
}
