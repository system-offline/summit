import Foundation
import Testing
@testable import SummitKit

/// Serves canned replies; records requests.
/// Handlers are keyed by host so suites running in parallel don't see each other's replies.
final class MockProtocol: URLProtocol, @unchecked Sendable {
    static let lock = NSLock()
    nonisolated(unsafe) static var handlers: [String: (URLRequest) -> (Int, Data)] = [:]
    nonisolated(unsafe) static var log: [String: [URLRequest]] = [:]
    static func set(_ host: String, _ h: @escaping (URLRequest) -> (Int, Data)) { lock.withLock { handlers[host] = h; log[host] = [] } }
    static func requests(_ host: String) -> [URLRequest] { lock.withLock { log[host] ?? [] } }
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        var r = request
        if r.httpBody == nil, let s = r.httpBodyStream {
            s.open(); var d = Data(); var buf = [UInt8](repeating: 0, count: 4096)
            while s.hasBytesAvailable { let n = s.read(&buf, maxLength: 4096); if n <= 0 { break }; d.append(buf, count: n) }
            s.close(); r.httpBody = d
        }
        let host = r.url?.host ?? ""
        let h = Self.lock.withLock { () -> ((URLRequest) -> (Int, Data))? in Self.log[host, default: []].append(r); return Self.handlers[host] }
        let (code, data) = h?(r) ?? (200, Data("{}".utf8))
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: r.url!, statusCode: code, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

func mockAPI(_ host: String = "mock") -> APIClient {
    let cfg = URLSessionConfiguration.ephemeral
    cfg.protocolClasses = [MockProtocol.self]
    return APIClient(base: URL(string: "http://\(host).test/")!, configuration: cfg)
}

@MainActor
func loadedLibrary() throws -> LibraryStore {
    let lib = LibraryStore(api: mockAPI())
    lib.apply(try JSONDecoder().decode(LibraryPayload.self, from: fixture("library")))
    return lib
}

@Suite(.serialized) @MainActor struct LibraryStoreTests {
    @Test func lookupAndFilter() throws {
        let lib = try loadedLibrary()
        let t = lib.tracks[42]
        #expect(lib.index(of: t.id) == 42)
        #expect(lib.track(id: t.id)?.title == t.title)
        let hits = lib.filter(t.title)
        #expect(hits.contains(42))
        #expect(lib.filter("").count == lib.tracks.count)
        #expect(lib.filter("zzzqqqxxx-nothing").isEmpty)
        // accent / case-insensitive, every word
        let words = t.artist.lowercased().split(separator: " ").prefix(2).joined(separator: " ")
        #expect(lib.filter(words).contains(42))
    }

    @Test func songsRanking() throws {
        let lib = try loadedLibrary()
        let r = lib.songs("digital love")
        let first = try #require(r.first)
        #expect(lib.tracks[first].title.lowercased().hasPrefix("digital love"))
    }

    @Test func artistsSplitCredits() throws {
        #expect(LibraryStore.splitArtists("A ft. B & C") == ["A", "B", "C"])
        #expect(LibraryStore.splitArtists("Deadmau5 feat Kaskade") == ["Deadmau5", "Kaskade"])
        #expect(LibraryStore.splitArtists("Simon and Garfunkel") == ["Simon", "Garfunkel"])
        #expect(LibraryStore.splitArtists("Max Styler") == ["Max Styler"])
        #expect(LibraryStore.letter(of: "The Beatles") == "B")
        #expect(LibraryStore.letter(of: "2Pac") == "#")
        let lib = try loadedLibrary()
        #expect(lib.artists.count > 100)
        #expect(lib.artists.first?.letter != "#")
        let daft = try #require(lib.artist(named: "daft punk"))
        #expect(daft.tracks.allSatisfy { lib.tracks[$0].artist.lowercased().contains("daft punk") })
    }

    @Test func sortOrders() throws {
        let lib = try loadedLibrary()
        #expect(lib.byAdded.count == lib.tracks.count)
        #expect(lib.tracks[lib.byAdded[0]].added >= lib.tracks[lib.byAdded[1]].added)
        let bpms = lib.byBPM.compactMap { lib.tracks[$0].bpm }
        #expect(bpms == bpms.sorted())
    }

    @Test func likeIsOptimisticAndUndoable() async throws {
        MockProtocol.set("like.test") { _ in (200, Data(#"{"id":"x","liked":true}"#.utf8)) }
        let lib = LibraryStore(api: mockAPI("like"))
        lib.apply(try JSONDecoder().decode(LibraryPayload.self, from: fixture("library")))
        let um = UndoManager(); um.groupsByEvent = false
        lib.undoManager = um
        let id = lib.tracks.first { !$0.liked }!.id
        um.beginUndoGrouping(); lib.setLiked(id, true); um.endUndoGrouping()
        #expect(lib.isLiked(id) && lib.liked.first == id)
        um.undo()
        #expect(!lib.isLiked(id) && !lib.liked.contains(id))
    }

    @Test func likeRevertsOnError() async throws {
        MockProtocol.set("likefail.test") { _ in (500, Data(#"{"detail":"boom"}"#.utf8)) }
        let toasts = ToastCenter()
        let lib = LibraryStore(api: mockAPI("likefail"), toasts: toasts)
        lib.apply(try JSONDecoder().decode(LibraryPayload.self, from: fixture("library")))
        let id = lib.tracks.first { !$0.liked }!.id
        lib.setLiked(id, true, undoable: false)
        #expect(lib.isLiked(id))
        for _ in 0..<100 where lib.isLiked(id) { try await Task.sleep(for: .milliseconds(10)) }
        #expect(!lib.isLiked(id))
        #expect(toasts.current?.isError == true)
    }
}

@Suite(.serialized) @MainActor struct PlaylistStoreTests {
    func store(_ host: String, _ handler: @escaping (URLRequest) -> (Int, Data)) -> (PlaylistStore, UndoManager) {
        MockProtocol.set("\(host).test", handler)
        let s = PlaylistStore(api: mockAPI(host))
        let um = UndoManager(); um.groupsByEvent = false
        s.undoManager = um
        s.apply(LibraryPayload(tracks: [], playlists: [Playlist(id: 1, name: "Gig", ids: ["a", "b", "c"], version: 3, folder: nil)],
                               folders: [Folder(id: 9, name: "Sets")]))
        return (s, um)
    }

    /// Server echo: applies the PUT body to the playlist and bumps its version.
    nonisolated static func echo(_ r: URLRequest) -> (Int, Data) {
        let body = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data())) ?? [:]
        let ids = body["ids"]?.array?.compactMap(\.string) ?? ["a", "b", "c"]
        let base = body["base"]?.int ?? 3
        let p = Playlist(id: 1, name: body["name"]?.string ?? "Gig", ids: ids, version: base + 1, folder: body["folder"]?.int.flatMap { $0 == 0 ? nil : $0 })
        return (200, try! JSONEncoder().encode(p))
    }

    @Test func moveSemantics() {
        #expect(PlaylistStore.moving(["a", "b", "c", "d"], IndexSet([0]), to: 3) == ["b", "c", "a", "d"])
        #expect(PlaylistStore.moving(["a", "b", "c", "d"], IndexSet([3]), to: 0) == ["d", "a", "b", "c"])
        #expect(PlaylistStore.moving(["a", "b", "c", "d"], IndexSet([0, 2]), to: 4) == ["b", "d", "a", "c"])
    }

    @Test func addRemoveReorderWithUndo() async {
        let (s, um) = store("edit", Self.echo)
        um.beginUndoGrouping(); s.add(["d", "a"], to: 1); um.endUndoGrouping()
        #expect(s.playlist(1)?.ids == ["a", "b", "c", "d"])  // "a" already there: skipped
        um.beginUndoGrouping(); s.remove(at: IndexSet([0]), from: 1); um.endUndoGrouping()
        #expect(s.playlist(1)?.ids == ["b", "c", "d"])
        um.beginUndoGrouping(); s.move(IndexSet([2]), to: 0, in: 1); um.endUndoGrouping()
        #expect(s.playlist(1)?.ids == ["d", "b", "c"])
        await s.settle()
        #expect(s.playlist(1)?.version == 6)   // three sends, each with the latest base
        let bases = MockProtocol.requests("edit.test").compactMap { try? JSONDecoder().decode(JSONValue.self, from: $0.httpBody ?? Data()) }.compactMap { $0["base"]?.int }
        #expect(bases == [3, 4, 5])
        um.undo(); #expect(s.playlist(1)?.ids == ["b", "c", "d"])
        um.undo(); #expect(s.playlist(1)?.ids == ["a", "b", "c", "d"])
        um.undo(); #expect(s.playlist(1)?.ids == ["a", "b", "c"])
        await s.settle()
    }

    @Test func renameRevertsOnServerError() async {
        let (s, _) = store("renamefail") { _ in (500, Data(#"{"detail":"disk full"}"#.utf8)) }
        s.rename(1, to: "Warmup")
        #expect(s.playlist(1)?.name == "Warmup")
        await s.settle()
        #expect(s.playlist(1)?.name == "Gig")
    }

    @Test func conflictReloads() async {
        let (s, _) = store("conflict") { r in
            if r.httpMethod == "PUT" { return (409, Data(#"{"conflict":true}"#.utf8)) }
            if r.url!.path.hasSuffix("/api/playlists") { return (200, try! JSONEncoder().encode([Playlist(id: 1, name: "Gig (phone)", ids: ["z"], version: 9)])) }
            return (200, Data("[]".utf8))
        }
        s.setTracks(1, ["c", "b", "a"])
        await s.settle()
        #expect(s.playlist(1)?.name == "Gig (phone)")
        #expect(s.playlist(1)?.version == 9)
    }

    @Test func deleteAndFolders() async {
        let (s, um) = store("delete") { r in
            if r.httpMethod == "POST", r.url!.path.hasSuffix("/api/playlists") { return (200, Data(#"{"id":77,"version":1}"#.utf8)) }
            return (200, Data(#"{"ok":true}"#.utf8))
        }
        um.beginUndoGrouping(); s.delete(1); um.endUndoGrouping()
        #expect(s.playlist(1) == nil)
        um.undo()
        for _ in 0..<100 where s.playlist(77) == nil { try? await Task.sleep(for: .milliseconds(10)) }
        #expect(s.playlist(77)?.ids == ["a", "b", "c"])
        #expect(s.path(of: 9) == ["Sets"])
        #expect(s.folders(in: nil).map(\.id) == [9])
        // Redo deletes the re-created playlist; undo brings it back again (symmetric).
        #expect(um.canRedo)
        um.redo()
        #expect(s.playlist(77) == nil)
        #expect(um.canUndo)
        um.undo()
        for _ in 0..<100 where s.playlist(77) == nil { try? await Task.sleep(for: .milliseconds(10)) }
        #expect(s.playlist(77)?.ids == ["a", "b", "c"])
        // Redo pressed before the re-create came back: the playlist is deleted as soon as it exists.
        um.redo(); um.undo(); um.redo()
        await s.settle()
        #expect(s.playlist(77) == nil)
        #expect(s.playlists.isEmpty)
    }

    @Test func folderDeleteUndoRedo() async {
        let (s, um) = store("folderdel") { r in
            if r.httpMethod == "POST", r.url!.path.contains("folder") { return (200, Data(#"{"id":12,"name":"Sets"}"#.utf8)) }
            if r.httpMethod == "PUT" { return Self.echo(r) }
            return (200, Data(#"{"ok":true}"#.utf8))
        }
        s.move(playlist: 1, toFolder: 9)
        await s.settle()
        um.removeAllActions()
        um.beginUndoGrouping(); s.deleteFolder(9); um.endUndoGrouping()
        #expect(s.folder(9) == nil)
        #expect(s.playlist(1)?.folder == nil)
        um.undo()
        await s.settle()
        #expect(s.folder(12)?.name == "Sets")
        #expect(s.playlist(1)?.folder == 12)
        #expect(um.canRedo)
        um.redo()
        await s.settle()
        #expect(s.folder(12) == nil)
        #expect(um.canUndo && !um.canRedo)
    }
}
