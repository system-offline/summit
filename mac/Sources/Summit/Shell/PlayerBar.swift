import SummitKit
import SummitUI
import SwiftUI

/// Now playing: art, title / artist, like · transport + scrubber · volume.
/// On Perform the decks are the only audio: a slim strip with both decks replaces this bar (`PerformPlayerStrip`).
struct PlayerBar: View {
    @Environment(Router.self) private var router

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if router.screen == .perform || router.screen == .lighting { PerformPlayerStrip() } else { ShellPlayerBar() }   // Lighting plays the decks too
    }
}

struct ShellPlayerBar: View {
    @Environment(PlayerStore.self) private var player
    @Environment(LibraryStore.self) private var library
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let t = player.current
        HStack(spacing: Tokens.s4) {
            // Left: what's playing.
            HStack(spacing: Tokens.s3) {
                Art(id: t?.id, size: 44)
                VStack(alignment: .leading, spacing: 2) {
                    Text(t?.title ?? L("np.none", en: "Nothing playing")).font(Typo.body(13, .medium)).foregroundStyle(t == nil ? Tokens.faint : Tokens.hi).lineLimit(1)
                    Text(t?.artist ?? L("player.dblClickToPlay", en: "Double-click a track to play it")).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    if let t { facts(t) }
                }
                .contentShape(Rectangle())
                .onTapGesture(count: 2) { if let t { router.go(.map, "track:\(t.index)") } }
                .tip(t.map { _ in L("np.goTo", en: "Double-click: show on the map · right-click: more") })
                .summitContextMenu { [model] in t.map { model.trackMenu([$0.id]) } ?? [] }   // [akshell] native menu, built at open
                if let t {
                    IconButton(t.liked ? "heart.fill" : "heart", size: 12, active: t.liked, help: (t.liked ? L("tm.unlike", en: "Unlike") : L("like")) + "  (⌘L)") {
                        library.toggleLike(t.id)
                    }
                    // [akshell] native NSMenu built when clicked (a SwiftUI Menu evaluated its items with the bar)
                    ShellAddToPlaylistButton { [model] in model.addToPlaylistSubmenu([t.id]) }
                        .tip(L("addToPl").replacingOccurrences(of: "＋ ", with: ""))
                }
            }
            .frame(minWidth: 180, maxWidth: 320, alignment: .leading)
            .layoutPriority(1)

            // Centre: transport + scrubber.
            VStack(spacing: 2) {
                HStack(spacing: Tokens.s3) {
                    IconButton("backward.fill", size: 12, help: "Previous  (⌘←)") { player.previous() }.disabled(t == nil)
                    PlayButton()
                    IconButton("forward.fill", size: 12, help: "Next  (⌘→)") { player.next() }.disabled(!player.hasNext)
                }
                ScrubberRow()
            }
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity)

            // Right: queue + volume.
            HStack(spacing: Tokens.s2) {
                if let p = player.position, player.queue.count > 1 || player.queueLabel != nil {
                    VStack(alignment: .trailing, spacing: 1) {
                        if let l = player.queueLabel { Text(l).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1) }
                        Text("\(p + 1) / \(player.queue.count)").font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                    }
                    .frame(maxWidth: 120, alignment: .trailing)
                }
                Image(systemName: player.volume == 0 ? "speaker.slash" : "speaker.wave.2").font(.system(size: 11)).foregroundStyle(Tokens.muted)
                    .frame(width: 18)
                VolumeSlider()
            }
            .frame(minWidth: 140, maxWidth: 260, alignment: .trailing)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: Tokens.playerBarHeight)
        .background(Tokens.panel)
    }
}

extension ShellPlayerBar {
    /// BPM · key · FORMAT
    func facts(_ t: Track) -> some View {
        let parts = [t.bpm.map { "\($0) BPM" }, t.key, t.ext.isEmpty ? nil : t.ext.uppercased()].compactMap { $0 }
        return Text(parts.joined(separator: " · ")).font(Typo.mono(10)).foregroundStyle(Tokens.faint).lineLimit(1)
    }
}

struct PlayButton: View {
    @Environment(PlayerStore.self) private var player
    @State private var hover = false
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Button { player.toggle() } label: {
            Image(systemName: player.isPlaying ? "pause.fill" : "play.fill")
                .font(.system(size: 13, weight: .bold))
                .foregroundStyle(Tokens.ink)
                .frame(width: 30, height: 30)
                .background(Circle().fill(hover ? Tokens.hi : Tokens.tube))
                .shadow(color: Tokens.sign.opacity(hover ? 0.9 : 0.5), radius: hover ? 10 : 6)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .tip(player.isPlaying ? "Pause" : "Play", key: "Space")
        .disabled(player.queue.isEmpty)
    }
}

/// Only this view reads the clock, so the rest of the bar doesn't re-render while playing.
struct ScrubberRow: View {
    @Environment(PlayerStore.self) private var player
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let c = player.clock
        HStack(spacing: Tokens.s2) {
            Text(Track.format(seconds: c.time)).font(Typo.mono(10)).foregroundStyle(Tokens.muted).frame(width: 40, alignment: .trailing)
            Scrubber(progress: c.progress) { player.seek(fraction: $0) }
            Text(Track.format(seconds: c.duration)).font(Typo.mono(10)).foregroundStyle(Tokens.muted).frame(width: 40, alignment: .leading)
        }
        .opacity(player.current == nil ? 0.4 : 1)
    }
}

struct VolumeSlider: View {
    @Environment(PlayerStore.self) private var player
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        @Bindable var player = player
        Fader(value: $player.volume, range: 0...1, defaultValue: 0.8, vertical: false, length: 96, help: "Volume  (⌘↑ / ⌘↓)")
    }
}

/// [akshell] "+" next to the track: pops the Add to Playlist menu (native NSMenu, built at the click).
struct ShellAddToPlaylistButton: NSViewRepresentable {
    let item: @MainActor () -> TrackMenuItem
    func makeNSView(context: Context) -> NSButton {
        let b = PopButton()
        b.isBordered = false
        b.image = NSImage(systemSymbolName: "plus", accessibilityDescription: L("addToPl").replacingOccurrences(of: "＋ ", with: ""))?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        b.contentTintColor = NSTokens.muted
        b.item = item
        return b
    }
    func updateNSView(_ b: NSButton, context: Context) { (b as? PopButton)?.item = item }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSButton, context: Context) -> CGSize? { CGSize(width: 16, height: 16) }

    final class PopButton: NSButton {
        var item: (@MainActor () -> TrackMenuItem)?
        override func mouseDown(with e: NSEvent) {
            guard let item else { return }
            let i = item()
            let items: [TrackMenuItem]
            if case .submenu(_, _, let children) = i { items = children } else { items = [i] }
            SummitMenu.popUp(items, in: self)
        }
    }
}
