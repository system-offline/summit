import SummitKit
import SummitUI
import SwiftUI

/// Discover: songs far from what you've been playing, and close-but-unplayed ones, measured in the map's current
/// space. Picks survive switching screens; a space change reloads; ↻ New picks never repeats what's on screen.
struct DiscoverScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @AppStorage("summit.space") private var storedSpace = ""
    @State private var selFar = Set<String>()
    @State private var selNear = Set<String>()
    @State private var anchor: String?
    @State private var showWhy = false
    @State private var tagFilter = TrackFilter()

    private var browse: BrowseModel { BrowseModel.shared }
    private var space: String { _ = storedSpace; return browse.space(library) }
    private var actions: LibraryActions { LibraryActions(model: model) }

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            if tagFilter.isActive {
                TrackFilterChips(filter: $tagFilter)
                Hairline(color: Tokens.lineSoft)
            }
            content
        }
        .task(id: space) {
            if browse.discover == nil || browse.discoverSpace != space { await load(fresh: false) }
        }
    }

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            Text(basisText).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            TrackFilterButton(filter: $tagFilter)
            Button { showWhy.toggle() } label: {
                Label(Strings.discWhy, systemImage: "questionmark.circle").font(Typo.small)
            }
            .buttonStyle(.plain).foregroundStyle(Tokens.cyan)
            .framedPopover("discover why", isPresented: $showWhy) {
                Text(Strings.discWhyText).font(Typo.body(12.5)).foregroundStyle(Tokens.text)
                    .frame(width: 340).fixedSize(horizontal: false, vertical: true).padding(Tokens.s4)
            }
            Button { Task { await load(fresh: true) } } label: {
                HStack(spacing: 6) {
                    if browse.discoverBusy { WhenScreenActive { ProgressView().controlSize(.mini).tint(.white) } }   // [aksearch] no spinner behind another screen
                    Text(L("disc.fresh"))
                }
            }
            .buttonStyle(FlatButtonStyle(.primary))
            .disabled(browse.discoverBusy)
            .screenShortcut("r", modifiers: [.command, .shift])   // [fixedlayout] not while hidden
            .tip(Strings.discFreshTip, key: "⇧⌘R")
        }
        .padding(.horizontal, Tokens.s4).frame(height: 52)
    }

    /// "Based on 42 plays in the last 30 days, mostly House › Deep, Techno".
    private var basisText: String {
        guard let b = browse.discover?.basis else { return "" }
        let regions = browse.regions(library, space: space)
        let sp = library.spaces[space]
        let top = RegionNamer.topClusters(b.tracks, clusterOf: { i in sp.flatMap { $0.c.indices.contains(i) ? $0.c[i] : nil } })
            .map { regions.name(cluster: $0) }.joined(separator: ", ")
        let head = b.kind == "plays" ? L("disc.basisPlays", ["n": b.plays ?? b.tracks.count, "d": b.days ?? 30])
            : L("disc.basisLiked", ["n": b.tracks.count])
        return head + (top.isEmpty ? "" : L("disc.mostly", ["x": top]))
    }

    @ViewBuilder private var content: some View {
        if let r = browse.discover {
            if r.basis == nil {
                EmptyState(Strings.discNoneTitle, symbol: "sparkles", message: L("disc.none"), actionTitle: Strings.discBrowse) {
                    model.router.go(.library)
                }
            } else {
                GeometryReader { geo in
                    let wide = geo.size.width >= 900
                    let layout = wide ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
                    VStack(spacing: 0) {
                        layout {
                            column(L("disc.far"), sub: Strings.discFarSub, r.far, selection: $selFar)
                            if wide { Hairline(.vertical) } else { Hairline() }
                            column(L("disc.near"), sub: Strings.discNearSub, r.near, selection: $selNear)
                        }
                        Hairline()
                        Text(L("disc.hint")).font(Typo.small).foregroundStyle(Tokens.faint)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s2)
                    }
                }
                .opacity(browse.discoverBusy ? 0.5 : 1)
                .animation(Tokens.quick, value: browse.discoverBusy)
            }
        } else if let err = browse.discoverError {
            EmptyState(L("nav.discover"), symbol: "exclamationmark.triangle", message: err, actionTitle: Strings.discErrorRetry) {
                Task { await load(fresh: false) }
            }
        } else {
            VStack(spacing: Tokens.s3) {
                IndeterminateBar().frame(width: 320)
                Text(Strings.discLoading).labelStyle(10.5)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func column(_ title: String, sub: String, _ list: [Int], selection: Binding<Set<String>>) -> some View {
        let filteredTracks = tagFilter.isActive ? model.tags.filter(library.tracks(indices: list), tagFilter) : library.tracks(indices: list)
        let shown = tagFilter.isActive ? filteredTracks.map(\.index) : list
        let ids = filteredTracks.map(\.id)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s2) {
                Text(title).labelStyle(11, color: Tokens.amethystText, tracking: 2).lineLimit(1)
                Text("\(shown.count)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                Spacer()
                FlatButton(L("playAllShort"), icon: "play.fill", kind: .primary, compact: true) { actions.play(ids, label: title) }
                    .disabled(ids.isEmpty).tip(Strings.libPlayTip)
                FlatButton(L("savePlaylist"), compact: true) { Task { await actions.saveAsPlaylist(ids, suggested: title) } }
                    .disabled(ids.isEmpty).tip(Strings.libSaveTip)
            }
            .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s3)
            Text(sub).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
                .padding(.horizontal, Tokens.s4).padding(.top, 2).padding(.bottom, Tokens.s2)
            Hairline(color: Tokens.lineSoft)
            if shown.isEmpty {
                Text(L("noMatches")).font(Typo.small).foregroundStyle(Tokens.muted).padding(Tokens.s4)
                Spacer(minLength: 0)
            } else {
                ScrollView {
                    TrackRowList(indices: shown, showRegion: true, space: space, label: title, selection: selection, anchor: $anchor)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private func load(fresh: Bool) async {
        guard !browse.discoverBusy else { return }
        browse.discoverBusy = true
        let sp = space
        let exclude = fresh ? (browse.discover.map { $0.far + $0.near } ?? []) : []
        do {
            let r = try await model.api.discover(space: sp, n: 20, exclude: exclude)
            browse.discover = r; browse.discoverSpace = sp; browse.discoverError = nil
            selFar = []; selNear = []
        } catch {
            if browse.discover == nil { browse.discoverError = error.summitMessage }
            if !model.coreFailed { model.toasts.error(error, prefix: L("nav.discover")) }   // (the failure screen says it, and what to do)
        }
        browse.discoverBusy = false
        // The map space was changed meanwhile: its picks. (A new task: this one ended with the old space.)
        if space != sp { Task { await load(fresh: false) } }
    }
}
