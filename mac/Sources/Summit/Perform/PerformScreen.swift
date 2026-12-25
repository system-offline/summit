import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Perform: decks (Metal waveforms), a mixer, the browser with Summit's playlists, and the DJControl MIX panel.
/// [akdecks] The screen is AppKit (`PKScreenView`: header, zoom lanes, deck rows, mixer, FX and browser slots, laid out
/// by hand once per size and deck count); this SwiftUI shell only carries the screen's lifecycle (appear, kept-alive
/// show / hide, a few model reactions). Every moving thing is drawn from the display link (FrameDriver).
struct PerformScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router
    @State private var model = PerformModel.shared
    @State private var browser = PerformBrowserState()
    @State private var ui = PerformScreenUI()
    private var panelChoice: Int { get { PKPrefs.shared.panel } nonmutating set { PKPrefs.shared.panel = newValue } }   // [aklower] FastPrefs

    private var controllerPresent: Bool { model.midi.connected || model.az?.live == true }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        PerformScreenRep(model: model, browser: browser, ui: ui, app: app, router: router)
            // [perfui] appear() when shown, also when coming back from behind another screen (KeepAlive).
            .background(ScreenActiveHook { on in
                ui.screen?.setActive(on)
                ui.active = on
                if on { appear() }
            })
            // Space never starts the player here (AppDelegate), but a menu's Play or a media key could: the decks win.
            .onChange(of: player.isPlaying) { _, playing in if playing && model.audioOn { model.pausePlayer() } }   // [playfix]
            .onChange(of: library.revision) { _, _ in model.genres = model.genres }
            // [fixperf] A controller appearing opens the panel (back to following the controller).
            .onChange(of: controllerPresent) { was, now in
                panelChoice = PerformControllerPanelPref.choiceAfterPresenceChange(PerformControllerPanelPref.Choice(rawValue: panelChoice) ?? .auto,
                                                                                    was: was, now: now).rawValue
            }
    }

    private func appear() {
        PerformLifecycle(app: app, router: router, model: model, browser: browser, ui: ui).appear()
    }

    /// [fixperf] Zoomed lanes give way first on short full-screen sizes so the browser keeps ≥ 6 rows (UIQA
    /// PerformLayoutTests): 2 decks 76 pt (52 below 900 pt), 4 decks 36 / 30 below 1000 / 18 below 860.
    static func zoomLaneHeight(decks: Int, height: CGFloat, compact: Bool) -> CGFloat {
        if decks >= 6 { return height < 860 ? 18 : height < 900 ? 20 : 24 }   // [r36]
        if decks >= 4 { return height < 860 ? 18 : height < 1000 ? 30 : 36 }
        return compact ? 44 : height < 900 ? 52 : 76
    }
}

/// [akdecks] What showing Perform does (attach the model, snapshot flags, demo decks): shared by the SwiftUI shell
/// (`PerformScreen`) and the AppKit controller (`PerformViewController`).
@MainActor struct PerformLifecycle {
    let app: AppModel
    let router: Router
    let model: PerformModel
    let browser: PerformBrowserState
    let ui: PerformScreenUI
    private var library: LibraryStore { app.library }
    private var playlists: PlaylistStore { app.playlists }
    private var player: PlayerStore { app.player }
    private var toasts: ToastCenter { app.toasts }

    func appear() {
        model.attach(api: app.api, library: library, playlists: playlists, player: player, toasts: toasts, undo: app.undoManager)
        model.pausePlayer()
        let flags = Set(((router.route.param ?? "") + "," + (ProcessInfo.processInfo.environment["SUMMIT_PERFORM_DEMO"] ?? ""))
            .split(separator: ",").map { String($0).trimmingCharacters(in: .whitespaces) })
        let snap = PerformSnapshotFlags(flags)   // [fixperf] in memory only
        if let c = snap.controllerPanel { ui.panelOverride = c }
        if let f = snap.fxOpen { ui.fxOverride = f }
        if flags.contains("drag") { model.demoDrag = true }
        // [mixfocus] snapshots, in memory only: controls folded / shown, Mix focus
        if flags.contains("nolanes") { PerformFocus.shared.lanesOverride = false }
        if flags.contains("lanes") { PerformFocus.shared.lanesOverride = true }
        if flags.contains("hidectl") { PerformFocus.shared.hideOverride = true }
        if flags.contains("showctl") { PerformFocus.shared.hideOverride = false }
        if flags.contains("mixfocus") { PerformFocus.shared.mixOverride = true }
        if flags.contains("browse") { PerformFocus.shared.browseOverride = true }
        if flags.contains("decks4") { model.deckCount = 4 }   // [decks] snapshots
        if flags.contains("decks6") { model.deckCount = 6 }
        if flags.contains("decks2") { model.deckCount = 2 }
        // [warmups] Off the main thread unless a demo below loads tracks now (load starts / waits for it anyway).
        if flags.contains("demo") { model.startAudio() } else if !model.audioOffPref {
            if Prewarm.enabled { model.startAudioInBackground() } else { model.startAudio() }   // UI QA: at once, as before
        }
        if flags.contains("demo") && model.trackIDs.allSatisfy({ $0 == nil }) { demo(play: !flags.contains("paused")) }
        if flags.contains("regrid") { GridEditRefresh.snapshotDemo(model, core: app.core.core) { browser.setQuery($0) } }   // [cuesgrid] grid edit → deck + row
        if flags.contains("fx") {   // [fx] snapshots: units and colour FX set up
            Task { try? await Task.sleep(for: .milliseconds(900)); PerformFXModel.shared.showcase(stemsReady: PerformStemsModel.shared.deck[0].ready) }
        }
        if flags.contains("next") {   // [swperf] snapshots: Next for the most-tagged track
            Task {
                for _ in 0..<200 where TagsUI.shared.store?.loaded != true || !model.decks[1].loaded { try? await Task.sleep(for: .milliseconds(25)) }
                let ok = Set(["mp3", "aiff", "aif", "wav", "m4a", "flac"]), snap = TagsUI.shared.store?.snapshot
                let n = { (t: Track) in PerformNextRank.ref(t.id, snap).feeling.count }
                guard let best = library.tracks.filter({ ok.contains($0.ext.lowercased()) }).max(by: { n($0) < n($1) }) else { return }
                for d in 0..<2 where model.decks[d].playing { model.togglePlay(d) }
                model.load(best.id, deck: 0, force: true, seekTo: 60, play: true, announce: false)
                browser.onlyNext = true
            }
        }
        if flags.contains("sel") {
            browser.selection = Set(library.tracks.prefix(12).dropFirst(3).prefix(3).map(\.id))
        }
    }

    /// Snapshots / perf runs: two tracks near the same tempo, loaded and playing.
    func demo(play: Bool) {
        let ok = Set(["mp3", "aiff", "aif", "wav", "m4a", "flac"])
        let pool = library.tracks.filter { ($0.bpm ?? 0) >= 120 && ($0.bpm ?? 0) <= 130 && $0.key != nil && ok.contains($0.ext.lowercased()) && $0.dur > 150 }
        guard pool.count >= 2 else { return }
        // [waveblend] Snapshots: SUMMIT_SNAPSHOT_TRACK=<title>[@seconds] puts that track on deck A (at that time).
        let want = (ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_TRACK"] ?? "").split(separator: "@").map(String.init)
        let asked = want.first.flatMap { t in library.tracks.first { $0.title == t } }
        let a = asked ?? pool[pool.count / 3], b = pool[pool.count / 3 + 7 < pool.count ? pool.count / 3 + 7 : 1]
        model.load(a.id, deck: 0, announce: false)
        model.load(b.id, deck: 1, announce: false)
        if model.deckCount >= 4, pool.count > 20 {   // [decks]
            model.load(pool[pool.count / 2].id, deck: 2, announce: false)
            model.load(pool[pool.count / 2 + 5].id, deck: 3, announce: false)
        }
        Task {
            for _ in 0..<200 {
                if model.decks[0].loaded && model.decks[1].loaded { break }
                try? await Task.sleep(for: .milliseconds(25))
            }
            try? await Task.sleep(for: .milliseconds(150))
            for d in 0..<model.deckCount {   // [fourdeck] cues on C/D too
                for (i, t) in [16.0, 48.0, 80.0, 112.0].enumerated() where model.decks[d].hotcues[i] == nil {
                    model.send(.hotcue(deck: d, index: i, action: .set, seconds: t + Double(d) * 8))
                }
                model.send(.seek(deck: d, seconds: d == 0 && want.count > 1 ? Double(want[1]) ?? 60 : 60 + Double(d) * 30))
            }
            model.setPitch(1, -0.12)
            if play {
                model.send(.play(deck: 0)); model.send(.play(deck: 1))
                try? await Task.sleep(for: .milliseconds(120))
                model.send(.loop(deck: 1, beats: 4))
                model.setPFL(1, true)
            }
            await PerformDeckShowcase.run(model)   // [deckstyle] snapshots of the control styles
        }
    }

}

/// [akdecks] Perform's view state shared by the AppKit screen and its SwiftUI islands.
@MainActor @Observable final class PerformScreenUI {
    /// [fixperf] Snapshot params (`ctl`, `noctl`, `fxopen`, `fxclosed`) override in memory only: never written to defaults.
    var panelOverride: Bool?
    var fxOverride: Bool?
    var zoomTarget = Array(repeating: false, count: PerformModel.maxDecks)
    /// The screen's size (set by the AppKit layout; islands that depend on width read it).
    var width: CGFloat = 0
    var height: CGFloat = 0
    /// Shown or hidden. Not observed: an island that read it would re-render on every switch (see PKScreenState).
    @ObservationIgnored var active = true
    @ObservationIgnored weak var screen: PKScreenView?

    func panelOpen(_ model: PerformModel) -> Bool {
        let present = model.midi.connected || model.az?.live == true
        let raw = PKPrefs.shared.panel
        return panelOverride ?? PerformControllerPanelPref.isOpen(PerformControllerPanelPref.Choice(rawValue: raw) ?? .auto, present: present)
    }
}

/// Hosts the AppKit screen.
struct PerformScreenRep: NSViewRepresentable {
    let model: PerformModel
    let browser: PerformBrowserState
    let ui: PerformScreenUI
    let app: AppModel
    let router: Router

    func makeNSView(context: Context) -> PKScreenView {
        let st = PKScreenState()
        st.app = app
        st.router = router
        let v = PKScreenView(model: model, browser: browser, ui: ui, state: st)
        ui.screen = v
        return v
    }
    func updateNSView(_ v: PKScreenView, context: Context) {
        v.state.app = app
        v.state.router = router
        v.setActive(context.environment.screenActive)
    }
    /// Fills what it is offered without asking AppKit (no fitting-size pass over the screen).
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: PKScreenView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 10, height: proposal.height ?? 10)
    }
}

// MARK: - islands (SwiftUI)
// The header, alert and zoom buttons are AppKit (PKHeader.swift).

/// The alert under the header (engine / output / user errors); empty when there is none.
enum PerformAlertBar {
    @MainActor static func alert(_ model: PerformModel) -> (String, Bool)? {
        if let e = model.engineError { return (e, true) }
        if let e = model.output.error, model.dismissedEngineError != e { return (PerfS.noOutput(e), true) }
        if let e = model.userError { return (e, false) }
        return nil
    }
}

/// [akdecks] Seam for agent aklower: the FX strip (SwiftUI until its AppKit version lands).
struct PerformFXSlot: View {
    let model: PerformModel
    let ui: PerformScreenUI
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        PerformFXStrip(model: model, width: ui.width, override: Binding(get: { ui.fxOverride }, set: { ui.fxOverride = $0 }),
                       whyLine: !(model.deckCount >= 6 || model.deckCount == 4 && ui.height < 860))   // [fixperf] short 4-deck: the why is the tooltip
            .frame(width: ui.width > 0 ? ui.width : nil)
            .background(Tokens.bg)
    }
}

/// [akdecks] Seam for agent aklower: the browser area (playlists sidebar · track browser · controller panel).
struct PerformLowerArea: View {
    let model: PerformModel
    let browser: PerformBrowserState
    let ui: PerformScreenUI
    private var panelChoice: Int { get { PKPrefs.shared.panel } nonmutating set { PKPrefs.shared.panel = newValue } }   // [aklower] FastPrefs
    private var sideOpen: Bool { get { PKPrefs.shared.side } nonmutating set { PKPrefs.shared.side = newValue } }   // [aklower] FastPrefs

    private var controllerPresent: Bool { model.midi.connected || model.az?.live == true }
    private var panelOpen: Bool {
        ui.panelOverride ?? PerformControllerPanelPref.isOpen(PerformControllerPanelPref.Choice(rawValue: panelChoice) ?? .auto, present: controllerPresent)
    }
    private func setPanel(_ open: Bool) {
        withAnimation(Tokens.smooth) {
            if ui.panelOverride != nil { ui.panelOverride = open } else { panelChoice = (open ? PerformControllerPanelPref.Choice.open : .closed).rawValue }
        }
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let narrow = ui.width < 1000
        HStack(spacing: 0) {
            if sideOpen && !(narrow && panelOpen) {
                PerformSidebar(state: browser, model: model)
                    .frame(width: narrow ? 170 : 200)
                Hairline(.vertical)
            }
            PerformBrowserPane(model: model, state: browser)
                .frame(maxWidth: .infinity)
            if panelOpen {
                Hairline(.vertical)
                PerformControllerPanel(model: model) { setPanel(false) }
                    .frame(width: narrow ? 230 : 270)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Tokens.bg)
    }
}

/// [fixperf] Whether the Controller panel shows. `auto` (never touched): open while a controller is connected. The
/// user's open / close is remembered; a controller appearing goes back to `auto` (so it opens).
enum PerformControllerPanelPref {
    static let key = "perform.ctlPanel"   // replaces "perform.ctl" (default open; snapshots wrote it)
    enum Choice: Int { case auto = 0, open = 1, closed = 2 }

    static func isOpen(_ c: Choice, present: Bool) -> Bool {
        switch c {
        case .auto: return present
        case .open: return true
        case .closed: return false
        }
    }

    static func choiceAfterPresenceChange(_ c: Choice, was: Bool, now: Bool) -> Choice {
        now && !was ? .auto : c
    }
}

/// [fixperf] Perform's snapshot params that set view state. They live in memory for the snapshot only: a snapshot never
/// writes the user's defaults (the old `ctl` / `fxopen` wrote them and leaked into later snapshots and launches).
struct PerformSnapshotFlags: Equatable {
    var controllerPanel: Bool?
    var fxOpen: Bool?

    init(_ flags: Set<String>) {
        if flags.contains("ctl") { controllerPanel = true }
        if flags.contains("noctl") { controllerPanel = false }
        if flags.contains("fxopen") { fxOpen = true }
        if flags.contains("fxclosed") { fxOpen = false }
    }
}

/// [fixperf] The header's sound-output light: green only while audio runs on a real device; red on an error; off
/// (neutral) when audio is off or there is no device ("No sound output" next to a green light read as OK).
enum PerformOutputLED {
    @MainActor static func state(audioOn: Bool, device: String?, error: String?) -> (on: Bool, busy: Bool) {
        (audioOn && error == nil && PerfS.deviceName(device) != nil, error != nil)
    }
}
