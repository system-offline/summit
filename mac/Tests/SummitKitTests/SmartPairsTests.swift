import Foundation
import Testing
@testable import SummitKit

// [library] Smart playlist rules (JSON both ways, editing by path, the sentence) and the pair store (create,
// forget, undo / redo, suggestions), against a mock server.

@Suite @MainActor struct SmartRulesTests {
    static let sample = SmartNode.group(any: false, [
        { var r = SmartNode.rule(.tag); r.value = "Genre:House"; return r }(),
        .group(any: true, [
            { var r = SmartNode.rule(.tag); r.value = "Vocals:vocal"; return r }(),
            { var r = SmartNode.rule(.tag); r.value = "Vocals:acapella"; return r }(),
        ]),
        .rule(.playedTonight, not: true),
    ])

    @Test func sentenceReadsLikeTheRules() {
        #expect(Self.sample.sentence() == "House AND (vocal OR acapella) AND NOT played tonight")
        var r = SmartNode.rule(.bpm); r.min = 120; r.max = 128
        #expect(SmartNode.group([r]).sentence() == "BPM 120–128")
        r.max = nil
        #expect(r.sentence() == "BPM ≥ 120")
        var k = SmartNode.rule(.key); k.values = ["8A", "9A"]
        #expect(k.sentence() == "key 8A/9A")
        var lp = SmartNode.rule(.lastPlayed); lp.never = true
        #expect(lp.sentence() == "never played")
        var p = SmartNode.rule(.inPair); p.value = "u1"
        #expect(p.sentence(title: { $0 == "u1" ? "Strobe" : nil }) == "pairs with “Strobe”")
        #expect(SmartNode.group().sentence() == "All tracks")
        #expect(SmartNode.group(not: true, [.rule(.liked), .rule(.lossless)]).sentence() == "NOT (liked AND lossless)")
    }

    @Test func jsonRoundTripsAndMatchesTheCore() throws {
        let j = Self.sample.stored
        #expect(j["v"]?.int == 1)
        let root = try #require(j["root"])
        #expect(root["op"]?.string == "and")
        #expect(root["rules"]?[1]?["op"]?.string == "or")
        #expect(root["rules"]?[2]?["field"]?.string == "played_tonight")
        #expect(root["rules"]?[2]?["not"]?.bool == true)
        let back = SmartNode(json: j)
        #expect(back.sameRules(Self.sample))
        #expect(back.lines().count == 6)
        // Through JSON text, as the server sends it.
        let data = try JSONEncoder().encode(j)
        let decoded = try JSONDecoder().decode(JSONValue.self, from: data)
        #expect(SmartNode(json: decoded).sameRules(Self.sample))
        // A field from a newer build doesn't crash: it reads as an (empty) tag rule.
        let odd = SmartNode(json: ["field": "energy"])
        #expect(odd.field == .tag && !odd.isGroup)
        // A playlist exposes its rules.
        let pl = Playlist(id: 1, name: "S", kind: "smart", data: ["rules": j])
        #expect(pl.isSmart && pl.smartRules.sameRules(Self.sample))
    }

    @Test func editingByPath() {
        var n = Self.sample
        // Add a rule into the OR group; it lands at the end of that group.
        let at = n.add(.rule(.liked), at: [1])
        #expect(at == [1, 2])
        #expect(n.sentence() == "House AND (vocal OR acapella OR liked) AND NOT played tonight")
        // Adding next to a rule inserts after it in the same group.
        let next = n.add(.rule(.lossless), at: [0])
        #expect(next == [1])
        #expect(n.children[1].field == .lossless)
        // Flip NOT on a group, switch it to All, remove a line.
        n.update([2]) { $0.not = true; $0.any = false }
        n.remove([1])
        #expect(n.sentence() == "House AND NOT (vocal AND acapella AND liked) AND NOT played tonight")
        // Lines: depth and path for the editor's rows (✓/✗ line up with these).
        let lines = n.lines()
        #expect(lines.map(\.depth) == [0, 1, 1, 2, 2, 2, 1])
        #expect(lines[3].path == [1, 0])
        #expect(n[[1, 2]]?.field == .liked)
        // Ids don't count as a change.
        var copy = n; copy.id = UUID()
        #expect(copy.sameRules(n))
    }
}

/// A tiny pairs server: POST /api/pairs (upsert), DELETE /api/pairs/{id}, POST /api/pairs/{id}/status, GET /api/pairs.
final class PairServer: @unchecked Sendable {
    let lock = NSLock()
    var rows: [Int: TrackPair] = [:]
    var next = 1

    func handle(_ r: URLRequest) -> (Int, Data) {
        lock.withLock {
            let path = r.url?.path ?? ""
            let body = (try? JSONDecoder().decode(JSONValue.self, from: r.httpBody ?? Data())) ?? [:]
            let parts = path.split(separator: "/").map(String.init)   // api pairs 3 status
            func out(_ v: some Encodable) -> (Int, Data) { (200, try! JSONEncoder().encode(v)) }
            switch (r.httpMethod ?? "GET", parts.count) {
            case ("GET", 2):
                struct All: Encodable { var pairs: [TrackPair]; var suggestions: [TrackPair] }
                let all = rows.values.sorted { $0.id < $1.id }
                return out(All(pairs: all.filter { $0.status == "confirmed" }, suggestions: all.filter { $0.status == "suggested" }))
            case ("POST", 2):
                let a = body["from"]?.string ?? "", b = body["to"]?.string ?? ""
                if var p = rows.values.first(where: { $0.from == a && $0.to == b }) {
                    p.status = "confirmed"
                    if let n = body["note"]?.string { p.note = n }
                    rows[p.id] = p
                    return out(p)
                }
                var p = TrackPair(id: next, uid: "p\(next)", from: a, to: b, source: body["source"]?.string ?? "user",
                                  note: body["note"]?.string, exit_cue: body["exit_cue"]?.string,
                                  created_at: body["created_at"]?.int ?? 1000 + next)
                p.status = "confirmed"
                rows[next] = p; next += 1
                return out(p)
            case ("DELETE", 3):
                let id = Int(parts[2]) ?? 0
                let p = rows.removeValue(forKey: id)
                return out(p)
            case ("POST", 4):
                let id = Int(parts[2]) ?? 0
                guard var p = rows[id] else { return (404, Data(#"{"detail":"no"}"#.utf8)) }
                p.status = body["status"]?.string ?? p.status
                rows[id] = p
                return out(p)
            default:
                return (404, Data())
            }
        }
    }
}

@Suite(.serialized) @MainActor struct PairStoreTests {
    func store(_ host: String) -> (PairStore, UndoManager, PairServer) {
        let server = PairServer()
        MockProtocol.set("\(host).test") { server.handle($0) }
        let s = PairStore(api: mockAPI(host))
        let um = UndoManager(); um.groupsByEvent = false
        s.undoManager = um
        return (s, um, server)
    }

    @Test func addLookupForgetUndoRedo() async throws {
        let (s, um, server) = store("pairs")
        let p = try #require(await s.add(from: "a", to: "b", note: "B's intro over A's outro", exitCue: "hot:C"))
        #expect(s.pair(from: "a", to: "b")?.note == "B's intro over A's outro")
        #expect(s.pair(from: "b", to: "a") == nil)        // directional
        #expect(s.between("b", "a")?.id == p.id)          // …but findable either way
        #expect(s.partners(of: "b") == ["a"])
        #expect(await s.add(from: "a", to: "a") == nil)   // never with itself
        let rev = s.revision
        // Forget, then undo: the same pair comes back (note, cue, creation time), then redo forgets it again.
        s.remove(p, announce: false)
        #expect(s.pairs(of: "a").isEmpty && s.revision > rev)
        for _ in 0..<100 where !server.rows.isEmpty { try await Task.sleep(for: .milliseconds(50)) }
        #expect(server.rows.isEmpty)
        um.undo()
        await s.settle()
        let back = try #require(s.pair(from: "a", to: "b"))
        #expect(back.note == p.note && back.exit_cue == "hot:C" && back.created_at == p.created_at)
        #expect(um.canRedo)
        um.redo()
        for _ in 0..<100 where !(s.pair(from: "a", to: "b") == nil && server.rows.isEmpty) { try await Task.sleep(for: .milliseconds(50)) }
        #expect(s.pair(from: "a", to: "b") == nil)
        #expect(server.rows.isEmpty)
    }

    @Test func undoOfCreateRemovesIt() async throws {
        let (s, um, server) = store("pairsundo")
        _ = await s.add(from: "x", to: "y")
        #expect(s.pairs.count == 1)
        um.undo()
        // Poll: under a loaded train the server delete can land well after 50 ms.
        for _ in 0..<100 where !(s.pairs.isEmpty && server.rows.isEmpty) { try await Task.sleep(for: .milliseconds(50)) }
        #expect(s.pairs.isEmpty && server.rows.isEmpty)
    }

    @Test func suggestionsAreNotPairsUntilConfirmed() async throws {
        let (s, _, server) = store("pairssug")
        server.lock.withLock {
            var p = TrackPair(id: 7, from: "m", to: "n", source: "history"); p.status = "suggested"
            server.rows[7] = p; server.next = 8
        }
        await s.load()
        #expect(s.pairs.isEmpty)
        #expect(s.suggestions(of: "n").count == 1)
        #expect(s.partners(of: "m").isEmpty)
        await s.confirm(s.suggestions[0])
        #expect(s.suggestions.isEmpty)
        #expect(s.pair(from: "m", to: "n")?.status == "confirmed")
        await s.load()
        #expect(s.pairs.count == 1)
    }
}
