import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Playback on the Lighting screen: the same decks as Perform (PerformModel.shared, one engine, one audio path), in a
// compact row (2 or 4 decks), plus a track browser (Perform's browser table with a playlist menu). Every moving part is
// Perform's own (PerformWaveLane, PerformLiveText) driven by the display link this screen hosts.

/// All decks side by side (2) or in a 2×2 grid (4), crossfader on the right. [aklight2] AppKit
/// (`LightDeckRowView`, LightDeckRowView.swift); this is its SwiftUI face for the SwiftUI composition (`LightScreen`).
struct LightDeckRow: NSViewRepresentable {
    var compact: Bool
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router

    /// [fixlight] The crossfader column's fixed width (it used to follow its contents, so the decks resized when the
    /// "Audio off" line came and went).
    static func xfWidth(_ compact: Bool) -> CGFloat { LightDeckRowView.xfWidth(compact) }

    func makeNSView(context: Context) -> LightDeckRowView { LightDeckRowView(ctx: LightRegionContext(app: app, router: router)) }
    func updateNSView(_ v: LightDeckRowView, context: Context) {
        v.compact = compact
        v.setActive(context.environment.screenActive)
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
