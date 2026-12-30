import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// A compact list of track rows (Search's "Sounds like" and Similar lists, Discover): region colour dot, title · artist,
/// optional match bar and region name, BPM, heart, ＋ on hover. Click selects (⌘ toggles, ⇧ extends), double-click
/// plays the list from that row, drag adds to a playlist (the whole selection), right-click opens the track menu.
/// Lazy: only visible rows are built. Put it inside a ScrollView.
struct TrackRowList: View {
    let indices: [Int]
    var scores: [Int: Double] = [:]
    var showRegion = false
    var space: String
    /// Names the queue in the player bar.
    var label: String? = nil
    @Binding var selection: Set<String>
    @Binding var anchor: String?

    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player

    var body: some View {
        let browse = BrowseModel.shared
        let regions = browse.regions(library, space: space)
        let sp = library.spaces[space]
        let tracks = library.tracks(indices: indices)
        let playing = player.currentID
        LazyVStack(spacing: 0) {
            ForEach(tracks) { t in
                let c = sp.flatMap { $0.c.indices.contains(t.index) ? $0.c[t.index] : nil }
                TrackRow(track: t,
                         dot: c.map { Tokens.paletteColor(regions.slot(cluster: $0)) } ?? Tokens.faint,
                         region: showRegion ? c.map { regions.name(cluster: $0) } : nil,
                         score: scores[t.index],
                         playing: t.id == playing,
                         selected: selection.contains(t.id),
                         onClick: { click(t, in: tracks) },
                         onPlay: { LibraryActions(model: model).play(t, in: tracks, label: label) },
                         dragIDs: { selection.contains(t.id) ? tracks.map(\.id).filter(selection.contains) : [t.id] },
                         menu: {
                             LibraryActions(model: model).menu(selection.contains(t.id) ? tracks.map(\.id).filter(selection.contains) : [t.id])
                         })
            }
        }
    }

    private func click(_ t: Track, in tracks: [Track]) {
        let mods = NSEvent.modifierFlags
        if mods.contains(.command) {
            if selection.contains(t.id) { selection.remove(t.id) } else { selection.insert(t.id) }
            anchor = t.id
        } else if mods.contains(.shift), let a = anchor, let i = tracks.firstIndex(where: { $0.id == a }),
                  let j = tracks.firstIndex(where: { $0.id == t.id }) {
            selection.formUnion(tracks[min(i, j)...max(i, j)].map(\.id))
        } else {
            selection = [t.id]; anchor = t.id
        }
    }
}

struct TrackRow: View {
    let track: Track
    let dot: Color
    var region: String?
    var score: Double?
    let playing: Bool
    let selected: Bool
    let onClick: () -> Void
    let onPlay: () -> Void
    let dragIDs: () -> [String]
    let menu: () -> [TrackMenuItem]
    @Environment(LibraryStore.self) private var library
    @State private var hover = false
    @State private var practiceMode = PracticeMode.shared.enabled

    var body: some View {
        HStack(spacing: Tokens.s2) {
            Circle().fill(dot).frame(width: 7, height: 7).shadow(color: dot.opacity(0.7), radius: 3)
            if playing { Image(systemName: "speaker.wave.2.fill").font(.system(size: 9)).foregroundStyle(Tokens.sign) }
            // Title · artist first; the region name takes what's left (Map agent: QA 33).
            (Text(track.displayTitle).foregroundStyle(playing ? Tokens.hi : Tokens.text)
             + Text("  ·  \(track.artist)").foregroundStyle(Tokens.muted))
                .font(Typo.body(12.5)).lineLimit(1).truncationMode(.tail)
                .layoutPriority(1)
            Spacer(minLength: 0)
            if let region {
                // [fixlib] The region name whole, or its first part ("Electronic" of "Electronic · Drum & Bass"),
                // never a stub like "Electroni…" (QA bug 11): it is short, so it is laid out before the title.
                ViewThatFits(in: .horizontal) {
                    Text(region).fixedSize()
                    Text(region.components(separatedBy: " · ").first ?? region).fixedSize()
                    Text(region).lineLimit(1).truncationMode(.tail)
                }
                .font(Typo.small).foregroundStyle(Tokens.faint)
                .frame(maxWidth: 170, alignment: .trailing)
                .layoutPriority(2)
                .help(region)
            }
            if let score {
                ZStack(alignment: .leading) {
                    Rectangle().fill(Tokens.tint(0.08))
                    Rectangle().fill(Tokens.sign).frame(width: 56 * max(0.04, min(score, 1)))
                }
                .frame(width: 56, height: 3)
                .tip(L("match") + " \(Int((score * 100).rounded()))%")
            }
            Text(practiceMode ? PracticeMode.placeholder : (track.bpm.map(String.init) ?? "")).font(Typo.mono(11)).foregroundStyle(Tokens.muted).frame(width: 30, alignment: .trailing)
            Button { library.toggleLike(track.id) } label: {
                Image(systemName: track.liked ? "heart.fill" : "heart").font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(track.liked ? Tokens.sign : Tokens.faint.opacity(hover ? 1 : 0.5))
                    .frame(width: 20, height: 20).contentShape(Rectangle())
            }
            .buttonStyle(.plain).tip(track.liked ? Strings.libUnlike : L("like"), key: "⌘L")
            AddToPlaylistButton(ids: { dragIDs() })
                .frame(width: 20)
                .opacity(hover || selected ? 1 : 0)
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: Tokens.rowHeight + 2)
        .background(selected ? Tokens.selection : playing ? Tokens.sign.opacity(0.1) : hover ? Tokens.hover : .clear)
        .overlay(alignment: .leading) { if selected || playing { Rectangle().fill(Tokens.sign).frame(width: 2) } }
        .overlay(alignment: .bottom) { Rectangle().fill(Tokens.lineSoft).frame(height: 1) }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .gesture(TapGesture(count: 2).onEnded { onPlay() })
        .simultaneousGesture(TapGesture().onEnded { onClick() })
        .onDrag { TrackDrag.provider(ids: dragIDs()) }
        .contextMenu { LazyMenuItems(build: menu) }
        .onReceive(NotificationCenter.default.publisher(for: PracticeMode.changedNotification)) { _ in
            practiceMode = PracticeMode.shared.enabled
        }
        .help(Strings.libRowHint)
    }
}
