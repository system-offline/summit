import Foundation
import Observation

// [library] "Mixes well with": pairs of tracks the DJ marked as blending well (A → B). Only the DJ makes them;
// transitions found in recorded sets come back as suggestions to confirm or dismiss, never as pairs.

public struct TrackPair: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var uid: String
    /// Track ids: A (playing) → B (coming in).
    public var from: String
    public var to: String
    public var status: String
    /// user | perform | history
    public var source: String
    public var note: String?
    public var exit_ms: Double?
    public var entry_ms: Double?
    public var exit_cue: String?
    public var entry_cue: String?
    public var evidence: JSONValue?
    public var created_at: Int
    public var updated_at: Int

    public init(id: Int, uid: String = "", from: String, to: String, status: String = "confirmed", source: String = "user",
                note: String? = nil, exit_cue: String? = nil, entry_cue: String? = nil, created_at: Int = 0) {
        self.id = id; self.uid = uid; self.from = from; self.to = to; self.status = status; self.source = source
        self.note = note; self.exit_cue = exit_cue; self.entry_cue = entry_cue; self.created_at = created_at; self.updated_at = created_at
    }

    /// The other track of the pair, seen from `track`.
    public func partner(of track: String) -> String? { from == track ? to : to == track ? from : nil }
}

@MainActor @Observable
public final class PairStore {
    public private(set) var pairs: [TrackPair] = []
    public private(set) var suggestions: [TrackPair] = []
    /// Bumped on every change (memo keys for the browser's Pairs filter and row markers).
    public private(set) var revision = 0
    @ObservationIgnored private var byTrack: [String: [TrackPair]] = [:]

    @ObservationIgnored let api: APIClient
    @ObservationIgnored let toasts: ToastCenter?
    @ObservationIgnored public var undoManager: UndoManager?

    public init(api: APIClient, toasts: ToastCenter? = nil) {
        self.api = api
        self.toasts = toasts
    }

    private struct All: Decodable, Sendable { var pairs: [TrackPair]; var suggestions: [TrackPair] }

    public func load() async {
        guard let a: All = try? await api.get("/api/pairs") else { return }
        set(a.pairs, a.suggestions)
    }

    /// Look through recorded sets for new transitions (suggestions only).
    @discardableResult
    public func scanHistory() async -> Int {
        struct R: Decodable, Sendable { var added: Int; var suggestions: [TrackPair] }
        guard let r: R = try? await api.post("/api/pairs/scan") else { return 0 }
        suggestions = r.suggestions
        revision += 1
        return r.added
    }

    func set(_ p: [TrackPair], _ s: [TrackPair]? = nil) {
        pairs = p
        if let s { suggestions = s }
        var m: [String: [TrackPair]] = [:]
        for x in p { m[x.from, default: []].append(x); m[x.to, default: []].append(x) }
        byTrack = m
        revision += 1
    }

    // MARK: lookup

    /// A track's pairs (both directions), newest first.
    public func pairs(of track: String) -> [TrackPair] { byTrack[track] ?? [] }
    /// Tracks paired with this one, either way.
    public func partners(of track: String) -> Set<String> { Set(pairs(of: track).compactMap { $0.partner(of: track) }) }
    public func pair(from a: String, to b: String) -> TrackPair? { pairs(of: a).first { $0.from == a && $0.to == b } }
    /// A pair between the two, in either direction (A → B first).
    public func between(_ a: String, _ b: String) -> TrackPair? { pair(from: a, to: b) ?? pair(from: b, to: a) }
    public func suggestions(of track: String) -> [TrackPair] { suggestions.filter { $0.from == track || $0.to == track } }

    // MARK: edits (undoable)

    /// Make A → B a pair (or edit it). Undo removes it again (or restores the previous note / cues).
    @discardableResult
    public func add(from a: String, to b: String, note: String? = nil, exitCue: String? = nil, entryCue: String? = nil,
                    exitMs: Double? = nil, entryMs: Double? = nil, source: String = "user", announce: Bool = true,
                    undoable: Bool = true) async -> TrackPair? {
        guard a != b else { return nil }
        let before = pair(from: a, to: b)
        var body: [String: JSONValue] = ["from": .string(a), "to": .string(b), "source": .string(source)]
        if let note { body["note"] = .string(note) }
        if let exitCue { body["exit_cue"] = .string(exitCue) }
        if let entryCue { body["entry_cue"] = .string(entryCue) }
        if let exitMs { body["exit_ms"] = .number(exitMs) }
        if let entryMs { body["entry_ms"] = .number(entryMs) }
        do {
            let p: TrackPair = try await api.post("/api/pairs", .object(body))
            set(pairs.filter { $0.id != p.id } + [p], suggestions.filter { !($0.from == a && $0.to == b) })
            if undoable {
                register(T("pr.u.add", "Remember Pair", "ペアを記憶")) { s in
                    if let before { Task { await s.edit(p, note: before.note ?? "", exitCue: before.exit_cue ?? "", entryCue: before.entry_cue ?? "") } }
                    else { s.remove(p, announce: false) }
                }
            }
            if announce, before == nil {
                toasts?.show(T("pr.added", "Remembered: these two mix well", "ペアを記憶しました"), undo: { [weak self] in self?.undoManager?.undo() })
            }
            return p
        } catch {
            toasts?.error(error, prefix: T("pr.addFailed", "Couldn't remember the pair", "ペアを記憶できませんでした"))
            return nil
        }
    }

    /// Edit a pair's note / cue references (nil = leave, "" = clear). Undoable.
    public func edit(_ p: TrackPair, note: String? = nil, exitCue: String? = nil, entryCue: String? = nil) async {
        var body: [String: JSONValue] = ["pair": JSONValue(p.id)]
        if let note { body["note"] = note.isEmpty ? .null : .string(note) }
        if let exitCue { body["exit_cue"] = exitCue.isEmpty ? .null : .string(exitCue) }
        if let entryCue { body["entry_cue"] = entryCue.isEmpty ? .null : .string(entryCue) }
        do {
            let n: TrackPair = try await api.put("/api/pairs/\(p.id)", .object(body))
            set(pairs.map { $0.id == n.id ? n : $0 })
            register(T("pr.u.edit", "Edit Pair", "ペアの編集")) { s in
                Task { await s.edit(n, note: p.note ?? "", exitCue: p.exit_cue ?? "", entryCue: p.entry_cue ?? "") }
            }
        } catch {
            toasts?.error(error, prefix: T("pr.editFailed", "Couldn't change the pair", "ペアを変更できませんでした"))
        }
    }

    /// Forget a pair. Undo puts it back as it was (note, cues, when it was made).
    public func remove(_ p: TrackPair, announce: Bool = true) {
        set(pairs.filter { $0.id != p.id })
        register(T("pr.u.remove", "Forget Pair", "ペアの削除")) { s in s.restoreNow(p) }
        if announce { toasts?.show(T("pr.removed", "Forgot the pair", "ペアを削除しました"), undo: { [weak self] in self?.undoManager?.undo() }) }
        Task {
            do { let _: JSONValue = try await api.delete("/api/pairs/\(p.id)") } catch {
                await load()
                toasts?.error(error, prefix: T("pr.removeFailed", "Couldn't forget the pair", "ペアを削除できませんでした"))
            }
        }
    }

    private final class Box { var pair: TrackPair?; var removeWhenBack = false }
    @ObservationIgnored private var pending: [Task<Void, Never>] = []

    /// Undo of a remove: registers the redo synchronously (so it lands on the redo stack), then puts the pair
    /// back; the redo forgets whatever id the server gave it, even if it's still on its way.
    private func restoreNow(_ p: TrackPair) {
        let box = Box()
        register(T("pr.u.remove", "Forget Pair", "ペアの削除")) { s in
            if let n = box.pair { s.remove(n, announce: false) } else { box.removeWhenBack = true }
        }
        pending.append(Task {
            box.pair = await self.restore(p, registering: false)
            if box.removeWhenBack, let n = box.pair { self.remove(n, announce: false) }
        })
    }

    /// Wait for pending restores (tests).
    public func settle() async { for t in pending { await t.value }; pending.removeAll() }

    /// The same pair back (a new id).
    @discardableResult
    private func restore(_ p: TrackPair, registering: Bool = true) async -> TrackPair? {
        var body: [String: JSONValue] = ["from": .string(p.from), "to": .string(p.to), "source": .string(p.source),
                                         "created_at": JSONValue(p.created_at)]
        if let n = p.note { body["note"] = .string(n) }
        if let c = p.exit_cue { body["exit_cue"] = .string(c) }
        if let c = p.entry_cue { body["entry_cue"] = .string(c) }
        if let m = p.exit_ms { body["exit_ms"] = .number(m) }
        if let m = p.entry_ms { body["entry_ms"] = .number(m) }
        guard let n: TrackPair = try? await api.post("/api/pairs", .object(body)) else { return nil }
        set(pairs.filter { $0.id != n.id } + [n])
        if registering { register(T("pr.u.remove", "Forget Pair", "ペアの削除")) { s in s.remove(n, announce: false) } }
        return n
    }

    /// A suggestion from history becomes a pair. Undo puts it back as a suggestion.
    public func confirm(_ s: TrackPair) async {
        guard let n: TrackPair = try? await api.post("/api/pairs/\(s.id)/status", ["status": "confirmed"]) else { return }
        set(pairs.filter { $0.id != n.id } + [n], suggestions.filter { $0.id != s.id })
        register(T("pr.u.confirm", "Confirm Pair", "ペアの確定")) { st in Task { await st.setStatus(s, "suggested") } }
        toasts?.show(T("pr.confirmed", "Remembered: these two mix well", "ペアを記憶しました"), undo: { [weak self] in self?.undoManager?.undo() })
    }

    /// Not a pair: it won't be suggested again. Undo brings it back.
    public func dismiss(_ s: TrackPair) async {
        await setStatus(s, "dismissed")
        register(T("pr.u.dismiss", "Dismiss Suggestion", "提案を却下")) { st in Task { await st.setStatus(s, "suggested") } }
    }

    private func setStatus(_ p: TrackPair, _ status: String) async {
        guard let n: TrackPair = try? await api.post("/api/pairs/\(p.id)/status", ["status": .string(status)]) else { return }
        var ps = pairs.filter { $0.id != n.id }, ss = suggestions.filter { $0.id != n.id }
        if status == "confirmed" { ps.append(n) } else if status == "suggested" { ss.insert(n, at: 0) }
        set(ps, ss)
    }

    private func register(_ name: String, _ handler: @escaping @MainActor (PairStore) -> Void) {
        guard let um = undoManager else { return }
        let own = !um.groupsByEvent && um.groupingLevel == 0
        if own { um.beginUndoGrouping() }
        um.registerUndo(withTarget: self) { s in MainActor.assumeIsolated { handler(s) } }
        um.setActionName(name)
        if own { um.endUndoGrouping() }
    }
}
