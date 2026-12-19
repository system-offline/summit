import PerformEngine
import SummitUI
import SwiftUI

/// "Edit grid & cues…": BPM, beatgrid, tempo markers, key and cues of one track, with audition + metronome.
struct GridEditorView: View {
    @Bindable var model: GridEditorModel
    @State private var bpmText = ""
    @State private var markerBPMText = ""
    @State private var renaming: Int64?
    @State private var renameText = ""

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            if let e = model.error {
                Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Tokens.s4).padding(.vertical, 4)
            }
            if model.state.grid == nil && model.busy == nil {
                EmptyState(GES.noGridTitle, symbol: "metronome", message: GES.noGridBody, actionTitle: GES.analyseNow) { model.analyse() }
            } else {
                gridBar
                Hairline()
                if model.analyzedGrid != nil {   // [beatlab] which tracker made the grid, what it found, static fit
                    BeatlabGridWhyStrip(why: model.gridWhy, editingAnalysed: model.state.grid?.source == "analyzed")
                    Hairline()
                }
                GEZoomedWave(model: model).frame(minHeight: 120)
                    // [accents] faint ticks up into the waveform (under the ruler, over the sections strip)
                    .overlay { if model.accents.show { AMWaveTicks(model: model, accents: model.accents).padding(.top, 24).padding(.bottom, 16) } }
                if model.accents.show { AMLane(model: model, accents: model.accents) }
                AMLegendBar(model: model, accents: model.accents)
                Hairline()
                // [/accents]
                GEOverview(model: model).frame(height: 38)
                Hairline()
                HStack(alignment: .top, spacing: 0) {
                    cuePanel.frame(maxWidth: .infinity)
                    Hairline(.vertical)
                    keyPanel.frame(width: 250)
                }
                .frame(height: 230)
            }
        }
        .background(Tokens.bg)
        .foregroundStyle(Tokens.text)
        .onAppear { model.load(); syncBPMText() }
        .onChange(of: model.state.grid) { syncBPMText() }
        .onDisappear { model.close() }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(33))
                model.tick()
            }
        }
    }

    private func syncBPMText() { bpmText = model.bpm.map { String(format: "%.2f", $0) } ?? "" }

    // MARK: header

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 2) {
                Text(model.title.isEmpty ? GES.untitled : model.title).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
                Text(summary).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s2)
            if let b = model.busy {
                ProgressView().controlSize(.small)
                Text(b).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            IconButton("arrow.uturn.backward", help: GES.undo) { model.undo() }
                .disabled(!model.canUndo).keyboardShortcut("z", modifiers: .command)
            IconButton("arrow.uturn.forward", help: GES.redo) { model.redo() }
                .disabled(!model.canRedo).keyboardShortcut("z", modifiers: [.command, .shift])
            Hairline(.vertical).frame(height: 22)
            IconButton(model.audition.playing ? "pause.fill" : "play.fill", size: 14, help: GES.playHelp) { model.togglePlay() }
                .keyboardShortcut(.space, modifiers: [])
            FlatButton(GES.metronome, icon: "metronome", active: model.metronome, compact: true) { model.setMetronome(!model.metronome) }
                .help(GES.metronomeHelp)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 48)
    }

    private var summary: String {
        var parts: [String] = []
        if !model.artist.isEmpty { parts.append(model.artist) }
        if let b = model.bpm { parts.append(String(format: "%.2f BPM", b)) }
        if let k = model.state.key { parts.append(k) }
        parts.append(model.gridIsUser ? GES.gridYours : (model.state.grid?.source == "imported" ? GES.gridImported : GES.gridAnalysed))
        if model.state.gridLocked { parts.append(GES.locked) }
        return parts.joined(separator: " · ")
    }

    // MARK: grid tools

    private var gridBar: some View {
        HStack(spacing: 6) {
            Group {
                FlatButton("−10", compact: true) { model.nudge(ms: -10) }.help(GES.nudgeHelp(-10))
                FlatButton("−1", compact: true) { model.nudge(ms: -1) }.help(GES.nudgeHelp(-1))
                Text("ms").labelStyle(9.5, color: Tokens.faint)
                FlatButton("+1", compact: true) { model.nudge(ms: 1) }.help(GES.nudgeHelp(1))
                FlatButton("+10", compact: true) { model.nudge(ms: 10) }.help(GES.nudgeHelp(10))
            }
            Hairline(.vertical).frame(height: 20)
            Group {
                TextField("BPM", text: $bpmText)
                    .textFieldStyle(.plain).font(Typo.mono(12.5)).frame(width: 58)
                    .padding(.horizontal, 6).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
                    .onSubmit { if let v = Double(bpmText.replacingOccurrences(of: ",", with: ".")) { model.setBPM(v) } else { syncBPMText() } }
                    .help(GES.bpmHelp)
                FlatButton("×½", compact: true) { model.halve() }.help(GES.halveHelp)
                FlatButton("×2", compact: true) { model.double() }.help(GES.doubleHelp)
                FlatButton(model.tapBPM.map { String(format: "%.1f", $0) } ?? (model.tapCount > 0 ? "\(GES.tap) \(model.tapCount)" : GES.tap),
                           icon: "hand.tap", active: model.tapCount > 0, compact: true) { model.tap() }
                    .help(GES.tapHelp)
                if model.tapBPM != nil {
                    FlatButton(GES.useTap, kind: .primary, compact: true) { model.applyTap() }
                }
            }
            Hairline(.vertical).frame(height: 20)
            FlatButton(GES.downbeatHere, icon: "1.circle", compact: true) { model.setDownbeatHere() }.help(GES.downbeatHelp)
            FlatButton(GES.addMarker, icon: "plus", compact: true) { model.addMarkerHere() }.help(GES.addMarkerHelp)
            if let t = model.pendingMarker {
                TextField("", text: $markerBPMText)
                    .textFieldStyle(.plain).font(Typo.mono(12)).frame(width: 52)
                    .padding(.horizontal, 5).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.green))
                    .onAppear { markerBPMText = String(format: "%.2f", model.bpmAt(t) ?? 120) }
                    .onSubmit { if let v = Double(markerBPMText.replacingOccurrences(of: ",", with: ".")) { model.addMarker(at: t, bpm: v) } }
                    .help(GES.pendingMarkerHelp)
                IconButton("xmark", size: 10, help: GES.cancel) { model.pendingMarker = nil }
            } else             if let i = model.selectedMarker, i < model.markers.count, model.markers.count > 1 {
                TextField("", text: $markerBPMText)
                    .textFieldStyle(.plain).font(Typo.mono(12)).frame(width: 52)
                    .padding(.horizontal, 5).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.green.opacity(0.6)))
                    .onAppear { markerBPMText = String(format: "%.2f", model.markers[i].bpm) }
                    .onChange(of: model.selectedMarker) { if let j = model.selectedMarker, j < model.markers.count { markerBPMText = String(format: "%.2f", model.markers[j].bpm) } }
                    .onSubmit { if let v = Double(markerBPMText) { model.setMarkerBPM(i, v) } }
                    .help(GES.markerBPMHelp)
                IconButton("trash", size: 11, help: GES.removeMarker) { model.removeMarker(i) }
            }
            Spacer(minLength: 4)
            FlatButton(model.state.gridLocked ? GES.locked : GES.lock, icon: model.state.gridLocked ? "lock.fill" : "lock.open",
                       active: model.state.gridLocked, compact: true) { model.setGridLocked(!model.state.gridLocked) }
                .help(GES.lockHelp)
            FlatButton(GES.reset, icon: "arrow.counterclockwise", compact: true) { model.resetGrid() }
                .disabled(model.analyzedGrid == nil || model.state.grid?.source == "analyzed")
                .help(GES.resetHelp)
            IconButton("minus.magnifyingglass", size: 12, help: GES.zoomOut) { model.zoom(1.5) }
            IconButton("plus.magnifyingglass", size: 12, help: GES.zoomIn) { model.zoom(1 / 1.5) }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 38)
    }

    // MARK: cues

    static func cueTag(_ c: CoreCue) -> String {
        switch c.kind {
        case "load": return "CUE"
        case "hot": return String(UnicodeScalar(UInt8(65 + max(0, min(c.slot ?? 0, 7)))))
        default: return c.endMs != nil ? "LOOP" : "MEM"
        }
    }

    private var cuePanel: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(GES.cues).labelStyle()
                Text(GES.cueCounts(model.userCues.count, model.autoCues.count)).font(Typo.small).foregroundStyle(Tokens.faint)
                Spacer(minLength: 4)
                Menu {
                    Button(GES.setLoad) { model.setLoadCue() }
                    Button(GES.addMemory) { model.addMemoryCue() }
                    Divider()
                    ForEach(0..<8, id: \.self) { s in
                        Button(GES.setHot(s)) { model.setHotCue(s) }
                    }
                } label: {
                    Label(GES.addCue, systemImage: "plus").font(Typo.label(10)).textCase(.uppercase)
                }
                .menuStyle(.borderlessButton).fixedSize()
                .help(GES.addCueHelp)
                FlatButton(GES.acceptAll, icon: "checkmark", compact: true) { model.acceptAllAuto() }
                    .disabled(model.autoCues.isEmpty).help(GES.acceptHelp)
                FlatButton(GES.clearAuto, icon: "xmark", compact: true) { model.clearAuto() }
                    .disabled(model.autoCues.isEmpty).help(GES.clearHelp)
                FlatButton(GES.regenerate, icon: "sparkles", compact: true) { model.regenerate() }
                    .disabled(model.busy != nil).help(GES.regenerateHelp)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 36)
            Hairline()
            if model.state.cues.isEmpty {
                EmptyState(GES.noCuesTitle, symbol: "flag", message: GES.noCuesBody, actionTitle: GES.regenerate) { model.regenerate() }
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(model.state.cues, id: \.self) { c in cueRow(c) }
                    }
                }
            }
        }
    }

    private func cueRow(_ c: CoreCue) -> some View {
        let auto = c.source == "analyzed"
        let s = c.startMs / 1000
        return HStack(spacing: 8) {
            Text(Self.cueTag(c)).font(Typo.label(10)).foregroundStyle(auto ? Tokens.hi : Tokens.ink)
                .frame(width: 34, height: 18)
                .background(RoundedRectangle(cornerRadius: 2).fill(GEColors.cue(c).opacity(auto ? 0.35 : 1)))
                .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(GEColors.cue(c), style: StrokeStyle(lineWidth: 1, dash: auto ? [2, 2] : [])))
            if renaming == c.id && c.id != 0 {
                TextField("", text: $renameText).textFieldStyle(.plain).font(Typo.body(12.5))
                    .onSubmit { model.renameCue(c, renameText); renaming = nil }
                    .onExitCommand { renaming = nil }
            } else {
                Text(c.name.map { c.source == "analyzed" ? GES.autoName($0) : $0 } ?? GES.unnamed).font(Typo.body(12.5)).foregroundStyle(c.name == nil ? Tokens.faint : Tokens.text).lineLimit(1)
                    .onTapGesture(count: 2) { renaming = c.id; renameText = c.name ?? "" }
                    .help(GES.renameHelp)
            }
            Spacer(minLength: 4)
            Text(GES.time(s)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            Text(model.barNumber(s).map { GES.bar($0) } ?? "").font(Typo.mono(11)).foregroundStyle(Tokens.faint).frame(width: 58, alignment: .trailing)
            Text(c.endMs.map { GES.loopBars(($0 - c.startMs) / 1000, model.bpmAt(s)) } ?? "").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                .frame(width: 56, alignment: .trailing)
            Chip(auto ? GES.auto : GES.yours, color: auto ? Tokens.cyan : Tokens.green, dashed: auto)
                .help(auto ? model.autoWhy(c).map { GES.autoHelp + "\n\n" + $0 } ?? GES.autoHelp : GES.yoursHelp)
            if auto {
                IconButton("checkmark", size: 10, help: GES.acceptOne) { model.acceptCue(c) }
            }
            IconButton("arrow.right.to.line", size: 10, help: GES.moveHere) { model.moveCue(c, to: model.playhead) }
            IconButton("xmark", size: 10, help: GES.deleteCue) { model.deleteCue(c) }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 28)
        .contentShape(Rectangle())
        .onTapGesture {
            model.seek(s)
            model.viewStart = max(0, s - model.span * 0.25)
        }
        .overlay(alignment: .bottom) { Hairline() }
    }

    // MARK: key

    private static let camelot: [[String]] = [(1...12).map { "\($0)A" }, (1...12).map { "\($0)B" }]

    private var keyPanel: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(GES.key).labelStyle()
                Spacer()
                Text(model.state.key ?? "—").font(Typo.mono(15)).foregroundStyle(Tokens.hi)
            }
            .frame(height: 36)
            Text(model.state.keySource == "user" ? GES.keyYours : model.state.keySource == "imported" ? GES.keyImported : GES.keyAnalysed(model.analyzedKey))
                .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
            VStack(spacing: 3) {
                ForEach(0..<2, id: \.self) { r in
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 3), count: 6), spacing: 3) {
                        ForEach(Self.camelot[r], id: \.self) { k in
                            Button { model.setKey(k) } label: {
                                Text(k).font(Typo.mono(11)).frame(maxWidth: .infinity).frame(height: 20)
                                    .foregroundStyle(model.state.key == k ? Tokens.hi : Tokens.tube)
                                    .background(RoundedRectangle(cornerRadius: 2).fill(model.state.key == k ? Tokens.sign.opacity(0.5) : .clear))
                                    .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(model.analyzedKey == k ? Tokens.cyan.opacity(0.7) : Tokens.line,
                                                                                            style: StrokeStyle(lineWidth: 1, dash: model.analyzedKey == k ? [2, 2] : [])))
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .help(GES.keyName(k))
                        }
                    }
                }
            }
            HStack(spacing: 6) {
                FlatButton(model.state.keyLocked ? GES.locked : GES.lock, icon: model.state.keyLocked ? "lock.fill" : "lock.open",
                           active: model.state.keyLocked, compact: true) { model.setKeyLocked(!model.state.keyLocked) }
                    .help(GES.keyLockHelp)
                FlatButton(GES.useAnalysed, compact: true) { model.resetKey() }
                    .disabled(model.analyzedKey == nil || model.state.keySource == "analyzed")
                    .help(GES.keyResetHelp)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s4)
    }
}

/// Strings (EN / JA).
@MainActor
enum GES {
    static var noTrack: String { L("ge.noTrack", en: "This track isn't in Summit's library database.", ja: "この曲はライブラリのデータベースにありません。") }
    static var untitled: String { L("ge.untitled", en: "Untitled", ja: "無題") }
    static var analysing: String { L("ge.analysing", en: "Analysing…", ja: "解析中…") }
    static var placing: String { L("ge.placing", en: "Placing auto cues…", ja: "自動キューを配置中…") }
    static var noGridTitle: String { L("ge.noGridTitle", en: "No beatgrid yet", ja: "ビートグリッドがまだありません") }
    static var noGridBody: String { L("ge.noGridBody", en: "Summit analyses tracks in the background. Analyse this one now to see its beats, sections and auto cues.", ja: "曲はバックグラウンドで解析されます。今すぐ解析すると、ビート・セクション・自動キューが表示されます。") }
    static var analyseNow: String { L("ge.analyseNow", en: "Analyse now", ja: "今すぐ解析") }
    static var undo: String { L("ge.undo", en: "Undo (⌘Z)", ja: "取り消す（⌘Z）") }
    static var redo: String { L("ge.redo", en: "Redo (⇧⌘Z)", ja: "やり直す（⇧⌘Z）") }
    static var playHelp: String { L("ge.playHelp", en: "Play from the playhead (Space)", ja: "再生ヘッドから再生（スペース）") }
    static var metronome: String { L("ge.metronome", en: "Click", ja: "クリック") }
    static var metronomeHelp: String { L("ge.metronomeHelp", en: "Metronome click on the grid over the track: if it flams, the grid is off", ja: "グリッドに合わせたクリックを重ねて再生：ずれて聞こえたらグリッドがずれています") }
    static var gridYours: String { L("ge.gridYours", en: "your grid", ja: "あなたのグリッド") }
    static var gridAnalysed: String { L("ge.gridAnalysed", en: "analysed grid", ja: "解析したグリッド") }
    static var gridImported: String { L("ge.gridImported", en: "imported grid", ja: "インポートしたグリッド") }
    static var locked: String { L("ge.locked", en: "Locked", ja: "ロック中") }
    static var lock: String { L("ge.lock", en: "Lock", ja: "ロック") }
    static func nudgeHelp(_ ms: Int) -> String { L("ge.nudge", en: "Move the whole grid {ms} ms", ja: "グリッド全体を {ms} ms 動かす", ["ms": ms > 0 ? "+\(ms)" : "\(ms)"]) }
    static var bpmHelp: String { L("ge.bpmHelp", en: "Type a BPM and press Return; the beat at the playhead stays put", ja: "BPM を入力して Return：再生ヘッドの拍は動きません") }
    static var halveHelp: String { L("ge.halve", en: "Half the tempo (keeps the downbeats)", ja: "テンポを半分に（ダウンビートは保持）") }
    static var doubleHelp: String { L("ge.double", en: "Double the tempo", ja: "テンポを 2 倍に") }
    static var tap: String { L("ge.tap", en: "Tap", ja: "タップ") }
    static var tapHelp: String { L("ge.tapHelp", en: "Tap along with the beat (4+ taps), then Use", ja: "ビートに合わせて 4 回以上タップしてから「使う」") }
    static var useTap: String { L("ge.useTap", en: "Use", ja: "使う") }
    static var downbeatHere: String { L("ge.downbeatHere", en: "Downbeat here", ja: "ここを 1 拍目に") }
    static var downbeatHelp: String { L("ge.downbeatHelp", en: "Move the grid so the beat at the playhead is beat 1 of a bar", ja: "再生ヘッドの拍が小節の 1 拍目になるようにグリッドを動かします") }
    static var addMarker: String { L("ge.addMarker", en: "Tempo marker", ja: "テンポマーカー") }
    static var addMarkerHelp: String { L("ge.addMarkerHelp", en: "Add a tempo marker at the playhead (for tracks that change tempo); drag its handle in the ruler to move it", ja: "再生ヘッドにテンポマーカーを追加（テンポが変わる曲用）。ルーラーのつまみをドラッグで移動") }
    static var pendingMarkerHelp: String { L("ge.pendingMarker", en: "Tempo from the new marker on: type it and press Return", ja: "新しいマーカー以降のテンポを入力して Return") }
    static var cancel: String { L("ge.cancel", en: "Cancel", ja: "キャンセル") }
    static var markerBPMHelp: String { L("ge.markerBPM", en: "Tempo from this marker on (Return to apply)", ja: "このマーカー以降のテンポ（Return で適用）") }
    static var removeMarker: String { L("ge.removeMarker", en: "Remove this tempo marker", ja: "このテンポマーカーを削除") }
    static var lockHelp: String { L("ge.lockHelp", en: "Locked grids are never replaced by re-analysis", ja: "ロックしたグリッドは再解析で置き換えられません") }
    static var reset: String { L("ge.reset", en: "Reset", ja: "リセット") }
    static var resetHelp: String { L("ge.resetHelp", en: "Back to Summit's analysed grid (undo brings yours back)", ja: "解析したグリッドに戻す（取り消しで元に戻せます）") }
    static var zoomIn: String { L("ge.zoomIn", en: "Zoom in", ja: "拡大") }
    static var zoomOut: String { L("ge.zoomOut", en: "Zoom out", ja: "縮小") }
    static var rulerHelp: String { L("ge.rulerHelp", en: "Drag here to move the grid; drag a green tempo marker to move it", ja: "ここをドラッグでグリッドを移動。緑のテンポマーカーはドラッグで移動") }
    static var waveHelp: String { L("ge.waveHelp", en: "Click to place the playhead, drag to scroll", ja: "クリックで再生ヘッドを置く、ドラッグでスクロール") }
    static var overviewHelp: String { L("ge.overviewHelp", en: "The whole track: click to jump there", ja: "曲全体：クリックでその位置へ") }
    static var cues: String { L("ge.cues", en: "Cues", ja: "キュー") }
    static func cueCounts(_ u: Int, _ a: Int) -> String { L("ge.cueCounts", en: "{u} yours · {a} auto", ja: "自分 {u} · 自動 {a}", ["u": u, "a": a]) }
    static var addCue: String { L("ge.addCue", en: "Add", ja: "追加") }
    static var addCueHelp: String { L("ge.addCueHelp", en: "Add a cue at the playhead (snapped to the nearest beat)", ja: "再生ヘッドにキューを追加（最寄りの拍にスナップ）") }
    static var setLoad: String { L("ge.setLoad", en: "Load cue (CUE) here", ja: "ここをロードキュー（CUE）に") }
    static var addMemory: String { L("ge.addMemory", en: "Memory cue here", ja: "ここにメモリーキュー") }
    static func setHot(_ s: Int) -> String { L("ge.setHot", en: "Hot cue {s} here", ja: "ここにホットキュー {s}", ["s": String(UnicodeScalar(UInt8(65 + s)))]) }
    static var acceptAll: String { L("ge.acceptAll", en: "Accept auto", ja: "自動を採用") }
    static var acceptHelp: String { L("ge.acceptHelp", en: "Keep every auto cue as your own (re-analysis won't touch them)", ja: "自動キューをすべて自分のキューにする（再解析で変わりません）") }
    static var clearAuto: String { L("ge.clearAuto", en: "Clear auto", ja: "自動を消去") }
    static var clearHelp: String { L("ge.clearHelp", en: "Remove the auto cues; yours stay", ja: "自動キューを消去（自分のキューは残ります）") }
    static var regenerate: String { L("ge.regenerate", en: "Regenerate", ja: "再生成") }
    static var regenerateHelp: String { L("ge.regenerateHelp", en: "Place auto cues again on the current grid: Mix in, the phrase before the build, Build, Drop, Mix out, Break, Drop 2, sections and intro/outro loops. Your cues are never moved.", ja: "現在のグリッドで自動キューを置き直します：ミックスイン、ビルド前のフレーズ、ビルド、ドロップ、ミックスアウト、ブレイク、ドロップ 2、セクション、イントロ／アウトロのループ。自分のキューは動きません。") }
    static var noCuesTitle: String { L("ge.noCuesTitle", en: "No cues yet", ja: "キューはまだありません") }
    static var noCuesBody: String { L("ge.noCuesBody", en: "Let Summit place them from the track's sections, or click the waveform and use Add.", ja: "セクションから自動で配置するか、波形をクリックして「追加」を使います。") }
    static var unnamed: String { L("ge.unnamed", en: "Unnamed", ja: "名前なし") }
    static var renameHelp: String { L("ge.renameHelp", en: "Double-click to rename", ja: "ダブルクリックで名前を変更") }
    static var auto: String { L("ge.auto", en: "Auto", ja: "自動") }
    static var yours: String { L("ge.yours", en: "Yours", ja: "自分") }
    static var autoHelp: String { L("ge.autoHelp", en: "Placed by Summit from the track's sections; accept it to keep it", ja: "セクションから Summit が配置。採用すると残ります") }
    static var yoursHelp: String { L("ge.yoursHelp", en: "Your cue: analysis never moves or removes it", ja: "自分のキュー：解析で動いたり消えたりしません") }
    static var acceptOne: String { L("ge.acceptOne", en: "Accept: make it your cue", ja: "採用：自分のキューにする") }
    static var moveHere: String { L("ge.moveHere", en: "Move to the playhead", ja: "再生ヘッドへ移動") }
    static var deleteCue: String { L("ge.deleteCue", en: "Delete", ja: "削除") }
    static func time(_ s: Double) -> String { String(format: "%d:%06.3f", Int(s) / 60, s.truncatingRemainder(dividingBy: 60)) }
    static func bar(_ n: Int) -> String { L("ge.bar", en: "bar {n}", ja: "{n} 小節", ["n": n]) }
    static func loopBars(_ secs: Double, _ bpm: Double?) -> String {
        guard let bpm, bpm > 0 else { return "" }
        return L("ge.loopBars", en: "{n} bars", ja: "{n} 小節", ["n": Int((secs * bpm / 240).rounded())])
    }
    /// Auto cue names are stored in English (they travel to rekordbox / USB exports); shown translated.
    static func autoName(_ n: String) -> String {
        let ja: [String: String] = ["Mix in": "ミックスイン", "Lead-in": "リードイン", "Build": "ビルド", "Drop 1": "ドロップ 1", "Drop 2": "ドロップ 2",
                                    "Main": "メイン", "Break": "ブレイク", "Mix out": "ミックスアウト", "Drop": "ドロップ", "Groove": "グルーヴ",
                                    "Intro": "イントロ", "Outro": "アウトロ", "Chorus": "サビ", "Bridge": "ブリッジ", "Section": "セクション",
                                    "Intro loop 16": "イントロループ 16", "Intro loop 8": "イントロループ 8",
                                    "Outro loop 16": "アウトロループ 16", "Outro loop 8": "アウトロループ 8"]
        return L("ge.autoName", en: n, ja: ja[n] ?? n)
    }
    static var key: String { L("ge.key", en: "Key", ja: "キー") }
    static var keyYours: String { L("ge.keyYours", en: "Your key (re-analysis keeps it)", ja: "あなたのキー（再解析で変わりません）") }
    static var keyImported: String { L("ge.keyImported", en: "Imported key", ja: "インポートしたキー") }
    static func keyAnalysed(_ k: String?) -> String { L("ge.keyAnalysed", en: "Analysed key; the dashed one is Summit's analysis", ja: "解析したキー（点線が解析結果）") }
    static var keyLockHelp: String { L("ge.keyLockHelp", en: "Locked keys are never replaced by re-analysis", ja: "ロックしたキーは再解析で置き換えられません") }
    static var useAnalysed: String { L("ge.useAnalysed", en: "Use analysed", ja: "解析結果を使う") }
    static var keyResetHelp: String { L("ge.keyResetHelp", en: "Back to Summit's analysed key", ja: "解析したキーに戻す") }
    static func keyName(_ camelot: String) -> String {
        let names = ["1A": "A♭m", "2A": "E♭m", "3A": "B♭m", "4A": "Fm", "5A": "Cm", "6A": "Gm", "7A": "Dm", "8A": "Am", "9A": "Em", "10A": "Bm", "11A": "F♯m", "12A": "D♭m",
                     "1B": "B", "2B": "F♯", "3B": "D♭", "4B": "A♭", "5B": "E♭", "6B": "B♭", "7B": "F", "8B": "C", "9B": "G", "10B": "D", "11B": "A", "12B": "E"]
        return "\(camelot) · \(names[camelot] ?? "")"
    }
    static func section(_ kind: String?) -> String {
        switch kind {
        case "intro": return L("ge.s.intro", en: "Intro", ja: "イントロ")
        case "verse": return L("ge.s.groove", en: "Groove", ja: "グルーヴ")
        case "chorus": return L("ge.s.chorus", en: "Chorus", ja: "サビ")
        case "build": return L("ge.s.build", en: "Build", ja: "ビルド")
        case "drop": return L("ge.s.drop", en: "Drop", ja: "ドロップ")
        case "break": return L("ge.s.break", en: "Break", ja: "ブレイク")
        case "bridge": return L("ge.s.bridge", en: "Bridge", ja: "ブリッジ")
        case "outro": return L("ge.s.outro", en: "Outro", ja: "アウトロ")
        default: return ""
        }
    }
    static var menuItem: String { L("ge.menu", en: "Edit Grid & Cues…", ja: "グリッドとキューを編集…") }
    static var deckHelp: String { L("ge.deckHelp", en: "Edit this track's grid, key and cues", ja: "この曲のグリッド・キー・キューを編集") }
    static var windowTitle: String { L("ge.window", en: "Grid & Cues", ja: "グリッドとキュー") }
    static var noCore: String { L("ge.noCore", en: "The library database isn't open yet.", ja: "ライブラリのデータベースがまだ開いていません。") }
}
