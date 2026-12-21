import SummitKit
import SummitUI
import SwiftUI

/// Track browser: playlist menu + Perform's browser (search, Matches, A/B load buttons, drag to a deck,
/// double-click loads the free deck and plays it if nothing is playing).
struct LightBrowser: View {
    @State private var state = PerformBrowserState()
    private var model: PerformModel { PerformModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            LBrowserHeader(state: state)
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(height: 32)
            Hairline(color: Tokens.lineSoft)
            PerformBrowserPane(model: model, state: state, playOnActivate: true, showTitle: false)   // [fixperf] the menu above names the list
        }
    }
}

/// [aklight] The browser's playlist menu (its own leaf in the AppKit panel: a fixed size, never re-laid out by the
/// panel's width).
struct LBrowserHeader: View {
    let state: PerformBrowserState
    @Environment(PlaylistStore.self) private var playlists

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s2) {
            Image(systemName: "music.note.list").font(.system(size: 11)).foregroundStyle(Tokens.muted)
            // [aklight] native pull-down; the playlists are listed (and sorted) ahead, once per change
            LNativePopUp(title: sourceTitle, help: L("light.br.src.help", en: "Browse a playlist"),
                         itemsKey: AnyHashable([LightBrowserPlaylists.key(playlists), sourceTitle.hashValue]), items: {
                let st = state
                return [LMenu.item(L("light.br.all", en: "All tracks")) { st.source = .all },
                        LMenu.item(L("light.br.liked", en: "Liked")) { st.source = .liked }, LMenu.divider]
                    + sortedPlaylists.map { p, label in LMenu.item(label) { st.source = .playlist(p.id) } }
            })
            .fixedSize()
        }
        .padding(.horizontal, Tokens.s3)
        .fixedSize()
    }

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

/// [aklight] The browser menu's playlists, sorted by path, cached until the playlists or folders change.
@MainActor enum LightBrowserPlaylists {
    private static var builtKey: Int?
    private static var cache: [(Playlist, String)] = []
    /// What the sorted list depends on.
    static func key(_ store: PlaylistStore) -> Int { key(store.playlists, store.folders) }
    nonisolated static func key(_ playlists: [Playlist], _ folders: [Folder]) -> Int {
        var h = Hasher()
        h.combine(playlists.count); h.combine(folders.count)
        for p in playlists { h.combine(p.id); h.combine(p.name); h.combine(p.folder); h.combine(p.kind) }
        for f in folders { h.combine(f.id); h.combine(f.name); h.combine(f.parent) }
        return h.finalize()
    }
    static func sorted(_ store: PlaylistStore) -> [(Playlist, String)] {
        let k = key(store)
        if k == builtKey { return cache }
        cache = store.playlists.filter { $0.kind == "playlist" }
            .map { p in (p, (store.path(of: p.folder) + [p.name]).joined(separator: " › ")) }
            .sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }
        builtKey = k
        return cache
    }
}

/// [aklight] `LBrowserHeader` in AppKit (the Tracks tab's playlist menu): the icon and the native pull-down, 12 pt
/// margins, 8 pt between. Built in one short pass (the screen's prebuild); the playlists' key is computed when the
/// playlists or the source change, not per draw.
@MainActor final class LBrowserHeaderView: PKView {
    private let state: PerformBrowserState
    private weak var playlists: PlaylistStore?
    private let icon = NSImageView()
    private let popup = LPopUp.make()
    private var obs: PKObservation?
    /// Called when the size changes (the owner places it at `size`).
    var onSize: (() -> Void)?

    init(state: PerformBrowserState, playlists: PlaylistStore?) {
        self.state = state
        self.playlists = playlists
        super.init(frame: .zero)
        icon.image = LightStatusView.symbol("music.note.list", 11)
        icon.contentTintColor = PKColor.muted
        addSubview(icon); addSubview(popup)
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private var title: String {
        switch state.source {
        case .all: L("light.br.all", en: "All tracks")
        case .liked: L("light.br.liked", en: "Liked")
        case .playlist(let id): playlists?.playlist(id)?.name ?? "?"
        case .rekordbox(let k): k
        }
    }

    /// The playlists' key, hashed off the main thread (300 playlists: ~10 ms) when they change.
    private var key = 0
    private func refresh() {
        let t = title
        if let store = playlists {
            let ps = store.playlists, fs = store.folders   // read here: a change re-runs refresh
            Task.detached(priority: .utility) { [weak self] in
                let k = LightBrowserPlaylists.key(ps, fs)
                await MainActor.run { guard let self, self.key != k else { return }; self.key = k; self.refresh() }
            }
        }
        let key = self.key
        let old = size
        LPopUp.update(popup, title: t, help: L("light.br.src.help", en: "Browse a playlist"),
                      itemsKey: AnyHashable([key, t.hashValue])) { [state, weak playlists] in
            let st = state
            return [LMenu.item(L("light.br.all", en: "All tracks")) { st.source = .all },
                    LMenu.item(L("light.br.liked", en: "Liked")) { st.source = .liked }, LMenu.divider]
                + (playlists.map { LightBrowserPlaylists.sorted($0) } ?? []).map { p, label in LMenu.item(label) { st.source = .playlist(p.id) } }
        }
        needsLayout = true
        if size != old { onSize?() }
    }

    /// Its size (the SwiftUI header's: fixed, at its content).
    var size: CGSize {
        let ps = LPopUp.size(popup), iw = icon.image?.size ?? CGSize(width: 11, height: 11)
        return CGSize(width: Tokens.s3 + iw.width + Tokens.s2 + ps.width + Tokens.s3, height: max(ps.height, iw.height))
    }

    override func layout() {
        super.layout()
        let ps = LPopUp.size(popup), iw = icon.image?.size ?? CGSize(width: 11, height: 11)
        let mid = bounds.height / 2
        place(icon, CGRect(x: Tokens.s3, y: (mid - iw.height / 2).rounded(), width: iw.width, height: iw.height))
        place(popup, CGRect(x: Tokens.s3 + iw.width + Tokens.s2, y: (mid - ps.height / 2).rounded(), width: ps.width, height: ps.height))
    }
}
