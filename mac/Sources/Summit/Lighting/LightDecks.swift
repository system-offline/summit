import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Playback on the Lighting screen: the same decks as Perform (PerformModel.shared, one engine, one audio path), in a
// compact row (2 or 4 decks), plus a track browser (Perform's browser table with a playlist menu). Every moving part is
// Perform's own (PerformWaveLane, PerformLiveText) driven by the display link this screen hosts.

/// All decks side by side (2) or in a 2×2 grid (4), crossfader on the right.
struct LightDeckRow: View {
    var compact: Bool
    private var model: PerformModel { PerformModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let n = model.deckCount
        HStack(spacing: 0) {
            if n > 2 {
                VStack(spacing: 0) {
                    HStack(spacing: 0) { LightMiniDeck(d: 0, compact: true); Hairline(.vertical); LightMiniDeck(d: 1, compact: true) }
                    Hairline()
                    HStack(spacing: 0) { LightMiniDeck(d: 2, compact: true); Hairline(.vertical); LightMiniDeck(d: 3, compact: true) }
                }
            } else {
                LightMiniDeck(d: 0, compact: compact)
                Hairline(.vertical)
                LightMiniDeck(d: 1, compact: compact)
            }
            Hairline(.vertical)
            crossfader
        }
        .opacity(model.audioOn ? 1 : 0.85)
    }

    /// [fixlight] The crossfader column's fixed width (it used to follow its contents, so the decks resized when the
    /// "Audio off" line came and went).
    static func xfWidth(_ compact: Bool) -> CGFloat { compact ? 120 : 140 }

    private var crossfader: some View {
        VStack(spacing: 4) {
            Text(L("light.xf", en: "Crossfader")).labelStyle(8.5).lineLimit(1)
            HStack(spacing: 4) {
                Text("A").font(Typo.label(9)).foregroundStyle(performDeckColor(0))
                PerformLiveSlider(get: { model.mixerNow.crossfader }, set: { model.setCrossfader($0) }, defaultValue: 0.5, tint: Tokens.sign)   // [livelayer]
                    .controlSize(.mini)
                    .frame(width: compact ? 70 : 96)
                    .help(L("light.xf.help2", en: "Crossfader. The lights don't need it: a deck it takes out of the audio just leaves the lights too."))
                Text("B").font(Typo.label(9)).foregroundStyle(performDeckColor(1))
            }
            // [fixlight] Always laid out (hidden while audio runs), so turning lighting on doesn't re-lay out the
            // strip (QA lighting.md 3).
            Text(L("light.audioOff", en: "Audio off: loading a track starts it"))
                .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2).multilineTextAlignment(.center)
                .frame(width: Self.xfWidth(compact), height: 30, alignment: .top)
                .opacity(model.audioOn ? 0 : 1)
                .accessibilityHidden(model.audioOn)
        }
        .frame(width: Self.xfWidth(compact))
        .uiAnchor("light.xf")   // [uifix] layout tests (the column without its margins)
        .padding(.leading, Tokens.s2).padding(.trailing, Tokens.s4)   // [fixlight] a right margin, like the toolbar's
        .frame(maxHeight: .infinity)
    }
}

/// One deck: title, overview waveform (click jumps), cue / play / sync, time left, tempo and volume.
struct LightMiniDeck: View {
    let d: Int
    var compact: Bool
    @Environment(LibraryStore.self) private var library
    @State private var targeted = false
    private var model: PerformModel { PerformModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = model.decks[d]
        let id = model.trackIDs[d]
        let track = id.flatMap { library.track(id: $0) }
        let ready = deck.loaded
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: Tokens.s2) {
                Text(performDeckLetter(d)).font(Typo.display(13)).foregroundStyle(performDeckColor(d))
                    .shadow(color: performDeckColor(d).opacity(0.7), radius: 5)
                VStack(alignment: .leading, spacing: 0) {
                    Text(track?.title ?? (model.loadingIDs[d] != nil ? L("light.deck.loading", en: "Loading…")
                                                                     : L("light.deck.empty", en: "Empty deck")))
                        .font(Typo.body(12, .semibold)).foregroundStyle(ready ? Tokens.hi : Tokens.muted).lineLimit(1)
                    if !compact {
                        Text(track?.artist ?? L("light.deck.drop", en: "Drag a track here or double-click one"))
                            .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .onDrag { TrackDrag.provider(ids: id.map { [$0] } ?? []) }
                PerformLiveReadout(model: model, size: 12, sample: deck.bpm == nil ? "—" : "000.0") { m in   // [livelayer]
                    (m.decks.knobs(d).peekBPM().map { String(format: "%.1f", $0) } ?? "—", m.decks[d].synced ? NSColor(Tokens.green) : NSTokens.hi)
                }
                LightDeckStrip(deck: d, trackID: id, compact: true)
            }
            .frame(height: compact ? 20 : 30)   // [fixlight] the same with lighting off and on (the rig strip comes and goes)
            PerformWaveLane(kind: .overview, deck: d, model: model,
                            help: L("light.deck.wave", en: "Click to jump there"))
                .frame(height: compact ? 20 : 24)   // [fixlight] the 2-deck strip fits its 100 pt (was 4 pt over)
            HStack(spacing: 6) {
                PerformCueKey(d: d, model: model, reason: ready ? nil : L("light.deck.loadFirst", en: "Load a track first"),
                              help: L("light.deck.cue", en: "Cue: hold to preview, release to go back"),
                              width: 36, height: 22)   // [deckstyle]
                PerformDeckButton(icon: deck.playing ? "pause.fill" : "play.fill", lit: deck.playing, blink: ready && !deck.playing, role: .play,
                                  color: performDeckColor(d),
                                  reason: ready ? nil : L("light.deck.loadFirst", en: "Load a track first"),
                                  help: L("light.deck.play", en: "Play / pause"), height: 22) { model.togglePlay(d) }
                PerformDeckButton(title: PerfS.syncTitle, lit: deck.synced, role: .toggle, color: Tokens.green,
                                  reason: ready ? nil : L("light.deck.loadFirst", en: "Load a track first"),
                                  help: L("light.deck.sync", en: "Match this deck's tempo to the other deck"), height: 22) { model.sync(d) }
                PerformGridToggle(model: model, d: d, height: 22)   // [sync] Static / Dynamic grid
                PerformLiveText(model: model, size: 11) { m in
                    let dk = m.decks[d]
                    let left = (dk.duration - m.playhead[d]) / max(dk.rate, 0.01)
                    return ("-" + PerformTimeText.short(dk.loaded ? left : 0), dk.playing && left < 30 ? NSColor(Tokens.danger) : NSTokens.muted)
                }
                .frame(width: 40, height: 14)
                Spacer(minLength: 2)
                if !compact {
                    Text(L("light.deck.tempo", en: "Tempo")).labelStyle(8.5).fixedSize()
                    PerformLiveSlider(get: { model.decks.knobs(d).peek(.pitch) }, set: { model.setPitch(d, $0) }, range: -1...1, defaultValue: 0,
                                      tint: Tokens.tube)   // [livelayer]
                        .controlSize(.mini)
                        .frame(minWidth: 50, maxWidth: 90)
                        .help(L("light.deck.tempo.help", en: "Tempo ±{r}% (double-click the Perform fader to reset)", ["r": Int(deck.pitchRange)]))
                }
                Text(L("light.deck.vol", en: "Vol")).labelStyle(8.5).fixedSize()
                PerformLiveSlider(get: { model.decks.knobs(d).peek(.volume) }, set: { model.setVolume(d, $0) }, tint: performDeckColor(d))   // [livelayer]
                    .controlSize(.mini)
                    .frame(minWidth: 44, maxWidth: 80)
                    .help(L("light.deck.vol.help", en: "Channel volume (also weights this deck's lights)"))
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, 6)
        .frame(maxWidth: .infinity)
        .uiAnchor("light.deck.\(d)")   // [uifix] layout tests
        .background(targeted ? performDeckColor(d).opacity(0.10) : .clear)
        .onDrop(of: [TrackDrag.utType], isTargeted: $targeted) { providers in
            TrackDrag.ids(from: providers) { ids in if let id = ids.first { model.load(id, deck: d) } }
        }
    }
}

/// Track browser: playlist menu + Perform's browser (search, Matches, A/B load buttons, drag to a deck,
/// double-click loads the free deck and plays it if nothing is playing).
struct LightBrowser: View {
    @Environment(PlaylistStore.self) private var playlists
    @State private var state = PerformBrowserState()
    private var model: PerformModel { PerformModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "music.note.list").font(.system(size: 11)).foregroundStyle(Tokens.muted)
                // [aklight] native pull-down; the playlists are listed (and sorted) only when it opens
                LNativePopUp(title: sourceTitle, help: L("light.br.src.help", en: "Browse a playlist"), items: {
                    let st = state
                    return [LMenu.item(L("light.br.all", en: "All tracks")) { st.source = .all },
                            LMenu.item(L("light.br.liked", en: "Liked")) { st.source = .liked }, LMenu.divider]
                        + sortedPlaylists.map { p, label in LMenu.item(label) { st.source = .playlist(p.id) } }
                })
                .fixedSize()
                Spacer()
            }
            .padding(.horizontal, Tokens.s3)
            .frame(height: 32)
            Hairline(color: Tokens.lineSoft)
            PerformBrowserPane(model: model, state: state, playOnActivate: true, showTitle: false)   // [fixperf] the menu above names the list
        }
    }

    /// [aklight] Sorted once per change of the playlists (the menu opens without sorting 200 names first).
    private var sortedPlaylists: [(Playlist, String)] { LightBrowserPlaylists.sorted(playlists) }

    private var sourceTitle: String {
        switch state.source {
        case .all: L("light.br.all", en: "All tracks")
        case .liked: L("light.br.liked", en: "Liked")
        case .playlist(let id): playlists.playlist(id)?.name ?? "?"
        case .rekordbox(let k): k
        }
    }
}

/// Drives Perform's display link from the Lighting screen without stealing it: attaches only when nothing drives it
/// (e.g. Perform isn't on screen), detaches only what it attached, and re-attaches if another screen let go (Lighting
/// in a detached window while Perform closes in the main one).
struct LightDisplayLinkHost: NSViewRepresentable {
    func makeNSView(context: Context) -> HostView { HostView() }
    /// [fixedlayout] Lighting kept alive behind another screen: no 4 Hz claim timer, and the link let go.
    func updateNSView(_ v: HostView, context: Context) { v.setActive(context.environment.screenActive) }

    final class HostView: NSView {
        private var attached = false
        private var timer: Timer?
        private var active = true
        func setActive(_ on: Bool) {
            guard on != active else { return }
            active = on
            MainActor.assumeIsolated { reconcile() }
        }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            MainActor.assumeIsolated { reconcile() }
        }
        @MainActor private func reconcile() {
            timer?.invalidate(); timer = nil
            if window != nil && active {
                claimIfFree()
                let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.claimIfFree() } }
                RunLoop.main.add(t, forMode: .common)
                timer = t
            } else if attached {
                attached = false
                // Only let go of the link if it's still ours (Perform may have taken it in its own window).
                if PerformModel.shared.drivingView === self { PerformModel.shared.detachDisplay() }
            }
        }
        @MainActor private func claimIfFree() {
            let m = PerformModel.shared
            guard window != nil, active, m.engine != nil, !m.isDriving || m.drivingView == nil else { return }
            m.attachDisplay(self)
            attached = true
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

/// [aklight] The browser menu's playlists, sorted by path, cached until the playlists or folders change.
@MainActor enum LightBrowserPlaylists {
    private static var key: Int?
    private static var cache: [(Playlist, String)] = []
    static func sorted(_ store: PlaylistStore) -> [(Playlist, String)] {
        var h = Hasher()
        h.combine(store.playlists.count); h.combine(store.folders.count)
        for p in store.playlists { h.combine(p.id); h.combine(p.name); h.combine(p.folder); h.combine(p.kind) }
        for f in store.folders { h.combine(f.id); h.combine(f.name); h.combine(f.parent) }
        let k = h.finalize()
        if k == key { return cache }
        cache = store.playlists.filter { $0.kind == "playlist" }
            .map { p in (p, (store.path(of: p.folder) + [p.name]).joined(separator: " › ")) }
            .sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }
        key = k
        return cache
    }
}
