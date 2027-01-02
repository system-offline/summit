import PerformEngine
import SummitUI
import SwiftUI

/// [fidelity] Ledger colours: quiet when clean, amber / red when something costs quality.
enum FidColor {
    static let amber = Color(hex: 0xFFC24A)
    static func of(_ level: String) -> Color {
        switch level {
        case "red": return Tokens.danger
        case "amber": return amber
        default: return Tokens.faint
        }
    }
}

/// The status dot on a deck header (Rail style: flat, no chrome). Click → the "why" popover.
struct FidelityDeckDot: View {
    let d: Int
    @State private var fid = FidelityModel.shared
    @State private var open = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = fid.deck(d)
        let level = deck?.loaded == true ? deck?.level ?? "info" : "info"
        let top = deck?.items.first.map { FidS.line($0, source: deck?.source).title }
        Button { open.toggle() } label: {
            ZStack {
                Circle().fill(FidColor.of(level).opacity(level == "info" ? 0.45 : 1)).frame(width: 7, height: 7)
                if fid.analysing[d] {
                    Circle().stroke(Tokens.muted.opacity(0.6), lineWidth: 1).frame(width: 11, height: 11)
                }
            }
            .frame(width: 16, height: 22)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(FidS.dotHelp(level, top))
        .accessibilityLabel(FidS.title + " " + level)
        .framedPopover("fidelity deck", isPresented: $open) { FidelityDeckPopover(d: d).frame(width: 440) }
        .onAppear { fid.start() }
        .uiAnchor("perf.fidelity.\(d)")
    }
}

/// One ranked line: number first, then the plain explanation, then the suggestion.
struct FidelityLineView: View {
    let item: FidelityItem
    var source: FidelitySource?
    var prefix: String?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let l = FidS.line(item, source: source)
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle().fill(FidColor.of(item.level)).frame(width: 6, height: 6).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }
            VStack(alignment: .leading, spacing: 2) {
                Text((prefix.map { $0 + "  " } ?? "") + l.title)
                    .font(Typo.body(12, .semibold)).foregroundStyle(item.level == "info" ? Tokens.muted : Tokens.hi)
                    .fixedSize(horizontal: false, vertical: true)
                if !l.why.isEmpty {
                    Text(l.why).font(Typo.body(11)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
                if let f = l.fix, item.level != "info" {
                    Text("→ " + f).font(Typo.body(11)).foregroundStyle(Tokens.cyan).fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
            Text(String(format: "%.2f", item.score)).font(Typo.mono(9.5)).foregroundStyle(Tokens.muted)
                .help(FidS.rankHelp)
        }
    }
}

struct FidelityDeckPopover: View {
    let d: Int
    @State private var fid = FidelityModel.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = fid.deck(d)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(FidS.deckTitle(d)).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi)
            if let deck, deck.loaded {
                let costs = deck.items.filter { $0.level != "info" }
                let infos = deck.items.filter { $0.level == "info" }
                if costs.isEmpty {
                    Text(FidS.clean).font(Typo.body(11.5)).foregroundStyle(Tokens.green)
                }
                ForEach(costs, id: \.self) { FidelityLineView(item: $0, source: deck.source) }
                if !infos.isEmpty {
                    Hairline(color: Tokens.lineSoft)
                    Text(FidS.info).labelStyle(8.5, tracking: 1)
                    ForEach(infos, id: \.self) { FidelityLineView(item: $0, source: deck.source) }
                }
                Hairline(color: Tokens.lineSoft)
                sourceBlock(deck)
                Hairline(color: Tokens.lineSoft)
                row(FidS.meters, FidS.channelPeak(deck))
                if let m = fid.ledger?.master {
                    row(FidS.chain, FidS.chainLine(file: deck.fileRate > 0 ? deck.fileRate : nil, engine: m.engineRate, device: m.deviceRate))
                }
            } else {
                Text(FidS.empty).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Text(FidS.rankHelp).font(Typo.body(10)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .padding(Tokens.s3)
        .onAppear { fid.popoverOpened() }
        .onDisappear { fid.popoverClosed() }
        .onExitCommand { NSApp.keyWindow?.performClose(nil) }
    }

    @ViewBuilder private func sourceBlock(_ deck: FidelityDeck) -> some View {
        HStack {
            Text(FidS.source).labelStyle(8.5, tracking: 1)
            Spacer()
            if fid.analysing[d] {
                ProgressView().controlSize(.mini)
            } else {
                Button(FidS.remeasure) { fid.remeasure(d) }.buttonStyle(FlatButtonStyle(.ghost, compact: true))
            }
        }
        if fid.analysing[d] {
            Text(FidS.analysing).font(Typo.body(11)).foregroundStyle(Tokens.muted)
        }
        if let s = deck.source {
            Text(FidS.sourceSummary(s)).font(Typo.mono(11)).foregroundStyle(Tokens.text)
            Text(FidS.sourceBand(s)).font(Typo.mono(11)).foregroundStyle(Tokens.text)
            if let n = FidS.transcode(s) { Text(n).font(Typo.body(11)).foregroundStyle(FidColor.amber).fixedSize(horizontal: false, vertical: true) }
            Text(FidS.sourcePeaks(s)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Text(fid.measuredMs[d].map(FidS.measuredIn) ?? FidS.fromLibrary).font(Typo.body(10)).foregroundStyle(Tokens.muted)
        } else if let e = fid.sourceError[d] {
            Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func row(_ k: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(k).labelStyle(8.5, tracking: 1).frame(width: 84, alignment: .leading)
            Text(v).font(Typo.mono(10.5)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// The master-section line under the mixer: dot + true peak + LUFS-S; click → the master "why".
struct FidelityMasterLine: View {
    var compact = false
    @State private var fid = FidelityModel.shared
    @State private var open = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Button { open.toggle() } label: {
            HStack(spacing: 6) {
                let m = fid.ledger?.master
                Circle().fill(FidColor.of(m?.level ?? "info").opacity((m?.level ?? "info") == "info" ? 0.45 : 1)).frame(width: 6, height: 6)
                Text(FidS.masterWord.uppercased()).font(Typo.label(8)).tracking(1).foregroundStyle(Tokens.muted)
                Text(m.map(FidS.masterLine) ?? "— dBTP · — LUFS-S").font(Typo.mono(compact ? 9 : 10)).foregroundStyle(Tokens.muted)
                    .lineLimit(1).truncationMode(.tail)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(FidS.masterLineHelp)
        .popover(isPresented: $open, arrowEdge: .top) { FidelityMasterPopover().frame(width: 440) }
        .onAppear { fid.start() }
        .uiAnchor("perf.fidelity.master")
    }
}

struct FidelityMasterPopover: View {
    @State private var fid = FidelityModel.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(FidS.masterTitle).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi)
            if let m = fid.ledger?.master {
                let costs = m.items.filter { $0.level != "info" }
                if costs.isEmpty { Text(FidS.masterClean).font(Typo.body(11.5)).foregroundStyle(Tokens.green) }
                ForEach(costs, id: \.self) { FidelityLineView(item: $0) }
                // the decks' worst lines, so the master view answers "what is the weakest link overall"
                let deckWorst = (fid.ledger?.decks ?? []).filter(\.loaded).compactMap { d in d.items.first.map { (d, $0) } }.filter { $0.1.level != "info" }
                if !deckWorst.isEmpty {
                    Hairline(color: Tokens.lineSoft)
                    ForEach(deckWorst, id: \.0.deck) { d, it in FidelityLineView(item: it, source: d.source, prefix: performDeckLetter(d.deck)) }
                }
                let infos = m.items.filter { $0.level == "info" }
                if !infos.isEmpty {
                    Hairline(color: Tokens.lineSoft)
                    ForEach(infos, id: \.self) { FidelityLineView(item: $0) }
                }
                Hairline(color: Tokens.lineSoft)
                Text(FidS.metersLine(m)).font(Typo.mono(10.5)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
                Text(FidS.chainLine(file: nil, engine: m.engineRate, device: m.deviceRate)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
            } else {
                Text(PerfS.audioOffHint).font(Typo.body(11.5)).foregroundStyle(Tokens.muted)
            }
            Text(FidS.rankHelp).font(Typo.body(10)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .padding(Tokens.s3)
        .onAppear { fid.popoverOpened() }
        .onDisappear { fid.popoverClosed() }
    }
}

/// The recording's fidelity report (Recordings, an open row).
struct FidelityReportView: View {
    let report: FidelityReport
    var seek: ((Double) -> Void)?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 4) {
            Text(FidS.reportTitle).labelStyle(8.5, tracking: 1)
            Text(FidS.reportSummary(report)).font(Typo.mono(10.5)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
            if report.worst.isEmpty {
                Text(FidS.reportClean).font(Typo.body(11)).foregroundStyle(Tokens.green)
            } else {
                Text(FidS.reportWorst).font(Typo.body(10)).foregroundStyle(Tokens.muted)
                ForEach(report.worst, id: \.self) { m in
                    Button { seek?(m.t) } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(FidS.at(m.t) + (m.end - m.t >= 1 ? "–" + FidS.at(m.end) : "")).font(Typo.mono(10.5)).foregroundStyle(Tokens.cyan)
                                .frame(width: 78, alignment: .leading)
                            Circle().fill(FidColor.of(m.level)).frame(width: 6, height: 6)
                            Text((m.deck.map { performDeckLetter($0) + "  " } ?? "") + FidS.line(m.item, report: true).title)
                                .font(Typo.body(11)).foregroundStyle(Tokens.text).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(seek == nil)
                }
            }
        }
    }
}
