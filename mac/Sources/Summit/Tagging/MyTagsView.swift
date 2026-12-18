import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// rekordbox My Tags coverage (read only): how many of the tracks you've DJ'd carry a My Tag, why (by source and by
/// My Tag column), and the played-but-untagged list to work through in rekordbox.
struct MyTagsView: View {
    @Bindable var m: TaggingModel
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        GeometryReader { g in
            let wide = g.size.width >= 980
            VStack(spacing: 0) {
                header
                Hairline(color: Tokens.lineSoft)
                if let d = m.tagging, d.error == nil {
                    if wide {
                        VStack(spacing: 0) {
                            bars(d, wide: true).padding(.horizontal, Tokens.s6).padding(.vertical, Tokens.s4)
                            Hairline()
                            HStack(alignment: .top, spacing: 0) {
                                ScrollView { breakdown(d).padding(Tokens.s6) }
                                    .frame(width: (g.size.width * 0.4).rounded())
                                Hairline(.vertical)
                                UntaggedList(m: m, d: d, scrolls: true)
                                    .padding(.horizontal, Tokens.s6).padding(.top, Tokens.s4)
                            }
                        }
                    } else {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 0) {
                                bars(d, wide: g.size.width >= 640).padding(.vertical, Tokens.s4)
                                Hairline()
                                breakdown(d).padding(.vertical, Tokens.s4)
                                Hairline()
                                UntaggedList(m: m, d: d, scrolls: false).padding(.vertical, Tokens.s4)
                            }
                            .padding(.horizontal, Tokens.s6)
                        }
                    }
                } else if let d = m.tagging, let err = d.error {
                    problem(err, hint: L("tgs.errHint"))
                } else if let err = m.taggingError {
                    problem(err, hint: nil)
                } else {
                    VStack(spacing: Tokens.s3) {
                        FlatBar(value: 0, height: 3, indeterminate: true).frame(width: 320)
                        Text(L("tgs.checking")).font(Typo.body(12)).foregroundStyle(Tokens.muted)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            Text(m.taggingBusy ? L("tgs.checking") : m.tagging.map { TG.readAt($0.at) } ?? "")
                .font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: Tokens.s2)
            CheckButton(busy: m.taggingBusy, title: L("tgs.check")) { Task { await m.loadTagging(refresh: true) } }
                .tip(L("tagging.checkTip", en: "Read rekordbox's library again (after tagging there)", ja: "rekordbox のライブラリを読み直す (タグ付け後に)"))
        }
        .padding(.horizontal, Tokens.s6).frame(height: 40)
    }

    private func problem(_ err: String, hint: String?) -> some View {
        VStack(spacing: Tokens.s3) {
            Image(systemName: "exclamationmark.triangle").font(.system(size: 24, weight: .light)).foregroundStyle(Tokens.danger)
            Text(err).font(Typo.body(13)).foregroundStyle(Tokens.danger).multilineTextAlignment(.center).textSelection(.enabled)
            if let hint { Text(hint).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center) }
            FlatButton(L("tgs.check"), kind: .primary) { Task { await m.loadTagging(refresh: true) } }
        }
        .frame(maxWidth: 460).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: the two headline numbers

    @ViewBuilder private func bars(_ d: RBTagging, wide: Bool) -> some View {
        let a = BigStat(kicker: L("tgs.tagged"), n: d.playedTagged, of: d.played, color: Tokens.green,
                        sub: L("tgs.taggedOf", ["n": d.playedTagged.grouped, "t": d.played.grouped]))
        let b = BigStat(kicker: L("tgs.played"), n: d.played, of: d.total, color: Tokens.sign,
                        sub: L("tgs.playedOf", ["n": d.played.grouped, "t": d.total.grouped]))
        if wide {
            HStack(alignment: .top, spacing: 0) {
                a.padding(.trailing, Tokens.s6)
                Hairline(.vertical)
                b.padding(.leading, Tokens.s6)
            }
            .fixedSize(horizontal: false, vertical: true)
        } else {
            VStack(alignment: .leading, spacing: Tokens.s4) { a; Hairline(color: Tokens.lineSoft); b }
        }
    }

    // MARK: the why view

    private func breakdown(_ d: RBTagging) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(L("tgs.why")).labelStyle(11, color: Tokens.tube, tracking: 2)
            SubHead(text: L("tgs.bySource"))
            ForEach(d.sources, id: \.key) { s in
                MeterRow(label: TG.src(s.key), n: s.playedTagged, of: s.played)
            }
            Text(d.sources.map { L("tgs.srcPlayed", ["x": TG.src($0.key), "n": $0.played.grouped, "t": $0.total.grouped]) }
                .joined(separator: " · "))
                .font(Typo.body(11.5)).foregroundStyle(Tokens.faint).padding(.bottom, Tokens.s2)
            SubHead(text: L("tgs.byCol"))
            if d.columns.isEmpty {
                Hint(text: L("tgs.noCols"))
            }
            ForEach(d.columns, id: \.name) { c in
                MeterRow(label: c.name, n: c.playedTagged, of: d.played, tip: L("tgs.colTags", ["n": c.tags]))
                Text(c.top.isEmpty ? L(c.tags > 0 ? "tgs.colUnused" : "tgs.colEmpty")
                     : c.top.prefix(6).map { "\($0.tag) \($0.n.grouped)" }.joined(separator: " · ") + (c.top.count > 6 ? " …" : ""))
                    .font(Typo.body(11.5)).foregroundStyle(Tokens.faint).padding(.bottom, Tokens.s2)
                    .help(c.top.map { "\($0.tag) \($0.n)" }.joined(separator: "\n"))
            }
            Hint(text: L("tgs.unplayed", ["n": (d.tagged - d.playedTagged).grouped, "t": d.tagged.grouped])).padding(.top, Tokens.s2)
            Hairline(color: Tokens.lineSoft).padding(.vertical, Tokens.s3)
            Hint(text: L("tgs.hint"))
        }
    }
}

/// "Played tracks with My Tags · 5.0% · 99 of 1,969 …" with a big bar.
struct BigStat: View {
    var kicker: String
    var n: Int
    var of: Int
    var color: Color
    var sub: String
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(kicker).labelStyle(10.5, color: Tokens.sign, tracking: 2)
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                Text(pctText(n, of)).font(Typo.body(34, .semibold)).foregroundStyle(Tokens.hi).monospacedDigit()
                    .fixedSize()
                Text(sub).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            FlatBar(value: frac(n, of), color: color, height: 8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Played, not tagged yet

private struct UntaggedList: View {
    @Bindable var m: TaggingModel
    var d: RBTagging
    var scrolls: Bool
    @Environment(PlayerStore.self) private var player
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(Router.self) private var router
    @Environment(ToastCenter.self) private var toasts
    @Environment(AppModel.self) private var app
    @State private var naming = false
    @State private var name = ""

    /// Summit track ids of the rows that are in Summit, in list order.
    private var playable: [String] { d.untagged.compactMap { $0.i.flatMap { library.track(at: $0)?.id } } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                Text(L("tgs.todo")).labelStyle(11, color: Tokens.tube, tracking: 2)
                Text(d.untaggedN.grouped).font(Typo.mono(11.5)).foregroundStyle(Tokens.muted)
                Spacer(minLength: Tokens.s2)
                if !d.untagged.isEmpty {
                    FlatButton(L("play").replacingOccurrences(of: "▶ ", with: ""), icon: "play.fill", kind: .primary, compact: true) {
                        player.play(ids: playable)
                    }
                    .disabled(playable.isEmpty)
                    .tip(L("tagging.playAllTip", en: "Play every listed track that's in Summit, most played first", ja: "Summit にある一覧の曲を再生回数の多い順に再生"))
                    FlatButton(L("savePlaylist"), icon: "text.badge.plus", compact: true) { name = L("tgs.plName"); naming = true }
                        .disabled(playable.isEmpty)
                }
            }
            Text(L("tgs.todoSub")).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).padding(.top, 2).padding(.bottom, Tokens.s2)
                .fixedSize(horizontal: false, vertical: true)
            Hairline(color: Tokens.lineSoft)
            if d.played == 0 {
                EmptyState(L("tgs.none"), symbol: "opticaldisc",
                           message: L("tagging.noneMsg", en: "Once you've played tracks in rekordbox (DJ play count 1 or more), the ones without a My Tag are listed here, most played first.",
                                      ja: "rekordbox で曲を再生すると (DJ 再生回数 1 以上)、マイタグの無い曲が再生回数の多い順にここに並びます。"))
                    .frame(minHeight: 200)
            } else if d.untagged.isEmpty {
                EmptyState(L("tgs.allDone"), symbol: "checkmark.seal",
                           message: L("tagging.allDoneMsg", en: "Nothing to do. New plays show up here when you come back from rekordbox.",
                                      ja: "やることはありません。新しく再生した曲は rekordbox から戻ったときにここに出ます。"))
                    .frame(minHeight: 200)
            } else if scrolls {
                ScrollView { rows }
            } else {
                rows
            }
        }
        .alert(L("savePlaylist"), isPresented: $naming) {
            TextField(L("playlistName"), text: $name)
            Button(TG.save) {
                let n = name.trimmingCharacters(in: .whitespaces)
                guard !n.isEmpty else { return }
                let ids = playable
                Task {
                    if let id = await playlists.create(name: n, ids: ids, announce: false) {
                        toasts.show(L("saved", ["x": n]), action: L("tagging.open", en: "Open", ja: "開く")) { router.go(.playlists, String(id)) }
                    }
                }
            }
            Button(L("cancel"), role: .cancel) {}
        }
    }

    private var rows: some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            let ids = playable
            ForEach(d.untagged) { u in
                UntaggedRow(u: u, track: u.i.flatMap { library.track(at: $0) }, playing: isPlaying(u)) {
                    guard let t = u.i.flatMap({ library.track(at: $0) }), let k = ids.firstIndex(of: t.id) else { return }
                    player.play(ids: ids, startAt: k)
                } goTo: {
                    if let t = u.i.flatMap({ library.track(at: $0) }) { router.go(.map, "track:\(t.index)") }
                }
                .contextMenu { menu(u) }
            }
            if d.untaggedN > d.untagged.count {
                Hint(text: L("tgs.more", ["n": d.untagged.count.grouped, "t": d.untaggedN.grouped])).padding(.vertical, Tokens.s2)
            }
        }
    }

    private func isPlaying(_ u: RBUntagged) -> Bool {
        guard let i = u.i, let t = library.track(at: i) else { return false }
        return player.currentID == t.id
    }

    /// The shared right-click track menu for rows that are in Summit; rows only rekordbox knows get the file and copy.
    @ViewBuilder private func menu(_ u: RBUntagged) -> some View {
        if let t = u.i.flatMap({ library.track(at: $0) }) {
            MenuItemsView(items: app.trackMenu([t.id], extra: [copyItem(u)]))
        } else {
            MenuItemsView(items: (!u.streaming && !u.path.isEmpty ? [TrackMenuItem.action(TG.showFinder, symbol: "folder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: u.path)])
            }] : []) + [copyItem(u)])
        }
    }

    /// rekordbox's title · artist as plain text (the shared Copy puts Summit's track on the clipboard).
    private func copyItem(_ u: RBUntagged) -> TrackMenuItem {
        .action(TG.copyTitle, symbol: "text.quote") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(u.artist.isEmpty ? u.title : "\(u.title) · \(u.artist)", forType: .string)
        }
    }
}

private struct UntaggedRow: View {
    var u: RBUntagged
    var track: Track?
    var playing: Bool
    var play: () -> Void
    var goTo: () -> Void
    @State private var hover = false

    var body: some View {
        HStack(spacing: Tokens.s2) {
            Image(systemName: playing ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 9))
                .foregroundStyle(playing ? Tokens.sign : hover && track != nil ? Tokens.tube : .clear)
                .frame(width: 14)
            (Text(u.title).foregroundStyle(playing ? Tokens.hi : track == nil ? Tokens.muted : Tokens.text)
             + Text(u.artist.isEmpty ? "" : "  ·  \(u.artist)").foregroundStyle(Tokens.muted))
                .font(Typo.body(12.5)).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: Tokens.s2)
            if track == nil {
                Text(L(u.streaming ? "tgs.stream" : "tgs.notInSummit")).font(Typo.label(9.5)).textCase(.uppercase).tracking(0.8)
                    .foregroundStyle(Tokens.faint)
                    .padding(.horizontal, 6).frame(height: 16)
                    .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(Tokens.line, lineWidth: 1))
            }
            Text(L(u.plays == 1 ? "tgs.play1" : "tgs.plays", ["n": u.plays.grouped])).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                .frame(minWidth: 64, alignment: .trailing)
        }
        .padding(.horizontal, Tokens.s1)
        .frame(height: Tokens.rowHeight)
        .background(playing ? Tokens.selection : hover && track != nil ? Tokens.hover : .clear)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2) { goTo() }
        .simultaneousGesture(TapGesture().onEnded { play() })
        .help(track == nil ? (u.path.isEmpty ? TG.notPlayable : u.path) : L("rowTip"))
    }
}
