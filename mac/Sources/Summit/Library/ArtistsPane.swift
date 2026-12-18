import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Library › Artists: A–Z list of people (credits split on ft./&/x/…) with letter sections | the open artist's songs.
struct ArtistsPane: View {
    @Binding var selection: Set<String>
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player
    @Environment(Router.self) private var router
    @AppStorage("library.artistsWidth") private var listWidth: Double = 300
    @State private var headerSort: TrackSort?

    private var browse: BrowseModel { BrowseModel.shared }

    var body: some View {
        let shown = browse.filterArtists(library, browse.filter)
        let open = browse.artist.flatMap { browse.artist(named: $0, in: library) } ?? shown.first
        HStack(spacing: 0) {
            ArtistList(artists: shown, openID: open?.id, revealToken: browse.revealArtistToken) { a in
                guard a.name != browse.artist else { return }
                browse.artist = a.name
                router.go(.library, LibraryRoute.artist(a.name))
            }
            .frame(width: listWidth).frame(minHeight: 0, maxHeight: .infinity)
            PaneDivider(width: $listWidth, range: 200...520, defaultWidth: 300)
            if let open {
                detail(open)
            } else if shown.isEmpty && !browse.filter.isEmpty {
                EmptyState(L("noMatches"), symbol: "line.3.horizontal.decrease", message: Strings.libNoMatchMsg,
                           actionTitle: Strings.libClearFilter) { browse.filter = "" }
            } else {
                EmptyState(L("pickArtist"), symbol: "person.2", message: Strings.libPickArtistMsg)
            }
        }
        .onAppear { if browse.artist == nil || browse.artist(named: browse.artist!, in: library) == nil { browse.artist = shown.first?.name } }
        .onChange(of: open?.id) { selection = []; headerSort = nil }
    }

    /// One track per album first (an album without art shouldn't hide the others), up to 8.
    static func coverCandidates(_ tracks: [Track]) -> [String] {
        var seen = Set<String>(), out: [String] = []
        for t in tracks where seen.insert(t.album).inserted { out.append(t.id) }
        for t in tracks where out.count < 8 && !out.contains(t.id) { out.append(t.id) }
        return Array(out.prefix(8))
    }

    private func detail(_ a: LibraryStore.Artist) -> some View {
        let tracks = browse.tracks(of: a, library)
        let albums = Set(tracks.map(\.album).filter { !$0.isEmpty }).count
        let dur = tracks.reduce(0) { $0 + $1.dur }
        let actions = LibraryActions(model: model)
        return VStack(spacing: 0) {
            HStack(spacing: Tokens.s4) {
                ArtistCover(ids: Self.coverCandidates(tracks), size: 72)
                    .onDrag { TrackDrag.provider(ids: tracks.map(\.id)) }
                    .tip(Strings.libArtistDragTip)
                VStack(alignment: .leading, spacing: 5) {
                    Text(Strings.libArtistKicker).labelStyle(9.5, color: Tokens.sign, tracking: 2)
                    Text(a.name).font(Typo.display(20)).foregroundStyle(Tokens.hi).lineLimit(1).truncationMode(.tail)
                        .shadow(color: Tokens.sign.opacity(0.5), radius: 6)
                    Text([L("nTracks", ["n": tracks.count.formatted()]), albums > 0 ? L("nAlbums", ["n": albums.formatted()]) : nil,
                          Track.format(seconds: Double(dur))].compactMap { $0 }.joined(separator: " · "))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
                Spacer(minLength: 0)
                AddToPlaylistButton(ids: { tracks.map(\.id) }, title: L("ctx.addpl"))
                    .buttonStyle(FlatButtonStyle(.outline, compact: true))
            }
            .padding(.horizontal, Tokens.s6).padding(.vertical, Tokens.s4)
            Hairline()
            TrackTable(tracks: tracks, columns: [.index, .liked, .title, .album, .bpm, .key, .time],
                       selection: $selection, sort: $headerSort, playingID: player.currentID, autosaveName: "library.artist",
                       onActivate: { t, list in actions.play(t, in: list, label: a.name) },
                       onToggleLike: { library.toggleLike($0.id) },
                       menu: { ids in actions.menu(ids) })
            if selection.count > 1 { SelectionBar(ids: tracks.map(\.id).filter(selection.contains), selection: $selection) }
        }
    }
}

/// A 1 px vertical divider you can drag to resize the pane on its left; double-click resets.
struct PaneDivider: View {
    @Binding var width: Double
    let range: ClosedRange<Double>
    let defaultWidth: Double
    @State private var start: Double?
    @State private var hover = false
    var body: some View {
        Rectangle().fill(hover || start != nil ? Tokens.sign.opacity(0.6) : Tokens.line)
            .frame(width: 1)
            .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                .onHover { h in hover = h; if h { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { g in
                        if start == nil { start = width }
                        width = min(max((start ?? width) + g.translation.width, range.lowerBound), range.upperBound)
                    }
                    .onEnded { _ in start = nil })
                .onTapGesture(count: 2) { width = defaultWidth })
    }
}

/// The first cover found among an artist's songs (some files have none), decoded off main by ArtCache.
struct ArtistCover: View {
    let ids: [String]
    let size: CGFloat
    @Environment(\.artCache) private var cache
    @Environment(\.displayScale) private var scale
    @State private var found: String?
    var body: some View {
        Art(id: found ?? ids.first, size: size)
            .task(id: ids) {
                found = nil
                guard let cache else { return }
                for id in ids {
                    if await cache.image(id, pixels: Int(size * scale)) != nil { found = id; return }
                    if Task.isCancelled { return }
                }
            }
    }
}
