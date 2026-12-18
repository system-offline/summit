import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Pro DJ Link tab: listen (passive) or simulate, the devices and players heard, which players the lighting follows,
/// and matching a player's track to the library.
struct CtlLinkView: View {
    let model: CtlModel
    let library: [Track]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Tokens.s3) {
                Text(CtlS.linkHelp).font(Typo.body(12)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                HStack {
                    let running = model.link?.running == true
                    if running {
                        PerformLED(on: true)
                        Text(model.link?.simulated == true ? CtlS.simulate : CtlS.listen).font(Typo.body(12, .medium))
                        FlatButton(CtlS.stop, icon: "stop.fill", compact: true) { model.stopLink() }
                    } else {
                        FlatButton(CtlS.listen, icon: "antenna.radiowaves.left.and.right", kind: .primary, compact: true) { model.startLink(simulate: false) }
                        FlatButton(CtlS.simulate, icon: "testtube.2", compact: true) { model.startLink(simulate: true) }
                        Text(CtlS.linkOff).font(Typo.body(11)).foregroundStyle(Tokens.faint)
                    }
                }
                Text(CtlS.encryption).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                if let l = model.link, l.running {
                    Hairline(color: Tokens.lineSoft)
                    counters(l)
                    if let errs = l.errors, !errs.isEmpty {
                        ForEach(errs, id: \.self) { Text($0).font(Typo.body(11)).foregroundStyle(Tokens.danger) }
                    }
                    Text(CtlS.devicesOnLink).labelStyle(9.5)
                    if l.devices.isEmpty { Text(CtlS.noPlayers).font(Typo.body(11)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true) }
                    ForEach(l.devices) { d in
                        HStack(spacing: 10) {
                            Text("\(d.number)").font(Typo.mono(11)).foregroundStyle(Tokens.tube).frame(width: 26, alignment: .leading)
                            Text(d.name).font(Typo.body(12)).frame(width: 160, alignment: .leading)
                            Text(d.kind).font(Typo.body(11)).foregroundStyle(Tokens.muted).frame(width: 70, alignment: .leading)
                            Text(d.ip).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                        }
                    }
                    Hairline(color: Tokens.lineSoft)
                    Text(CtlS.players).labelStyle(9.5)
                    ForEach(l.players) { p in player(p) }
                }
            }
            .padding(Tokens.s4)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func counters(_ l: ProLinkState) -> some View {
        let c = l.counters
        return Text("\(CtlS.packets): \(c?.packets ?? 0) · keep-alive \(c?.keepAlive ?? 0) · beat \(c?.beat ?? 0) · position \(c?.position ?? 0) · status \(c?.status ?? 0) · on-air \(c?.onAir ?? 0) · unreadable \(c?.short ?? 0)")
            .font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).textSelection(.enabled)
    }

    private func player(_ p: ProLinkPlayer) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 12) {
                Text("\(p.number)").font(Typo.mono(16)).foregroundStyle(Tokens.tube).frame(width: 26, alignment: .leading)
                VStack(alignment: .leading, spacing: 1) {
                    Text(p.name).font(Typo.body(12.5, .medium))
                    Text([p.playing ? CtlS.playing : CtlS.stopped, p.onAir.map { $0 ? CtlS.onAir : CtlS.offAir }].compactMap { $0 }.joined(separator: " · ") + " (\(p.playingSource))")
                        .font(Typo.body(10.5)).foregroundStyle(p.playing ? Tokens.green : Tokens.faint)
                }
                .frame(width: 170, alignment: .leading)
                Text(String(format: "%.2f BPM", p.bpm)).font(Typo.mono(12)).frame(width: 90, alignment: .leading)
                Text(String(format: "%+.2f%%", (p.pitch - 1) * 100)).font(Typo.mono(11)).foregroundStyle(Tokens.muted).frame(width: 64, alignment: .leading)
                HStack(spacing: 3) {
                    ForEach(1...4, id: \.self) { i in
                        Circle().fill(i == p.beatInBar && p.playing ? Tokens.sign : Tokens.faint.opacity(0.4)).frame(width: 7, height: 7)
                    }
                }
                if let pos = p.position {
                    Text(mmss(pos) + (p.trackLength.map { " / " + mmss($0) } ?? "")).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                }
                Spacer()
                Menu {
                    Button(CtlS.auto) { model.assign(deck: p.summitDeck ?? 0, player: nil) }
                    Button("A") { model.assign(deck: 0, player: p.number) }
                    Button("B") { model.assign(deck: 1, player: p.number) }
                } label: {
                    Text("\(CtlS.lightingDecks): \(p.summitDeck.map { $0 == 0 ? "A" : "B" } ?? "—")").font(Typo.body(11))
                }
                .menuStyle(.borderlessButton).fixedSize()
                FlatButton(CtlS.match, compact: true) { model.match(player: p, library: library) }
            }
            if let m = model.linkMatch[p.number] {
                let best = m.best.flatMap { b in library.first { $0.id == b.id } }
                HStack(spacing: 6) {
                    if let best { Text("\(best.artist) — \(best.title)").font(Typo.body(11, .medium)).foregroundStyle(m.confident ? Tokens.green : Tokens.text) }
                    if let b = m.best { Text(b.why.joined(separator: ", ")).font(Typo.body(10.5)).foregroundStyle(Tokens.faint) }
                    if let n = m.note { Text(n).font(Typo.body(10.5)).foregroundStyle(Tokens.muted) }
                }
                .padding(.leading, 38)
            }
        }
        .padding(.vertical, 4)
    }

    private func mmss(_ s: Double) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}
