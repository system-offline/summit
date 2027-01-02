import AppKit
import PerformEngine
import SummitKit

// [xdjaz] Controller hooks (XDJ-AZ and any map that sends LOAD / browse): track details for the
// unit's screens, controller requests the engine can't carry out (it has no browser), and the
// commands behind slip / memory cues / instant doubles / 4 decks. Kept out of PerformModel.swift so
// other agents' edits there don't collide.

/// What the browser pane exposes to the controller: its rows in order and the selection.
@MainActor
struct PerformBrowserHook {
    /// Stable identity of the browser surface (so multiple windows/tabs can register simultaneously).
    var id: ObjectIdentifier = ObjectIdentifier(PerformBrowserHook.defaultID)
    private static let defaultID = NSObject()
    /// True while this browser surface is actually visible on screen (not hidden or veiled).
    var isVisible: () -> Bool = { true }
    /// Visible rows, in order (track ids).
    var rows: () -> [String]
    /// Selected ids.
    var selection: () -> Set<String>
    /// Select a track (and scroll to it).
    var select: (String) -> Void
    /// The row the controller picked last while it is still the selected one, and picking by row: a song can be in a
    /// playlist twice.
    var row: () -> Int?
    var selectRow: (Int) -> Void
    /// BACK in the list: clears the search. False: there was nothing to clear.
    var back: () -> Bool
    /// Called when the XDJ-AZ transitions live while this hook is active.
    var onAzLive: () -> Void = {}
}

extension PerformModel {
    // MARK: track details for the AZ screens

    /// Title, artist, album, key and 240 px artwork of the track just loaded on `d` (the AZ's
    /// jog screens and 10.1" display; the key also drives key sync).
    func sendTrackInfo(_ d: Int, id: String, key: String?, gen: UInt64? = nil, clearArtworkFirst: Bool = true) {
        guard let engine, PerformModel.isDeck(d) else { return }
        let t = library?.track(id: id)
        let title = t?.title ?? "", artist = t?.artist ?? "", album = t?.album ?? ""
        let expectedGen = gen ?? engine.snapshot().deck(d).loadGen
        let token = loadToken(d)
        if clearArtworkFirst {
            engine.setTrackInfo(deck: d, title: title, artist: artist, album: album, key: key, artwork: nil)
        }
        Task.detached(priority: .userInitiated) { [weak self, api] in
            var art: Data?
            var notFound = false
            if let api {
                do { art = try await api.data("/art/\(id)", query: ["s": "240"], timeout: 2) }
                catch SummitError.http(404, _) { notFound = true }
                catch { }
            }
            let encoded = art.flatMap { Engine.jogArtwork($0, side: 240) }
            await MainActor.run {
                guard let self, let engine = self.engine,
                      self.loadToken(d) == token,
                      self.trackIDs[d] == id,
                      engine.snapshot().deck(d).loadGen <= expectedGen else { return }
                if encoded != nil || (!clearArtworkFirst && notFound) {
                    engine.setTrackInfo(deck: d, title: title, artist: artist, album: album, key: key, artwork: encoded, preencoded: encoded != nil)
                }
            }
        }
    }

    // MARK: browser hooks (multi-window / multi-tab safe)

    func registerBrowserHook(_ hook: PerformBrowserHook, claim: Bool) {
        browserHooks.removeAll { $0.id == hook.id }
        if claim || browserHooks.isEmpty {
            browserHooks.insert(hook, at: 0)
        } else if let firstVisible = browserHooks.firstIndex(where: { $0.isVisible() }) {
            browserHooks.insert(hook, at: firstVisible + 1)
        } else {
            browserHooks.insert(hook, at: 0)
        }
    }

    func unregisterBrowserHook(id: ObjectIdentifier) {
        browserHooks.removeAll { $0.id == id }
    }

    func activeBrowserHook() -> PerformBrowserHook? {
        browserHooks.first { $0.isVisible() } ?? browserHooks.first
    }

    func isControllerBrowser(_ id: ObjectIdentifier) -> Bool {
        activeBrowserHook()?.id == id
    }

    func hasVisibleBrowserSelection(excluding id: ObjectIdentifier? = nil) -> Bool {
        for hook in browserHooks where hook.id != id && hook.isVisible() {
            let sel = hook.selection()
            if !sel.isEmpty && hook.rows().contains(where: sel.contains) {
                return true
            }
        }
        return false
    }

    // MARK: controller requests

    func pollControllerEvents() {
        guard let engine else { return }
        let events = engine.takeControllerEvents()
        guard !events.isEmpty else { return }
        for e in events { handle(e) }
    }

    func handle(_ e: ControllerEvent) {
        switch e {
        case .load(let d):
            wake()
            guard PerformModel.isDeck(d) else { return }   // [crashproof] maps can name any deck number
            if d >= deckCount { deckCount = Self.countShowing(d) }
            guard let id = browserSelectionFirst() else {
                refuse(d, PerfS.selectToLoad)
                return
            }
            load(id, deck: d)
        case .nextTrack(let d):
            wake()
            guard PerformModel.isDeck(d) else { return }   // [crashproof]
            guard let hook = browserHook else { return }
            let rows = hook.rows()
            let picked = hook.row().flatMap { rows.indices.contains($0) && rows[$0] == trackIDs[d] ? $0 : nil }
            let cur = picked ?? trackIDs[d].flatMap { rows.firstIndex(of: $0) }
            let next = cur.map { $0 + 1 } ?? 0
            guard next < rows.count else { refuse(d, PerfS.endOfList); return }
            hook.selectRow(next)
            load(rows[next], deck: d)
        case .instantDouble(let d, let from):
            wake()
            adoptDouble(d, from: from)
        case .browse(let delta):
            wake()
            guard let hook = activeBrowserHook() else { return }
            let rows = hook.rows()
            guard !rows.isEmpty else { return }
            let sel = hook.selection()
            let ownSelected = sel.isEmpty ? nil : rows.firstIndex { sel.contains($0) }
            let i = hook.row() ?? ownSelected ?? (delta > 0 ? -1 : rows.count)
            hook.selectRow(min(max(i + delta, 0), rows.count - 1))
        case .pickup(let control, let deck, let hardware):
            CtlPickups.shared.set(control, deck, hardware)
            wake()
        case .padMode(let d, let mode):
            if let m = PadMode(rawValue: mode) { CtlPads.shared.set(d, m); wake() }
        case .zoom(let n):
            wake()
            PerformWaveZoom.zoom(by: pow(1.15, -Double(n)))   // clockwise: closer
        // Pressing the browse knob opens the track list to the full height and closes it again; BACK closes it, or clears
        // the search. Neither touches a deck.
        case .browsePress:
            wake()
            if screenShown { PerformFocus.shared.toggleBrowse() }
        case .back:
            wake()
            if screenShown, PerformFocus.shared.browseOn { PerformFocus.shared.setBrowse(false) } else { _ = browserHook?.back() }
        }
    }

    private func selectedBrowserHook() -> (hook: PerformBrowserHook, id: String)? {
        let visible = browserHooks.filter { $0.isVisible() }
        let ordered = visible.isEmpty ? browserHooks : visible
        for hook in ordered {
            let sel = hook.selection()
            guard !sel.isEmpty else { continue }
            if let hit = hook.rows().first(where: { sel.contains($0) }) {   // (one that a search hides isn't loaded: the user can't see it)
                return (hook, hit)
            }
        }
        return nil
    }

    func browserSelectionFirst() -> String? {
        selectedBrowserHook()?.id
    }

    // MARK: instant doubles

    /// Copy deck `from` onto `d` at once (same track, position, tempo, cues, loop).
    func instantDouble(_ d: Int, from: Int) {
        guard PerformModel.isDeck(d), PerformModel.isDeck(from) else { return }   // [crashproof]
        guard let engine else { refuse(d, PerfS.audioOffHint); return }
        do {
            try engine.instantDouble(deck: d, from: from)
            adoptDouble(d, from: from)
        } catch {
            refuse(d, plain(error))
        }
    }

    /// The engine doubled `from` onto `d`: the deck now holds `from`'s track.
    private func adoptDouble(_ d: Int, from: Int) {
        guard PerformModel.isDeck(d), PerformModel.isDeck(from), let id = trackIDs[from] else { return }
        if d >= deckCount { deckCount = Self.countShowing(d) }
        setDoubled(d, from: from, id: id)
        holdDouble(d)
        toasts?.show(PerfS.doubled(from, d))
    }

    // MARK: deck features (XDJ-AZ buttons, also on screen)

    func setSlip(_ d: Int, _ on: Bool) { sendJSON(#"{"type":"slip","deck":\#(d),"on":\#(on)}"#) }
    func setQuantize(_ d: Int, _ on: Bool) { sendJSON(#"{"type":"quantize","deck":\#(d),"on":\#(on)}"#) }
    func makeMaster(_ d: Int) { sendJSON(#"{"type":"master","deck":\#(d)}"#) }
    func memoryCue(_ d: Int) { sendJSON(#"{"type":"memory_cue","deck":\#(d),"action":"set"}"#) }
    func deleteMemoryCue(_ d: Int, at t: Double) {
        guard PerformModel.isDeck(d) else { return }
        sendJSON(#"{"type":"memory_cue","deck":\#(d),"action":"delete","seconds":\#(t)}"#)
        let id = trackIDs[d]
        toasts?.show(PerfS.memoryDeleted(PerformTimeText.precise(t)), undo: { [weak self] in   // [swperf] as hot cues do
            guard let self, self.trackIDs[d] == id else { return }   // another track is on the deck now
            self.sendJSON(#"{"type":"memory_cue","deck":\#(d),"action":"set","seconds":\#(t)}"#)
        })
    }
    func callCue(_ d: Int, _ direction: Int) { sendJSON(#"{"type":"call_cue","deck":\#(d),"direction":\#(direction)}"#) }

    // [ctlview] What the unit's pads do.
    func padJump(_ d: Int, _ beats: Double) {
        let past = engine.map { jumpsPastEnd($0.snapshot().deck(d), beats) } ?? false
        sendJSON(#"{"type":"beat_jump","deck":\#(d),"beats":\#(beats)}"#)
        if past { refuse(d, PerfS.jumpPastEnd(d)) }
    }
    func padKey(_ d: Int, _ semitones: Double) { sendJSON(#"{"type":"key_shift","deck":\#(d),"semitones":\#(semitones)}"#); wake() }
    func padFX(_ d: Int, _ kind: String, _ beats: Double, part: Int, down: Bool) {
        sendJSON(#"{"type":"fx_pad","unit":2,"deck":\#(d),"kind":"\#(kind)","beats":\#(beats),"part":\#(part),"down":\#(down)}"#)
        wake()
    }

    private func sendJSON(_ json: String) {
        guard let engine else { refuse(nil, PerfS.audioOffHint); return }
        do { try engine.send(json: json) } catch { toasts?.error(PerfS.commandRefused) }
    }

    /// 2, 4 or 6 decks on screen. Going back is refused while a deck that would go away plays.
    func setDeckCount(_ n: Int) {
        guard Self.deckCounts.contains(n) else { return }
        if let d = (n..<PerformModel.maxDecks).first(where: { decks[$0].playing }) {
            refuse(nil, PerfS.deckStillPlaying(d, n))
            return
        }
        deckCount = n
    }
}
