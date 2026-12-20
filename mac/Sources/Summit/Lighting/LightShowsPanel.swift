import SummitKit
import SummitUI
import SwiftUI

/// Every track's light-show state: imported SoundSwitch script / generated / script available in SoundSwitch / none.
/// Bulk "Import from SoundSwitch", "Generate…" for the selection, inline progress per track.
struct LightShowsPanel: View {
    var narrow: Bool
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @AppStorage("light.filter") private var filter = LightShowFilter.withLights
    @State private var query = ""
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let rows = self.rows
        VStack(alignment: .leading, spacing: 0) {
            header
            Hairline(color: Tokens.lineSoft)
            importBar
            LightSyncBatchBar()   // [dropsync] shows with a drop off the music, Realign shows
            Segmented(selection: $filter, options: LightShowFilter.allCases.map { ($0, $0.title(counts)) }, compact: true)
                .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s2)
            FlatSearchField(L("light.search", en: "Filter tracks", ja: "曲を絞り込む"), text: $query)
                .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
            Hairline()
            if rows.isEmpty {
                empty.frame(maxHeight: .infinity)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(rows, id: \.id) { t in
                                LightShowRow(track: t, selected: m.selectedID == t.id)
                                    .id(t.id)
                            }
                        }
                    }
                    .onAppear { if let s = m.selectedID { proxy.scrollTo(s, anchor: .center) } }
                }
                .uiAnchor("light.shows.list")
            }
            Hairline()   // [blocks2] blocks 19–20 in the room (LightBlocks2.swift)
            LB2PerceptionTest().padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
                .uiAnchor("light.perception")
        }
        .background(Tokens.panel.opacity(0.35))
    }

    private var counts: [LightShowFilter: Int] {
        let withLights = m.shows.count
        let ss = m.ssAvailable.count
        let none = max(0, library.tracks.count - withLights)
        return [.withLights: withLights, .soundswitch: ss, .none: none, .all: library.tracks.count]
    }

    private var rows: [Track] {
        var base: [Track]
        switch filter {
        case .withLights: base = library.tracks.filter { m.shows[$0.id] != nil || m.jobs[$0.id] != nil }
        case .soundswitch: base = library.tracks.filter { m.ssAvailable.contains($0.id) }
        case .none: base = library.tracks.filter { m.shows[$0.id] == nil }
        case .all: base = library.tracks
        }
        if !query.isEmpty {
            let hits = Set(library.filter(query))
            base = base.filter { hits.contains($0.index) }
        }
        return base.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
    }

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.shows", en: "Light shows", ja: "ライトショー")).labelStyle(11, color: Tokens.text)
            Text("\(m.shows.count)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
            Spacer()
            if let g = m.generateProgress {
                ProgressView(value: Double(g.done), total: Double(max(1, g.total))).controlSize(.small).tint(Tokens.violet).frame(width: 60)
                Text("\(g.done)/\(g.total)").font(Typo.mono(10)).foregroundStyle(Tokens.muted)
                IconButton("xmark", size: 10, help: L("light.gen.stop", en: "Stop after this track", ja: "この曲の後で止める")) { m.cancelGenerating() }
            } else {
                let sel = selectionIDs
                Button { m.askGenerate(sel) } label: {
                    Label(L("light.generate", en: "Generate…", ja: "生成…"), systemImage: "light.beacon.max")
                }
                .buttonStyle(FlatButtonStyle(.primary, compact: true))
                .disabled(sel.isEmpty)
                .fixedSize()
                .help(L("light.generate.help", en: "Make a light show for the selected track (style and options)", ja: "選んだ曲のライトショーを作ります（スタイルとオプション）"))
                SVPMakeButton(ids: sel)   // [video] Make show video…
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
    }

    private var selectionIDs: [String] { m.selectedID.map { [$0] } ?? [] }

    /// SoundSwitch: how many scripts are waiting, one-click bulk import with progress.
    @ViewBuilder private var importBar: some View {
        let waiting = m.ssAvailable.filter { m.shows[$0] == nil }.count
        HStack(spacing: Tokens.s2) {
            Image(systemName: "square.and.arrow.down").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
            if let p = m.importProgress {
                VStack(alignment: .leading, spacing: 3) {
                    Text(L("light.ss.importing", en: "Importing from SoundSwitch… {d} of {n}", ja: "SoundSwitch から取り込み中… {d}/{n}", ["d": p.done, "n": p.total]))
                        .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                    ProgressView(value: Double(p.done), total: Double(max(1, p.total))).controlSize(.small).tint(Tokens.cyan)
                }
                IconButton("xmark", size: 10, help: L("light.ss.stop", en: "Stop importing", ja: "取り込みを止める")) { m.cancelImport() }
            } else if m.ssProject == nil && m.showsLoaded {
                Text(L("light.ss.noProject", en: "No SoundSwitch project found on this Mac", ja: "この Mac に SoundSwitch のプロジェクトがありません"))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2)
                Spacer()
            } else {
                Text(waiting > 0
                     ? L("light.ss.waiting", en: "{n} SoundSwitch scripts not imported yet", ja: "未取り込みの SoundSwitch スクリプト {n} 件", ["n": waiting])
                     : L("light.ss.all", en: "{n} SoundSwitch scripts, all imported", ja: "SoundSwitch スクリプト {n} 件、すべて取り込み済み", ["n": m.ssAvailable.count]))
                    .font(Typo.small).foregroundStyle(waiting > 0 ? Tokens.text : Tokens.muted).lineLimit(2)
                    .help(m.ssProject ?? "")
                Spacer(minLength: 4)
                if waiting > 0 {
                    Button { m.importSoundSwitch() } label: { Text(L("light.ss.import", en: "Import", ja: "取り込む")) }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                        .help(L("light.ss.import.help", en: "Copy your SoundSwitch scripts into Summit as light shows (SoundSwitch's files are only read)",
                                ja: "SoundSwitch のスクリプトを Summit のライトショーとして取り込みます（SoundSwitch のファイルは読むだけ）"))
                }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
    }

    @ViewBuilder private var empty: some View {
        switch filter {
        case .withLights:
            EmptyState(L("light.empty.title", en: "No light shows yet", ja: "ライトショーはまだありません"), symbol: "light.beacon.max",
                       message: m.ssAvailable.isEmpty
                        ? L("light.empty.msg", en: "Right-click any track (here, in Library or Perform) and choose Generate Light Show. It takes about a second.",
                            ja: "曲を右クリック（ここ・ライブラリ・パフォーム）して「ライトショーを生成」を選んでください。約 1 秒で完成します。")
                        : L("light.empty.msgSS", en: "Import your SoundSwitch scripts above, or right-click any track and choose Generate Light Show.",
                            ja: "上で SoundSwitch のスクリプトを取り込むか、曲を右クリックして「ライトショーを生成」を選んでください。"),
                       actionTitle: m.ssAvailable.isEmpty ? nil : L("light.ss.import", en: "Import", ja: "取り込む")) { m.importSoundSwitch() }
        default:
            EmptyState(L("light.empty.none", en: "Nothing here", ja: "該当なし"), symbol: "line.3.horizontal.decrease",
                       message: query.isEmpty ? "" : L("light.empty.query", en: "No track matches “{q}”.", ja: "「{q}」に一致する曲はありません。", ["q": query]))
        }
    }
}

enum LightShowFilter: String, CaseIterable {
    case withLights, soundswitch, none, all
    @MainActor func title(_ c: [LightShowFilter: Int]) -> String {
        let n = c[self].map { " \($0)" } ?? ""
        switch self {
        case .withLights: return L("light.f.with", en: "Shows", ja: "あり") + n
        case .soundswitch: return "SoundSwitch" + n
        case .none: return L("light.f.none", en: "None", ja: "なし")
        case .all: return L("light.f.all", en: "All", ja: "すべて")
        }
    }
}

/// One track: state mark, title / artist, state, inline progress. Click selects (timeline), double-click loads it on a
/// free deck, right-click = the track menu (with the Lighting items), drag to a deck or playlist.
struct LightShowRow: View {
    let track: Track
    let selected: Bool
    @Environment(AppModel.self) private var app
    @State private var hover = false
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let state = m.shows[track.id]
        let avail = m.ssAvailable.contains(track.id)
        let job = m.jobs[track.id]
        HStack(spacing: Tokens.s2) {
            mark(state, avail: avail)
                .frame(width: 16)
            VStack(alignment: .leading, spacing: 1) {
                Text(track.title).font(Typo.body(12.5, selected ? .semibold : .regular))
                    .foregroundStyle(selected ? Tokens.hi : Tokens.text).lineLimit(1)
                Text(track.artist).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s1)
            if let d = PerformModel.shared.trackIDs.firstIndex(of: track.id) {
                Text(performDeckLetter(d)).font(Typo.label(9)).foregroundStyle(performDeckColor(d))
                    .help(L("light.onDeck", en: "On deck {d}", ja: "デッキ {d} にロード中", ["d": performDeckLetter(d)]))
            }
            if let job {
                Text("\(Int((job.progress * 100).rounded()))%").font(Typo.mono(10)).foregroundStyle(Tokens.violet)
            } else {
                if state == nil, let e = m.importErrors[track.id] {
                    Text(L("light.st.failed", en: "Import failed", ja: "取り込み失敗")).font(Typo.small)
                        .foregroundStyle(Tokens.danger).lineLimit(1).help(e)
                } else {
                    Text(LightNames.state(state, available: avail)).font(Typo.small)
                        .foregroundStyle(state == nil ? Tokens.faint : Tokens.muted).lineLimit(1)
                }
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
        .background(selected ? Tokens.selection : hover ? Tokens.tint(0.04) : .clear)
        .overlay(alignment: .bottom) {
            if let job {
                GeometryReader { g in
                    Rectangle().fill(Tokens.violet).frame(width: g.size.width * job.progress, height: 2)
                }
                .frame(height: 2)
            } else {
                Hairline(color: Tokens.lineSoft)
            }
        }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2) { PerformModel.shared.loadToFreeDeck(track.id, play: true) }
        .simultaneousGesture(TapGesture().onEnded { m.selectedID = track.id })
        .onDrag { TrackDrag.provider(ids: [track.id]) }
        .trackContextMenu([track.id])
        .help(L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate",
                ja: "クリックでショー表示・ダブルクリックで空きデッキにロード・右クリックで生成"))
    }

    @ViewBuilder private func mark(_ s: LightShowState?, avail: Bool) -> some View {
        switch s {
        case .soundswitch:
            Image(systemName: "light.beacon.max.fill").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
                .help(L("light.st.ss", en: "SoundSwitch script", ja: "SoundSwitch スクリプト"))
        case .generated, .other:
            Image(systemName: "light.beacon.max.fill").font(.system(size: 11)).foregroundStyle(Tokens.violet)
                .help(L("light.st.genHelp", en: "Generated by Summit", ja: "Summit が生成"))
        case nil:
            if avail {
                Image(systemName: "square.and.arrow.down").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    .help(L("light.st.avail", en: "Script in SoundSwitch", ja: "SoundSwitch にあり"))
            } else {
                Circle().stroke(Tokens.faint, lineWidth: 1).frame(width: 6, height: 6)
            }
        }
    }
}
