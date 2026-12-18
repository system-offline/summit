import AppKit
import Foundation
import Observation
import SummitKit
import SummitUI

/// The Tagging screen's sections (Router param).
enum TaggingSection: String, CaseIterable, Identifiable {
    case mytags, loudness, health, lock
    var id: String { rawValue }
}

/// State for the Tagging screen. One per window (kept while you visit other screens, so coming back is instant).
///
/// Reads only, on its own: My Tags coverage, library health, loudness, the lock. Every write (`fix`, `restore`,
/// `setLock`, loudness run/stop, playlists) is a method a button calls after the user pressed it. Nothing here ever
/// unlocks rekordbox by itself.
@MainActor @Observable
final class TaggingModel {
    let api: APIClient

    // My Tags
    var tagging: RBTagging?
    var taggingBusy = false
    var taggingError: String?

    // Library health
    var health: RBHealth?
    var healthBusy = false
    var healthError: String?
    /// Fixable entries the user unticked (fix skips them).
    var skipped: Set<String> = []
    var fixing = false
    /// Last fix / restore outcome, shown inline (also toasted).
    var healthMessage: (text: String, ok: Bool)?

    // Lock + rekordbox open?
    var lock: RBLock?
    var running = false
    var lockBusy = false
    var backupMessage: (text: String, ok: Bool)?
    var restoring: String?
    /// A backup to point at (after a fix: "this is the one to restore").
    var highlightBackup: String?

    // Loudness
    var loud: Loudness?
    var loudError: String?
    var loudBusy = false
    var loudMessage: (text: String, ok: Bool)?
    /// The outlier whose "why" is shown.
    var loudPick: LoudRow?
    /// A job this window saw running (so "done"/"failed" are only shown for runs watched here).
    var sawLoudJob = false

    static let stale: Double = 60

    init(api: APIClient) { self.api = api }

    private static var shared: [ObjectIdentifier: TaggingModel] = [:]
    static func shared(for api: APIClient) -> TaggingModel {
        if let m = shared[ObjectIdentifier(api)] { return m }
        let m = TaggingModel(api: api)
        shared[ObjectIdentifier(api)] = m
        return m
    }

    // MARK: My Tags

    /// First open / coming back: read again when the reading is over a minute old.
    func freshenTagging() async {
        if let t = tagging, Date().timeIntervalSince1970 - t.at < Self.stale { return }
        await loadTagging(refresh: tagging != nil)
    }

    func loadTagging(refresh: Bool) async {
        guard !taggingBusy else { return }
        taggingBusy = true
        taggingError = nil
        defer { taggingBusy = false }
        do {
            var d = try await api.rekordboxTagging(refresh: refresh)
            if !refresh, Date().timeIntervalSince1970 - d.at > Self.stale {  // the server's copy is old: read rekordbox again
                d = try await api.rekordboxTagging(refresh: true)
            }
            tagging = d
        } catch {
            taggingError = error.summitMessage
        }
    }

    // MARK: Health

    func loadHealth(refresh: Bool = false) async {
        guard !healthBusy else { return }
        healthBusy = true
        healthError = nil
        defer { healthBusy = false }
        do {
            let h = try await api.rekordboxHealth(refresh: refresh)
            health = h
            lock = h.lock
            running = h.running
        } catch {
            healthError = error.summitMessage
        }
    }

    /// rekordbox entry ids a fix would touch now (fixable, not unticked).
    var fixIDs: [String] {
        guard let h = health else { return [] }
        let missing = h.missing.filter { $0.fixable && !skipped.contains($0.id) }.map(\.id)
        let dups = h.duplicates.filter { $0.warn == nil }.flatMap { $0.extra.filter { !$0.inDupPlaylist && !skipped.contains($0.id) }.map(\.id) }
        return missing + dups
    }

    /// What a fix would do, counted, for the explanation shown before it runs.
    var fixPlan: (relocate: Int, merge: Int, collect: Int) {
        guard let h = health else { return (0, 0, 0) }
        let m = h.missing.filter { $0.fixable && !skipped.contains($0.id) }
        let c = h.duplicates.filter { $0.warn == nil }.reduce(0) { $0 + $1.extra.filter { !$0.inDupPlaylist && !skipped.contains($0.id) }.count }
        return (m.filter { $0.action == "relocate" }.count, m.filter { $0.action == "merge" }.count, c)
    }

    /// Why Fix can't run right now (nil = it can).
    var fixBlocker: String? {
        if running { return TG.quitToFix }
        if lock?.locked ?? true { return TG.needUnlock }
        if fixIDs.isEmpty { return L("rh.nothing") }
        return nil
    }

    /// User pressed Fix and confirmed.
    func fix(toasts: ToastCenter) async {
        fixing = true
        defer { fixing = false }
        let ids = fixIDs
        let all = ids.count == (health?.fixable ?? -1)
        do {
            let r = try await api.fixRekordboxHealth(ids: all ? nil : ids)
            if r.noop {
                healthMessage = (L("rbl.noop"), false)
            } else if r.unchanged {
                healthMessage = (L("rh.nothing"), true)
            } else {
                let msg = L("rh.done", ["r": r.relocated, "m": r.merged, "d": r.duplicatesCollected, "p": r.playlistEntriesMoved,
                                        "b": r.backup ?? "–"])
                healthMessage = (msg, true)
                highlightBackup = r.backup
                toasts.show(msg, action: TG.seeBackups) { [weak self] in self?.goToLock?() }
            }
        } catch {
            healthMessage = (TG.mapWriteError(error), false)
            toasts.error(TG.mapWriteError(error))
        }
        skipped = []
        await loadHealth(refresh: true)
        await pollRunning()
    }

    // MARK: Lock & backups

    func pollRunning() async {
        do {
            let r = try await api.rekordboxRunning()
            running = r.running
            lock = r.lock
        } catch { /* the shell shows "service offline"; keep the last state */ }
    }

    /// Only from the lock buttons (the user's action).
    func userSetLock(locked: Bool, once: Bool, toasts: ToastCenter) async {
        lockBusy = true
        defer { lockBusy = false }
        do {
            _ = try await api.setRekordboxLock(locked: locked, once: once)
        } catch {
            toasts.error(error.summitMessage)
        }
        await pollRunning()
        if var h = health, let l = lock { h.lock = l; health = h }
    }

    /// User pressed Restore on a backup and confirmed.
    func restore(_ stamp: String, toasts: ToastCenter) async {
        restoring = stamp
        defer { restoring = nil }
        do {
            let r = try await api.restoreRekordbox(stamp: stamp)
            if r.noop {
                backupMessage = (L("rbl.noop") + " " + TG.restoreNeeds, false)
            } else {
                let msg = L("rbt.restored", ["s": TG.stampLabel(stamp)])
                backupMessage = (msg, true)
                highlightBackup = r.backup
                toasts.show(msg)
            }
        } catch {
            backupMessage = (TG.mapWriteError(error), false)
            toasts.error(TG.mapWriteError(error))
        }
        await loadHealth(refresh: true)
        await pollRunning()
    }

    var backups: [RBBackup] { health?.backups ?? [] }

    /// Set by the screen: switch to the Lock & backups section.
    @ObservationIgnored var goToLock: (() -> Void)?

    // MARK: Loudness

    func loadLoudness() async {
        do {
            let l = try await api.loudness()
            if sawLoudJob, !l.job.running, loud?.job.running == true {  // a run this window watched just ended
                if l.job.stopped { loudMessage = (TG.loudStopped(l.pending), true) }
                else if l.job.failed { loudMessage = (TG.loudFailed, false) }
                else { loudMessage = (TG.loudDone, true) }
            }
            if l.job.running { sawLoudJob = true }
            loud = l
            loudError = nil
            if let p = loudPick, !(l.quiet + l.loud).contains(where: { $0.id == p.id }) { loudPick = nil }
        } catch {
            loudError = error.summitMessage
        }
    }

    func startLoudness(toasts: ToastCenter) async {
        loudBusy = true
        defer { loudBusy = false }
        loudMessage = nil
        do { try await api.startLoudness(); sawLoudJob = true } catch { toasts.error(error.summitMessage) }
        await loadLoudness()
    }

    func stopLoudness(toasts: ToastCenter) async {
        loudBusy = true
        defer { loudBusy = false }
        do { try await api.stopLoudness() } catch { toasts.error(error.summitMessage) }
        await loadLoudness()
    }

    /// "Make a playlist of all n": the server lists every outlier (not just the 40 shown).
    func makeOutlierPlaylist(_ which: String, playlists: PlaylistStore, toasts: ToastCenter) async -> Int? {
        do {
            let o = try await api.loudnessOutliers(which)
            guard !o.ids.isEmpty else { toasts.show(L("ld.none")); return nil }
            let id = await playlists.create(name: o.name, ids: o.ids, announce: false)
            if id != nil {
                loudMessage = (L("ld.plMade", ["name": o.name, "n": o.ids.count]), true)
            }
            return id
        } catch {
            toasts.error(error.summitMessage)
            return nil
        }
    }

    // MARK: status glyphs for the section tabs

    enum Glyph: Equatable { case ok, count(Int), busy, attention, locked, unlocked, none }

    func glyph(_ s: TaggingSection) -> Glyph {
        switch s {
        case .mytags:
            if taggingBusy && tagging == nil { return .busy }
            guard let t = tagging, t.error == nil else { return tagging?.error != nil ? .attention : .none }
            return t.untaggedN == 0 ? .ok : .count(t.untaggedN)
        case .loudness:
            guard let l = loud else { return .none }
            if l.job.running { return .busy }
            return l.pending > 0 ? .count(l.pending) : .ok
        case .health:
            if healthBusy && health == nil { return .busy }
            guard let h = health else { return .none }
            if h.error != nil || h.fixable > 0 || !h.duplicates.isEmpty || h.lost > 0 { return .attention }
            return .ok
        case .lock:
            guard let l = lock else { return .none }
            return l.locked ? .locked : .unlocked
        }
    }
}
