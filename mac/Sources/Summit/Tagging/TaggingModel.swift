import AppKit
import Foundation
import Observation
import SummitKit
import SummitUI

/// State for the Loudness screen (route `.tagging`; it was the rekordbox Tagging screen until rekordbox reading was
/// dropped on 2026-12-18). One per window. Loudness comes from Summit's own analysis (EBU R128, measured with the
/// rest of the background analysis); "Measure" only queues what isn't measured yet.
@MainActor @Observable
final class TaggingModel {
    let api: APIClient

    var loud: Loudness?
    var loudError: String?
    var loudBusy = false
    var loudMessage: (text: String, ok: Bool)?
    /// The outlier whose "why" is shown.
    var loudPick: LoudRow?
    /// A job this window saw running (so "done"/"failed" are only shown for runs watched here).
    var sawLoudJob = false

    init(api: APIClient) { self.api = api }

    private static var shared: [ObjectIdentifier: TaggingModel] = [:]
    static func shared(for api: APIClient) -> TaggingModel {
        if let m = shared[ObjectIdentifier(api)] { return m }
        let m = TaggingModel(api: api)
        shared[ObjectIdentifier(api)] = m
        return m
    }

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
}
