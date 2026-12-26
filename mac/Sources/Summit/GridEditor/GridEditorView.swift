import AppKit
import PerformEngine
import SummitUI
import SwiftUI

/// "Edit Grid & Cues…": one track's beat grid, hot cues, memory cues and key, with audition + metronome.
///
/// [gridcues] Layout, top to bottom, for checking a grid and setting cues fast (rekordbox-like):
/// header (title, BPM · key · grid, undo) → transport (play, click, position, zoom, quantize, analysis marks) →
/// whole-track overview → zoomed waveform at a fixed, normal height → 8 hot cue pads (1–8 = rekordbox A–H) →
/// grid tools → memory cues | key. Opening it never writes; every change is one undo step.
/// Keys: Space play · ←/→ beat (⇧ bar) · 1–8 pads · M memory cue · −/= zoom · ⌘Z / ⇧⌘Z.
struct GridEditorView: View {
    @Bindable var model: GridEditorModel
    @State private var bpmText = ""
    @State private var editingBPM = false
    @FocusState private var bpmFocused: Bool
    @FocusState private var keysFocused: Bool
    @State private var markerBPMText = ""
    @FocusState private var markerFocused: Bool
    /// The memory cue whose name field has the keyboard (`cueKey`).
    @FocusState private var cueNameFocused: String?
    @State private var renaming: CoreCue?
    @State private var renameText = ""
    @State private var renamingPad: Int?
    /// Sections, accents, vocals and the grid's "why" over / under the waveform (off by default, remembered).
    @AppStorage("summit.ge.showAnalysis") private var showAnalysis = false
    @State private var help = HelpLayer.shared

    /// Zoomed waveform: ruler + waveform (+ sections strip when the analysis marks are on).
    static let waveHeight: CGFloat = 176
    static let rulerHeight: CGFloat = 24
    static let sectionsHeight: CGFloat = 16

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            if let e = model.error {
                Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Tokens.s4).padding(.vertical, 4)
                    .uiAnchor("ge.error")
            }
            if help.isOn {
                HelpHint(GES.keysHelp).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Tokens.s4).padding(.vertical, 5)
                Hairline()
            }
            if model.loaded && model.state.grid == nil && model.busy == nil {
                EmptyState(GES.noGridTitle, symbol: "metronome", message: GES.noGridBody, actionTitle: GES.analyseNow) { model.analyse() }
            } else {
                transport
                Hairline()
                GEOverview(model: model).frame(height: 38).uiAnchor("ge.overview")
                if showAnalysis { BDLane(model: model, breakdown: model.breakdown) }   // [breakdown] the whole song: tension and what changes where
                Hairline()
                GEZoomedWave(model: model, showAnalysis: showAnalysis)
                    .frame(height: Self.rulerHeight + Self.waveHeight + (showAnalysis ? Self.sectionsHeight : 0))
                    // [accents] faint ticks up into the waveform (under the ruler, over the sections strip)
                    .overlay {
                        if showAnalysis && model.accents.show {
                            AMWaveTicks(model: model, accents: model.accents).padding(.top, Self.rulerHeight).padding(.bottom, Self.sectionsHeight)
                        }
                    }
                    .uiAnchor("ge.wave")
                if showAnalysis {
                    if model.accents.show { AMLane(model: model, accents: model.accents) }
                    AMLegendBar(model: model, accents: model.accents).uiAnchor("ge.accents")
                }
                Hairline()
                padRow
                Hairline()
                gridBar
                if showAnalysis && model.analyzedGrid != nil {   // [beatlab] which tracker made the grid, what it found, static fit
                    BeatlabGridWhyStrip(why: model.gridWhy, editingAnalysed: model.state.grid?.source == "analyzed")
                }
                Hairline()
                HStack(alignment: .top, spacing: 0) {
                    memoryPanel.frame(maxWidth: .infinity).uiAnchor("ge.memory")
                    Hairline(.vertical)
                    keyPanel.frame(width: 250).uiAnchor("ge.key")
                }
                .frame(maxHeight: .infinity)
            }
        }
        .background(Tokens.bg)
        .foregroundStyle(Tokens.text)
        // keyboard-first (rekordbox): the editor itself takes the keys; text fields take theirs while focused
        .focusable()
        .focusEffectDisabled()
        .focused($keysFocused)
        .onKeyPress(phases: .down) { press in handleKey(press) }
        .onAppear {
            model.accentsWanted = showAnalysis
            model.load()
            syncBPMText()
            keysFocused = true
        }
        .onChange(of: showAnalysis) { model.accentsWanted = showAnalysis }
        .onChange(of: model.state.grid) { if !editingBPM { syncBPMText() } }
        // A cue's name is saved when its field is left; a cue that is gone (moved, deleted) gives the keys back.
        .onChange(of: cueNameFocused) { old, _ in if let r = renaming, old == Self.cueKey(r) { endCueRename(save: true) } }
        .onChange(of: model.listCues) { _, cues in if let r = renaming, !cues.contains(where: { Self.cueKey($0) == Self.cueKey(r) }) { renaming = nil } }
        .onDisappear { model.close() }
        .onReceive(NotificationCenter.default.publisher(for: .summitDeckCuesSaved)) { n in
            if (n.userInfo?["uid"] as? String) == model.uid { model.refreshCues() }
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(33))
                model.tick()
            }
        }
    }

    private func handleKey(_ press: KeyPress) -> KeyPress.Result {
        if bpmFocused || markerFocused || model.pendingMarker != nil || renaming != nil || renamingPad != nil { return .ignored }
        if press.modifiers.contains(.command) || press.modifiers.contains(.control) { return .ignored }
        switch press.key {
        case .space: model.togglePlay(); return .handled
        case .leftArrow: model.step(-1, bar: press.modifiers.contains(.shift)); return .handled
        case .rightArrow: model.step(1, bar: press.modifiers.contains(.shift)); return .handled
        default: break
        }
        switch press.characters.lowercased() {
        case "1", "2", "3", "4", "5", "6", "7", "8":
            if let n = Int(press.characters) { model.padPressed(n - 1) }
            return .handled
        case "m": model.addMemoryCue(); return .handled
        case "-": model.zoom(2); return .handled
        case "=", "+": model.zoom(0.5); return .handled
        default: return .ignored
        }
    }

    private func syncBPMText() { bpmText = model.bpm.map { String(format: "%.2f", $0) } ?? "" }

    // MARK: header

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 2) {
                Text(model.title.isEmpty ? GES.untitled : model.title).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
                    .truncationMode(.middle).help(model.title)
                Text(summary).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s2)
            if let b = model.busy {
                ProgressView().controlSize(.small)
                Text(b).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize()
            } else if model.needsAnalysis {
                FlatButton(GES.analyseNow, icon: "waveform.badge.magnifyingglass", compact: true) { model.analyse() }
                    .help(GES.analyseHelp).fixedSize()
            }
            FlatButton(Beat1S.open, icon: "1.circle", compact: true) { Beat1Window.shared.open(core: model.core) }
                .help(Beat1S.openHelp).fixedSize().uiAnchor("ge.beat1")   // [onebar]
            IconButton("arrow.uturn.backward", help: GES.undo) { model.undo() }
                .disabled(!model.canUndo).keyboardShortcut("z", modifiers: .command)
            IconButton("arrow.uturn.forward", help: GES.redo) { model.redo() }
                .disabled(!model.canRedo).keyboardShortcut("z", modifiers: [.command, .shift])
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 48)
        .uiAnchor("ge.header")
    }

    private var summary: String {
        var parts: [String] = []
        if !model.artist.isEmpty { parts.append(model.artist) }
        if let b = model.bpm { parts.append(String(format: "%.2f BPM", b)) }
        if let k = model.state.key { parts.append(k) }
        if model.state.grid != nil { parts.append(gridSourceText) }
        if model.gridPlayed?.check == true { parts.append(Beat1S.notChecked) }
        if model.state.gridLocked { parts.append(GES.locked) }
        return parts.joined(separator: " · ")
    }

    private var gridSourceText: String {
        guard let g = model.state.grid else { return "" }
        switch g.source {
        case "user": return GES.gridYours
        case "imported": return g.importedFrom == "rekordbox" ? GES.gridRekordbox : GES.gridImported
        default: return GES.gridAnalysed
        }
    }

    // MARK: transport

    private var transport: some View {
        HStack(spacing: 8) {
            IconButton(model.audition.playing ? "pause.fill" : "play.fill", size: 14, help: GES.playHelp) { model.togglePlay() }
                .frame(width: 26)
            FlatButton(GES.metronome, icon: "metronome", active: model.metronome, compact: true) { model.setMetronome(!model.metronome) }
                .help(GES.metronomeHelp).fixedSize()
            Text(GES.time(model.playhead)).font(Typo.mono(12)).foregroundStyle(Tokens.hi).fixedSize()
            Text(model.barBeat(model.playhead).map { GES.barBeat($0.bar, $0.beat) } ?? "").font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                .frame(width: 110, alignment: .leading)
            Spacer(minLength: 4)
            FlatButton(GES.quantize, icon: "squareshape.split.3x3", active: model.quantize, compact: true) { model.quantize.toggle() }
                .help(GES.quantizeHelp).fixedSize()
            FlatButton(GES.analysisMarks, icon: showAnalysis ? "eye" : "eye.slash", active: showAnalysis, compact: true) { showAnalysis.toggle() }
                .help(GES.analysisMarksHelp).fixedSize().uiAnchor("ge.analysisToggle")
            Hairline(.vertical).frame(height: 20)
            IconButton("minus.magnifyingglass", size: 12, help: GES.zoomOut) { model.zoom(2) }
            Text(GES.bars(Int(model.zoomBars))).font(Typo.mono(11)).foregroundStyle(Tokens.muted).frame(width: 52)
            IconButton("plus.magnifyingglass", size: 12, help: GES.zoomIn) { model.zoom(0.5) }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 38)
        .uiAnchor("ge.transport")
    }

    // MARK: hot cue pads

    private var padRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(GES.hotCues).labelStyle()
                    Text(GES.hotCount(model.state.cues.filter { $0.kind == "hot" }.count)).font(Typo.small).foregroundStyle(Tokens.faint)
                }
                .frame(width: 84, alignment: .leading)
                HStack(spacing: 4) {
                    ForEach(0..<8, id: \.self) { i in pad(i) }
                }
                autoMenu
            }
            Text(model.state.cues.contains { $0.kind == "hot" } ? GES.padsHint : GES.padsEmptyHint)
                .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                .padding(.leading, 90)
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, 8)
        .uiAnchor("ge.pads")
    }

    private func pad(_ i: Int) -> some View {
        let c = model.hotCue(i)
        let auto = c?.source == "analyzed"
        let col = c.map(GEColors.cue) ?? GEColors.hex(GridEditorModel.slotColor(i))!
        return Button {
            let mods = NSEvent.modifierFlags
            if let c, mods.contains(.shift) || mods.contains(.option) { model.deleteCue(c) } else { model.padPressed(i) }
        } label: {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    Text(performPadLetter(i)).font(Typo.label(11)).foregroundStyle(c == nil ? col : auto ? Tokens.hi : Tokens.ink)
                    Spacer(minLength: 0)
                    if auto { Text(GES.auto).font(Typo.label(8)).foregroundStyle(Tokens.cyan) }
                }
                Text(c.map { $0.name.map(GES.autoName) ?? GES.time($0.startMs / 1000) } ?? GES.padEmpty)
                    .font(Typo.small).lineLimit(1)
                    .foregroundStyle(c == nil ? Tokens.faint : auto ? Tokens.text : Tokens.ink.opacity(0.85))
            }
            .padding(.horizontal, 7)
            .frame(maxWidth: .infinity, minHeight: 38, alignment: .leading)
            .background(c == nil ? Color.clear : col.opacity(auto ? 0.22 : 0.85))
            .overlay(alignment: .top) { Rectangle().fill(col.opacity(c == nil ? 0.6 : 1)).frame(height: 2) }
            .overlay {
                if auto { Rectangle().strokeBorder(col.opacity(0.8), style: StrokeStyle(lineWidth: 1, dash: [3, 2])) }
            }
            .overlay {
                if let c, abs(c.startMs / 1000 - model.playhead) < 0.01 { Rectangle().strokeBorder(Tokens.hi, lineWidth: 1) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(c.map { GES.padSetHelp(i, GES.time($0.startMs / 1000), auto: auto) } ?? GES.padEmptyHelp(i))
        .contextMenu { padMenu(i, c) }
        .framedPopover("rename pad", isPresented: Binding(get: { renamingPad == i }, set: { if !$0 { renamingPad = nil } })) {
            renameField { if let c = model.hotCue(i) { model.renameCue(c, renameText) }; renamingPad = nil }
        }
        .uiAnchor("ge.pad.\(i)")
    }

    @ViewBuilder private func padMenu(_ i: Int, _ c: CoreCue?) -> some View {
        if let c {
            Button(GES.jumpHere) { model.jump(to: c) }
            Button(GES.moveToPlayhead) { model.setHotCue(i) }
            Button(GES.rename) { renameText = c.name ?? ""; renamingPad = i }
            Menu(GES.colour) {
                ForEach(GES.cueColours, id: \.hex) { col in Button(col.name) { model.recolorCue(c, col.hex) } }
            }
            if c.source == "analyzed" { Button(GES.acceptOne) { model.acceptCue(c) } }
            Divider()
            Button(GES.deletePad(i)) { model.deleteCue(c) }
        } else {
            Button(GES.setPadHere(i)) { model.setHotCue(i) }
        }
    }

    private var autoMenu: some View {
        let n = model.autoCues.count
        return Menu {
            Button(GES.acceptAll) { model.acceptAllAuto() }.disabled(n == 0)
            Button(GES.clearAuto) { model.clearAuto() }.disabled(n == 0)
            Divider()
            Button(GES.regenerate) { model.regenerate() }.disabled(model.busy != nil || model.state.grid == nil)
        } label: {
            Label(GES.autoCuesMenu(n), systemImage: "sparkles").font(Typo.label(10)).textCase(.uppercase)
        }
        .menuStyle(.borderlessButton).fixedSize()
        .help(GES.autoMenuHelp)
        .uiAnchor("ge.autoMenu")
    }

    private func renameField(_ commit: @escaping () -> Void) -> some View {
        TextField(GES.cueName, text: $renameText)
            .textFieldStyle(.plain).font(Typo.body(12.5)).frame(width: 200)
            .padding(8)
            .onSubmit(commit)
    }

    // MARK: grid tools

    private var gridBar: some View {
        HStack(spacing: 6) {
            Text(GES.grid).labelStyle().frame(width: 84, alignment: .leading)
            bpmControl
            FlatButton("×½", compact: true) { model.halve() }.help(GES.halveHelp)
            FlatButton("×2", compact: true) { model.double() }.help(GES.doubleHelp)
            FlatButton(model.tapBPM.map { String(format: "%.1f", $0) } ?? (model.tapCount > 0 ? "\(GES.tap) \(model.tapCount)" : GES.tap),
                       icon: "hand.tap", active: model.tapCount > 0, compact: true) { model.tap() }
                .help(GES.tapHelp).fixedSize()
            if model.tapBPM != nil {
                FlatButton(GES.useTap, kind: .primary, compact: true) { model.applyTap() }.fixedSize()
            }
            Hairline(.vertical).frame(height: 20)
            Text(GES.shiftGrid).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize()
            FlatButton("−10", compact: true) { model.nudge(ms: -10) }.help(GES.nudgeHelp(-10))
            FlatButton("−1", compact: true) { model.nudge(ms: -1) }.help(GES.nudgeHelp(-1))
            FlatButton("+1", compact: true) { model.nudge(ms: 1) }.help(GES.nudgeHelp(1))
            FlatButton("+10", compact: true) { model.nudge(ms: 10) }.help(GES.nudgeHelp(10))
            Text("ms").font(Typo.small).foregroundStyle(Tokens.faint)
            Hairline(.vertical).frame(height: 20)
            FlatButton(GES.downbeatHere, icon: "1.circle", compact: true) { model.setDownbeatHere() }.help(GES.downbeatHelp).fixedSize()
            FlatButton(GES.addMarker, icon: "plus", compact: true) { model.addMarkerHere() }.help(GES.addMarkerHelp).fixedSize()
            if let t = model.pendingMarker {
                TextField("", text: $markerBPMText)
                    .textFieldStyle(.plain).font(Typo.mono(12)).frame(width: 52)
                    .padding(.horizontal, 5).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.green))
                    .focused($markerFocused)
                    .onAppear { markerBPMText = String(format: "%.2f", model.bpmAt(t) ?? 120); markerFocused = true }
                    .onSubmit { if let v = Double(markerBPMText.replacingOccurrences(of: ",", with: ".")) { model.addMarker(at: t, bpm: v) }; keysFocused = true }
                    .onExitCommand { model.pendingMarker = nil; keysFocused = true }
                    .help(GES.pendingMarkerHelp)
                IconButton("xmark", size: 10, help: GES.cancel) { model.pendingMarker = nil; keysFocused = true }
            } else if let i = model.selectedMarker, i < model.markers.count, model.markers.count > 1 {
                TextField("", text: $markerBPMText)
                    .textFieldStyle(.plain).font(Typo.mono(12)).frame(width: 52)
                    .padding(.horizontal, 5).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.green.opacity(0.6)))
                    .focused($markerFocused)
                    .onAppear { markerBPMText = String(format: "%.2f", model.markers[i].bpm) }
                    .onChange(of: model.selectedMarker) { if let j = model.selectedMarker, j < model.markers.count { markerBPMText = String(format: "%.2f", model.markers[j].bpm) } }
                    .onSubmit { if let v = Double(markerBPMText.replacingOccurrences(of: ",", with: ".")) { model.setMarkerBPM(i, v) }; keysFocused = true }
                    .onExitCommand { model.selectedMarker = nil; keysFocused = true }
                    .help(GES.markerBPMHelp)
                IconButton("trash", size: 11, help: GES.removeMarker) { model.removeMarker(i) }
            }
            Spacer(minLength: 4)
            FlatButton(model.state.gridLocked ? GES.locked : GES.lock, icon: model.state.gridLocked ? "lock.fill" : "lock.open",
                       active: model.state.gridLocked, compact: true) { model.setGridLocked(!model.state.gridLocked) }
                .help(GES.lockHelp).fixedSize()
            Menu {
                Button(GES.revertAnalysed) { model.resetGrid() }
                    .disabled(model.analyzedGrid == nil || model.state.activeSource == "analyzed")
                Button(GES.revertImported(model.importedGrid?.importedFrom)) { model.revertToImported() }
                    .disabled(model.importedGrid == nil || model.state.activeSource == "imported")
            } label: {
                Label(GES.revertGrid, systemImage: "arrow.counterclockwise").font(Typo.label(10)).textCase(.uppercase)
            }
            .menuStyle(.borderlessButton).fixedSize()
            .disabled(model.analyzedGrid == nil && model.importedGrid == nil)
            .help(GES.resetHelp)
            .uiAnchor("ge.revert")
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 38)
        .uiAnchor("ge.grid")
    }

    /// The BPM: a label until clicked (so nothing types into it by accident), then a field: Return applies (one
    /// undo step), Esc or clicking away cancels.
    @ViewBuilder private var bpmControl: some View {
        if editingBPM {
            TextField("BPM", text: $bpmText)
                .textFieldStyle(.plain).font(Typo.mono(12.5)).frame(width: 62)
                .padding(.horizontal, 6).frame(height: 22)
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.sign))
                .focused($bpmFocused)
                .onAppear { bpmFocused = true }
                .onSubmit {
                    if let v = Double(bpmText.replacingOccurrences(of: ",", with: ".")) { model.setBPM(v) }
                    endBPMEdit()
                }
                .onExitCommand { endBPMEdit() }
                .onChange(of: bpmFocused) { if !bpmFocused, editingBPM { endBPMEdit() } }
                .help(GES.bpmHelp)
        } else {
            Button {
                syncBPMText()
                editingBPM = true
            } label: {
                HStack(spacing: 4) {
                    Text(bpmText.isEmpty ? "—" : bpmText).font(Typo.mono(12.5)).foregroundStyle(Tokens.hi)
                    Text("BPM").font(Typo.label(9)).foregroundStyle(Tokens.faint)
                    Image(systemName: "pencil").font(.system(size: 9)).foregroundStyle(Tokens.faint)
                }
                .padding(.horizontal, 6).frame(height: 22).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(GES.bpmEditHelp)
            .uiAnchor("ge.bpm")
        }
    }

    private func endBPMEdit() {
        editingBPM = false
        bpmFocused = false
        syncBPMText()
        keysFocused = true
    }

    // MARK: memory cues (and the load cue)

    static func cueTag(_ c: CoreCue) -> String {
        switch c.kind {
        case "load": return "CUE"
        case "hot": return performPadLetter(c.slot ?? 0)
        default: return c.endMs != nil ? "LOOP" : "MEM"
        }
    }

    private var memoryPanel: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(GES.memoryCues).labelStyle()
                Text("\(model.listCues.count)").font(Typo.small).foregroundStyle(Tokens.faint)
                Spacer(minLength: 4)
                FlatButton(GES.addMemoryShort, icon: "plus", compact: true) { model.addMemoryCue() }
                    .help(GES.addMemoryHelp).fixedSize()
                FlatButton(GES.setLoadShort, icon: "flag", compact: true) { model.setLoadCue() }
                    .help(GES.setLoadHelp).fixedSize()
            }
            .padding(.horizontal, Tokens.s4).frame(height: 34)
            Hairline()
            if model.listCues.isEmpty {
                Text(GES.noMemoryBody).font(Typo.small).foregroundStyle(Tokens.faint)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(Tokens.s4)
                Spacer(minLength: 0)
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(model.listCues, id: \.self) { c in cueRow(c) }
                    }
                }
            }
        }
    }

    /// The left part of a cue's row: tag, name (a field while renaming), time, bar, loop length.
    private func cueLine(_ c: CoreCue) -> some View {
        let auto = c.source == "analyzed"
        let s = c.startMs / 1000
        return HStack(spacing: 8) {
            Text(Self.cueTag(c)).font(Typo.label(10)).foregroundStyle(auto ? Tokens.hi : Tokens.ink)
                .frame(width: 36, height: 18)
                .background(Rectangle().fill(GEColors.cue(c).opacity(auto ? 0.3 : 1)))
                .overlay(Rectangle().strokeBorder(GEColors.cue(c), style: StrokeStyle(lineWidth: 1, dash: auto ? [2, 2] : [])))
            if isRenaming(c) {
                TextField(GES.cueName, text: $renameText).textFieldStyle(.plain).font(Typo.body(12.5))
                    .focused($cueNameFocused, equals: Self.cueKey(c))
                    .onAppear { cueNameFocused = Self.cueKey(c) }
                    .onSubmit { endCueRename(save: true); keysFocused = true }
                    .onExitCommand { endCueRename(save: false); keysFocused = true }
            } else {
                Text(c.name.map(GES.autoName) ?? GES.unnamed).font(Typo.body(12.5))
                    .foregroundStyle(c.name == nil ? Tokens.faint : Tokens.text).lineLimit(1)
            }
            Spacer(minLength: 4)
            Text(GES.time(s)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            Text(model.barNumber(s).map { GES.bar($0) } ?? "").font(Typo.mono(11)).foregroundStyle(Tokens.faint).frame(width: 58, alignment: .trailing)
            Text(c.endMs.map { GES.loopBars(($0 - c.startMs) / 1000, model.bpmAt(s)) } ?? "").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                .frame(width: 56, alignment: .trailing)
        }
    }

    /// Which cue a name field belongs to (saving may give the cues new ids, a rename a new name).
    private static func cueKey(_ c: CoreCue) -> String { "\(c.kind)|\(c.slot ?? -1)|\(Int(c.startMs.rounded()))" }
    private func isRenaming(_ c: CoreCue) -> Bool { renaming.map { Self.cueKey($0) == Self.cueKey(c) } ?? false }
    private func beginRename(_ c: CoreCue) {
        endCueRename(save: true)   // another cue's name still open
        renameText = c.name ?? ""
        renaming = c
    }
    private func endCueRename(save: Bool) {
        guard let c = renaming else { return }
        renaming = nil
        if save, renameText != c.name ?? "" { model.renameCue(c, renameText) }
    }

    private func cueRow(_ c: CoreCue) -> some View {
        let auto = c.source == "analyzed"
        let s = c.startMs / 1000
        let here = abs(s - model.playhead) < 0.01
        return HStack(spacing: 8) {
            // the whole left part is one click target: jump there (not while its name is a field: the clicks are the field's)
            if isRenaming(c) { cueLine(c) } else {
                Button { model.jump(to: c) } label: { cueLine(c).contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .help(GES.jumpHelp)
            }
            Chip(auto ? GES.auto : GES.yours, color: auto ? Tokens.cyan : Tokens.green, dashed: auto)
                .help(auto ? model.autoWhy(c).map { GES.autoHelp + "\n\n" + $0 } ?? GES.autoHelp : GES.yoursHelp)
            IconButton("pencil", size: 10, help: GES.rename) { beginRename(c) }
            IconButton("arrow.right.to.line", size: 10, help: GES.moveHere) { model.moveCue(c, to: model.playhead) }
            IconButton("xmark", size: 10, help: GES.deleteCue) { model.deleteCue(c) }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 28)
        .background(here ? Tokens.sign.opacity(0.12) : .clear)
        .overlay(alignment: .bottom) { Hairline() }
        .contextMenu {
            Button(GES.jumpHere) { model.jump(to: c) }
            Button(GES.rename) { beginRename(c) }
            Button(GES.moveHere) { model.moveCue(c, to: model.playhead) }
            if auto { Button(GES.acceptOne) { model.acceptCue(c) } }
            Divider()
            Button(GES.deleteCue) { model.deleteCue(c) }
        }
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
            .frame(height: 34)
            Text(model.state.keySource == "user" ? GES.keyYours : model.state.keySource == "imported" ? GES.keyImported : GES.keyAnalysed(model.analyzedKey))
                .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
            VStack(spacing: 3) {
                ForEach(0..<2, id: \.self) { r in
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 3), count: 6), spacing: 3) {
                        ForEach(Self.camelot[r], id: \.self) { k in
                            Button { model.setKey(k) } label: {
                                Text(k).font(Typo.mono(11)).frame(maxWidth: .infinity).frame(height: 20)
                                    .foregroundStyle(model.state.key == k ? Tokens.hi : Tokens.tube)
                                    .background(Rectangle().fill(model.state.key == k ? Tokens.sign.opacity(0.5) : .clear))
                                    .overlay(Rectangle().strokeBorder(model.analyzedKey == k ? Tokens.cyan.opacity(0.7) : Tokens.line,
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

/// Strings (English).
@MainActor
enum GES {
    static var decksPlaying: String { L("ge.decksPlaying", en: "A deck is playing, so this stays quiet: it would play over the mix.") }
    static var noTrack: String { L("ge.noTrack", en: "This track isn't in Summit's library database.") }
    static var untitled: String { L("ge.untitled", en: "Untitled") }
    static var analysing: String { L("ge.analysing", en: "Analyzing…") }
    static var placing: String { L("ge.placing", en: "Placing auto cues…") }
    static var noGridTitle: String { L("ge.noGridTitle", en: "No beatgrid yet") }
    static var noGridBody: String { L("ge.noGridBody", en: "Summit analyzes tracks in the background. Analyze this one now to see its beats, sections and auto cues.") }
    static var analyseNow: String { L("ge.analyseNow", en: "Analyze now") }
    static var undo: String { L("ge.undo", en: "Undo (⌘Z)") }
    static var redo: String { L("ge.redo", en: "Redo (⇧⌘Z)") }
    static var playHelp: String { L("ge.playHelp", en: "Play from the playhead (Space)") }
    static var metronome: String { L("ge.metronome", en: "Click") }
    static var metronomeHelp: String { L("ge.metronomeHelp", en: "Metronome click on the grid over the track: if it flams, the grid is off") }
    static var gridYours: String { L("ge.gridYours", en: "your grid") }
    static var gridAnalysed: String { L("ge.gridAnalysed", en: "analyzed grid") }
    static var gridImported: String { L("ge.gridImported", en: "imported grid") }
    static var locked: String { L("ge.locked", en: "Locked") }
    static var lock: String { L("ge.lock", en: "Lock") }
    static func nudgeHelp(_ ms: Int) -> String { L("ge.nudge", en: "Move the whole grid {ms} ms", ["ms": ms > 0 ? "+\(ms)" : "\(ms)"]) }
    static var bpmHelp: String { L("ge.bpmHelp", en: "Type a BPM and press Return; the beat at the playhead stays put") }
    static var halveHelp: String { L("ge.halve", en: "Half the tempo (keeps the downbeats)") }
    static var doubleHelp: String { L("ge.double", en: "Double the tempo") }
    static var tap: String { L("ge.tap", en: "Tap") }
    static var tapHelp: String { L("ge.tapHelp", en: "Tap along with the beat (4+ taps), then Use") }
    static var useTap: String { L("ge.useTap", en: "Use") }
    static var downbeatHere: String { L("ge.downbeatHere", en: "Downbeat here") }
    static var downbeatHelp: String { L("ge.downbeatHelp", en: "Move the grid so the beat at the playhead is beat 1 of a bar") }
    static var addMarker: String { L("ge.addMarker", en: "Tempo marker") }
    static var addMarkerHelp: String { L("ge.addMarkerHelp", en: "Add a tempo marker at the playhead (for tracks that change tempo); drag its handle in the ruler to move it") }
    static var pendingMarkerHelp: String { L("ge.pendingMarker", en: "Tempo from the new marker on: type it and press Return") }
    static var cancel: String { L("ge.cancel", en: "Cancel") }
    static var markerBPMHelp: String { L("ge.markerBPM", en: "Tempo from this marker on (Return to apply)") }
    static var removeMarker: String { L("ge.removeMarker", en: "Remove this tempo marker") }
    static var lockHelp: String { L("ge.lockHelp", en: "Locked grids are never replaced by re-analysis") }
    static var reset: String { L("ge.reset", en: "Reset") }
    static var gridRekordbox: String { L("ge.gridRekordbox", en: "rekordbox grid") }
    static var resetHelp: String { L("ge.resetHelp2", en: "Go back to Summit's analyzed grid or the grid imported from rekordbox (⌘Z brings the current one back)") }
    static var revertGrid: String { L("ge.revertGrid", en: "Revert grid") }
    static var revertAnalysed: String { L("ge.revertAnalysed", en: "Summit's analyzed grid") }
    static func revertImported(_ from: String?) -> String {
        from == "rekordbox" ? L("ge.revertRekordbox", en: "rekordbox's BPM (beats from Summit's analysis)") : L("ge.revertImported", en: "The imported BPM (beats from Summit's analysis)")
    }
    static var zoomIn: String { L("ge.zoomIn2", en: "Zoom in (=)") }
    static var zoomOut: String { L("ge.zoomOut2", en: "Zoom out (−)") }
    static var rulerHelp: String { L("ge.rulerHelp", en: "Drag here to move the grid; drag a green tempo marker to move it") }
    static var waveHelp: String { L("ge.waveHelp2", en: "Click to place the playhead (click a cue flag to jump to it), drag to scroll. Right-click to set a hot cue, memory cue or downbeat there.") }
    static var overviewHelp: String { L("ge.overviewHelp", en: "The whole track: click to jump there") }
    static var cues: String { L("ge.cues", en: "Cues") }
    static func cueCounts(_ u: Int, _ a: Int) -> String { L("ge.cueCounts", en: "{u} yours · {a} auto", ["u": u, "a": a]) }
    static var addCue: String { L("ge.addCue", en: "Add") }
    static var addCueHelp: String { L("ge.addCueHelp", en: "Add a cue at the playhead (snapped to the nearest beat)") }
    static var setLoad: String { L("ge.setLoad", en: "Load cue (CUE) here") }
    static var addMemory: String { L("ge.addMemory", en: "Memory cue here") }
    static func setHot(_ s: Int) -> String { L("ge.setHot", en: "Hot cue {s} here", ["s": String(UnicodeScalar(UInt8(65 + s)))]) }
    static var acceptAll: String { L("ge.acceptAll2", en: "Keep all auto cues as mine") }
    static var acceptHelp: String { L("ge.acceptHelp", en: "Keep every auto cue as your own (re-analysis won't touch them)") }
    static var clearAuto: String { L("ge.clearAuto2", en: "Remove auto cues (yours stay)") }
    static var clearHelp: String { L("ge.clearHelp", en: "Remove the auto cues; yours stay") }
    static var regenerate: String { L("ge.regenerate2", en: "Place auto cues again") }
    static var regenerateHelp: String { L("ge.regenerateHelp", en: "Place auto cues again on the current grid: Mix in, the phrase before the build, Build, Drop, Mix out, Break, Drop 2, sections and intro/outro loops. Your cues are never moved.") }
    static var noCuesTitle: String { L("ge.noCuesTitle", en: "No cues yet") }
    static var noCuesBody: String { L("ge.noCuesBody", en: "Let Summit place them from the track's sections, or click the waveform and use Add.") }
    static var unnamed: String { L("ge.unnamed", en: "Unnamed") }
    static var renameHelp: String { L("ge.renameHelp", en: "Double-click to rename") }
    static var auto: String { L("ge.auto", en: "Auto") }
    static var yours: String { L("ge.yours", en: "Yours") }
    static var autoHelp: String { L("ge.autoHelp", en: "Placed by Summit from the track's sections; accept it to keep it") }
    static var yoursHelp: String { L("ge.yoursHelp", en: "Your cue: analysis never moves or removes it") }
    static var acceptOne: String { L("ge.acceptOne", en: "Accept: make it your cue") }
    static var moveHere: String { L("ge.moveHere", en: "Move to the playhead") }
    static var deleteCue: String { L("ge.deleteCue", en: "Delete") }
    static func time(_ s: Double) -> String { String(format: "%d:%06.3f", Int(s) / 60, s.truncatingRemainder(dividingBy: 60)) }
    static func bar(_ n: Int) -> String { L("ge.bar", en: "bar {n}", ["n": n]) }
    static func loopBars(_ secs: Double, _ bpm: Double?) -> String {
        guard let bpm, bpm > 0 else { return "" }
        return L("ge.loopBars", en: "{n} bars", ["n": Int((secs * bpm / 240).rounded())])
    }
    /// Auto cue names are stored in English (they travel to rekordbox / USB exports) and shown as stored.
    static func autoName(_ n: String) -> String {
        L("ge.autoName", en: n)
    }
    static var key: String { L("ge.key", en: "Key") }
    static var keyYours: String { L("ge.keyYours", en: "Your key (re-analysis keeps it)") }
    static var keyImported: String { L("ge.keyImported", en: "Imported key") }
    static func keyAnalysed(_ k: String?) -> String { L("ge.keyAnalysed", en: "Analyzed key; the dashed one is Summit's analysis") }
    static var keyLockHelp: String { L("ge.keyLockHelp", en: "Locked keys are never replaced by re-analysis") }
    static var useAnalysed: String { L("ge.useAnalysed", en: "Use analyzed") }
    static var keyResetHelp: String { L("ge.keyResetHelp", en: "Back to Summit's analyzed key") }
    static func keyName(_ camelot: String) -> String {
        let names = ["1A": "A♭m", "2A": "E♭m", "3A": "B♭m", "4A": "Fm", "5A": "Cm", "6A": "Gm", "7A": "Dm", "8A": "Am", "9A": "Em", "10A": "Bm", "11A": "F♯m", "12A": "D♭m",
                     "1B": "B", "2B": "F♯", "3B": "D♭", "4B": "A♭", "5B": "E♭", "6B": "B♭", "7B": "F", "8B": "C", "9B": "G", "10B": "D", "11B": "A", "12B": "E"]
        return "\(camelot) · \(names[camelot] ?? "")"
    }
    static func section(_ kind: String?) -> String {
        switch kind {
        case "intro": return L("ge.s.intro", en: "Intro")
        case "verse": return L("ge.s.groove", en: "Groove")
        case "chorus": return L("ge.s.chorus", en: "Chorus")
        case "build": return L("ge.s.build", en: "Build")
        case "drop": return L("ge.s.drop", en: "Drop")
        case "break": return L("ge.s.break", en: "Break")
        case "bridge": return L("ge.s.bridge", en: "Bridge")
        case "outro": return L("ge.s.outro", en: "Outro")
        default: return ""
        }
    }
    static var menuItem: String { L("ge.menu", en: "Edit Grid & Cues…") }
    static var deckHelp: String { L("ge.deckHelp", en: "Edit this track's grid, key and cues") }
    static var windowTitle: String { L("ge.window", en: "Grid & Cues") }
    static var noCore: String { L("ge.noCore", en: "The library database isn't open yet.") }

    // [gridcues]
    static var keysHelp: String { L("ge.keysHelp", en: "Keys: Space play · ←/→ one beat (⇧ one bar) · 1–8 hot cue pads (set when empty, jump when set) · M memory cue · −/= zoom · ⌘Z undo. Opening this window never changes the track.") }
    static var analyseHelp: String { L("ge.analyseHelp", en: "Some analysis is missing for this track (grid, waveform or sections). Analyze it now; your grid, key and cues stay (undo brings back anything that changed).") }
    static func barBeat(_ bar: Int, _ beat: Int) -> String { L("ge.barBeat", en: "bar {b} · beat {n}", ["b": bar, "n": beat]) }
    static var quantize: String { L("ge.quantize", en: "Quantize") }
    static var quantizeHelp: String { L("ge.quantizeHelp", en: "On: new and moved cues land on the nearest beat of the grid. Off: exactly where the playhead is.") }
    static var analysisMarks: String { L("ge.analysisMarks", en: "Analysis") }
    static var analysisMarksHelp: String { L("ge.analysisMarksHelp", en: "Show what Summit's analysis found: sections, accents, vocal regions and why the grid is what it is. Hot cues and memory cues always show.") }
    static func bars(_ n: Int) -> String { n == 1 ? L("ge.bar1", en: "1 bar") : L("ge.barsN", en: "{n} bars", ["n": n]) }
    static var hotCues: String { L("ge.hotCues", en: "Hot cues") }
    static func hotCount(_ n: Int) -> String { L("ge.hotCount", en: "{n} of 8", ["n": n]) }
    static var padsEmptyHint: String { L("ge.padsEmpty", en: "No hot cues yet: click a pad (or press 1–8) to save the playhead there. Right-click the waveform to place one anywhere.") }
    static var padsHint: String { L("ge.padsHint", en: "Click a set pad to jump there, an empty one to save the playhead · right-click to rename, recolor or delete · ⇧-click deletes") }
    static var padEmpty: String { L("ge.padEmpty", en: "empty") }
    static func padSetHelp(_ i: Int, _ at: String, auto: Bool) -> String {
        L("ge.padSetHelp", en: "Hot cue {l} at {at}{auto}: click or press {n} to jump there. ⇧-click clears; right-click for more. Same pad {l} on the decks and the controller.",
          ["n": i + 1, "l": performPadLetter(i), "at": at, "auto": auto ? L("ge.padAutoNote", en: ", placed by Summit") : ""])
    }
    static func padEmptyHelp(_ i: Int) -> String {
        L("ge.padEmptyHelp", en: "Hot cue {l} is empty: click or press {n} to save the playhead here. Same pad {l} on the decks and the controller.", ["n": i + 1, "l": performPadLetter(i)])
    }
    static var jumpHere: String { L("ge.jumpHere", en: "Jump here") }
    static var jumpHelp: String { L("ge.jumpHelp", en: "Click to jump here") }
    static var moveToPlayhead: String { L("ge.moveToPlayhead", en: "Move to the playhead") }
    static var rename: String { L("ge.rename", en: "Rename…") }
    static var colour: String { L("ge.colour", en: "Color") }
    static func deletePad(_ i: Int) -> String { L("ge.deletePad", en: "Clear hot cue {l}", ["l": performPadLetter(i)]) }
    static func setPadHere(_ i: Int) -> String { L("ge.setPadHere", en: "Set hot cue {l} at the playhead", ["l": performPadLetter(i)]) }
    static func setPadAt(_ i: Int, _ old: String?) -> String {
        old.map { L("ge.setPadAtReplace", en: "Hot cue {l} (replaces {o})", ["l": performPadLetter(i), "o": $0]) } ?? L("ge.setPadAt", en: "Hot cue {l}", ["l": performPadLetter(i)])
    }
    static var setHotHere: String { L("ge.setHotHere", en: "Set hot cue here") }
    static var memoryHere: String { L("ge.memoryHere", en: "Add memory cue here") }
    static var loadHere: String { L("ge.loadHere", en: "Set load cue (CUE) here") }
    static var downbeatAtPointer: String { L("ge.downbeatAtPointer", en: "Make this beat the downbeat") }
    static func deleteNamed(_ tag: String) -> String { L("ge.deleteNamed", en: "Delete cue {t}", ["t": tag]) }
    static func autoCuesMenu(_ n: Int) -> String { L("ge.autoCuesMenu", en: "Auto cues ({n})", ["n": n]) }
    static var autoMenuHelp: String { L("ge.autoMenuHelp", en: "Cues Summit placed from the track's sections (dashed, marked Auto). They work like yours on the decks; keep them, remove them, or place them again. Your own cues are never touched.") }
    static var cueName: String { L("ge.cueName", en: "Cue name") }
    static var grid: String { L("ge.grid", en: "Grid") }
    static var shiftGrid: String { L("ge.shiftGrid", en: "Shift") }
    static var bpmEditHelp: String { L("ge.bpmEditHelp", en: "The grid's tempo. Click to type a new BPM (Return applies, Esc cancels); the beat at the playhead stays put. ⌘Z undoes it.") }
    static var memoryCues: String { L("ge.memoryCues", en: "Memory cues") }
    static var addMemoryShort: String { L("ge.addMemoryShort", en: "Memory cue") }
    static var addMemoryHelp: String { L("ge.addMemoryHelp2", en: "Add a memory cue at the playhead (M). Memory cues are markers on the waveform, separate from the 8 hot cues.") }
    static var setLoadShort: String { L("ge.setLoadShort", en: "Load cue") }
    static var setLoadHelp: String { L("ge.setLoadHelp", en: "Where the deck parks when the track loads (CUE): set it to the playhead") }
    static var noMemoryBody: String { L("ge.noMemory", en: "No memory cues. Press M or use Memory cue to mark the playhead; right-click the waveform to mark anywhere.") }
    struct CueColour { var name: String; var hex: String }
    static var cueColours: [CueColour] {
        [CueColour(name: L("ge.c.green", en: "Green"), hex: "#28E214"), CueColour(name: L("ge.c.aqua", en: "Aqua"), hex: "#10B1B0"),
         CueColour(name: L("ge.c.blue", en: "Blue"), hex: "#305AFF"), CueColour(name: L("ge.c.violet", en: "Violet"), hex: "#A48BFF"),
         CueColour(name: L("ge.c.pink", en: "Pink"), hex: "#DE44CF"), CueColour(name: L("ge.c.red", en: "Red"), hex: "#E62828"),
         CueColour(name: L("ge.c.orange", en: "Orange"), hex: "#FF8C00"), CueColour(name: L("ge.c.yellow", en: "Yellow"), hex: "#FFD200")]
    }
}
