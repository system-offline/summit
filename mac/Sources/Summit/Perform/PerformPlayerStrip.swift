import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// The shell's bottom bar while Perform is open (replaces the normal player bar there, see `PlayerBar`): both decks'
/// title and time left, and a note that the normal player is paused. Only discrete state is observed (track ids,
/// playing, audio on); the times are AppKit labels fed by Perform's display link, so the shell never re-renders per frame.
struct PerformPlayerStrip: View {
    @Environment(LibraryStore.self) private var library
    private let model = PerformModel.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s4) {
            deck(0)
            Hairline(.vertical).frame(height: 18)
            deck(1)
            Spacer(minLength: Tokens.s2)
            HStack(spacing: 6) {
                Image(systemName: "pause.circle").font(.system(size: 11)).foregroundStyle(Tokens.faint)
                Text(model.audioOn ? PerfS.stripLive : PerfS.stripOff).font(Typo.body(11)).foregroundStyle(Tokens.faint)
                    .lineLimit(1).truncationMode(.tail)
            }
            .layoutPriority(-1)
            .help(PerfS.stripHelp)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: Self.height)
        .frame(maxWidth: .infinity)
        .background(Tokens.panel)
    }

    static let height: CGFloat = 36

    private func deck(_ d: Int) -> some View {
        let t = model.trackIDs[d].flatMap { library.track(id: $0) }
        let state = model.decks[d]
        let loading = model.loadingIDs[d] != nil
        return HStack(spacing: Tokens.s2) {
            Text(performDeckLetter(d)).font(Typo.display(11)).foregroundStyle(performDeckColor(d)).frame(width: 12)
            Image(systemName: state.playing ? "play.fill" : "pause.fill")
                .font(.system(size: 8, weight: .bold))
                .foregroundStyle(state.playing ? performDeckColor(d) : Tokens.faint)
                .opacity(t == nil ? 0 : 1)
            if let t {
                (Text(t.title).foregroundStyle(Tokens.hi) + Text(t.artist.isEmpty ? "" : "  " + t.artist).foregroundStyle(Tokens.muted))
                    .font(Typo.body(12)).lineLimit(1).truncationMode(.tail)
                PerformLiveText(model: model, size: 11, align: .right) { m in
                    let deck = m.decks[d]
                    let left = (deck.duration - m.playhead[d]) / max(deck.rate, 0.01)
                    let warn = deck.playing && left < 30
                    return ("-" + PerformTimeText.short(deck.loaded ? left : 0), warn ? NSColor(Tokens.danger) : NSTokens.muted)
                }
                .frame(width: 46, height: 14)
                .help(PerfS.remainingHelp)
            } else {
                Text(loading ? PerfS.loading : PerfS.emptyDeck).font(Typo.body(12)).foregroundStyle(Tokens.faint).lineLimit(1)
            }
        }
        .frame(maxWidth: 420, alignment: .leading)
    }
}
