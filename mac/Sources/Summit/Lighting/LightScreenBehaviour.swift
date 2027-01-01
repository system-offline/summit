import AppKit
import SwiftUI

/// [aklight] `LightScreenLogic`'s behaviour for the AppKit screen, as observations (no SwiftUI layout): the timeline
/// follows the deck you're hearing, one audio path (the library player pauses for the decks), loading or playing a
/// deck turns lighting on, and the shown / hidden work (attach the decks, the lighting model, the video queue, the
/// Light shows sort). Like SwiftUI's `onChange` (no first call; a hidden screen catches up when shown) and
/// `onScreenShown` / `onScreenHidden`. The Generate sheet stays SwiftUI (`LightGenerateSheetHost`).
@MainActor final class LightScreenBehaviour {
    private weak var app: AppModel?
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }
    private var active = false
    private var observation: ShellObservation?
    // The last values seen while shown (nil: none yet).
    private var reference: Int??
    private var playerPlaying: Bool?
    private var trackIDs: [String?]?
    private var decksPlaying: [Bool]?

    init(app: AppModel) {
        self.app = app
        observation = ShellObservation(read: { [weak self] in
            guard let self, let app = self.app else { return }
            _ = self.perf.reference; _ = app.player.isPlaying; _ = self.perf.trackIDs; _ = self.perf.decks.map(\.playing)
        }, apply: { [weak self] in self?.check() })
    }

    func setActive(_ on: Bool) {
        guard on != active else { return }
        active = on
        if on { shown() } else { m.screenDisappeared() }
    }

    private func check() {
        guard active, let app else { return }
        let r = perf.reference
        if let old = reference, old != r { followDeck(r) }
        reference = .some(r)
        let p = app.player.isPlaying
        if let old = playerPlaying, old != p, p, perf.audioOn { perf.pausePlayer() }
        playerPlaying = p
        let ids = perf.trackIDs
        if let old = trackIDs, old != ids {
            followDeck(perf.reference)
            // Loading a track here means you want to see its show: lighting comes on (output stays as chosen).
            if !LightModel.isSnapshot, zip(old, ids).contains(where: { $0 != $1 && $1 != nil }) { m.autoOn() }
        }
        trackIDs = ids
        let playing = perf.decks.map(\.playing)
        if let old = decksPlaying, old != playing, !LightModel.isSnapshot, playing.contains(true) { m.autoOn() }
        decksPlaying = playing
    }

    private func shown() {
        guard let app else { return }
        var t = CACurrentMediaTime()
        var parts: [String] = []
        func mark(_ n: String) {
            guard LightScreenView.diag else { return }
            let now = CACurrentMediaTime(); parts.append(String(format: "%@ %.1f", n, (now - t) * 1000)); t = now
        }
        check()   // what changed while hidden
        mark("check")
        perf.attach(api: app.api, library: app.library, playlists: app.playlists, player: app.player,
                    toasts: app.toasts, undo: app.undoManager)
        mark("perf.attach")
        followDeck(perf.reference)
        if perf.audioOn { perf.pausePlayer() }   // one audio path: the decks
        mark("follow")
        m.attach(app)
        mark("m.attach")
        SVPQueue.shared.attach(app)   // [video]
        mark("svp")
        m.screenAppeared()
        mark("appeared")
        LightShowsSort.shared.prepare(app.library.tracks)   // the Light shows tab's order, off the main thread
        mark("sort")
        if let p = app.router.route.param {
            if p == "perform" { m.mode = .perform }
            else if p == "edit" { m.mode = .edit }
            else if p.hasPrefix("edit:") {
                let id = String(p.dropFirst(5))
                if !id.isEmpty { m.selectedID = id; m.editPlaylistFilter = nil }
                m.editTab = .patterns
                m.mode = .edit
            }
            if LightModel.isSnapshot { m.runSnapshotScript(p); SVPQueue.shared.snapshot(p) }
        }
        if LightScreenView.diag { FileHandle.standardError.write(Data(("[light] shown: " + parts.joined(separator: ", ") + "\n").utf8)) }
    }

    private func followDeck(_ r: Int?) {
        let id = r.flatMap { $0 < perf.trackIDs.count ? perf.trackIDs[$0] : nil }
        if let id { m.selectedID = id }
        if m.isOn { LightingShowStore.shared.noteLeadTrackChange(id, applyTo: m.liveLighting) }
    }
}

/// The Generate sheet (`LightScreenLogic`'s `.sheet`), on a 1 pt SwiftUI host.
struct LightGenerateSheetHost: View {
    @Environment(AppModel.self) private var app
    private var m: LightModel { LightModel.shared }
    var body: some View {
        Color.clear.frame(width: 1, height: 1)
            .sheet(isPresented: Binding(get: { m.sheetIDs != nil && !LightModel.isSnapshot }, set: { if !$0 { m.sheetIDs = nil } })) {
                LightGenerateSheet(ids: m.sheetIDs ?? [])
                    .environment(app)
            }
    }
}
