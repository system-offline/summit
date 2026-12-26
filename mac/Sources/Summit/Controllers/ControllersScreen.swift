import PerformEngine
import SummitKit
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

/// Controllers: detected MIDI controllers and their mapping, a live "press a control to see what it does" monitor,
/// MIDI learn (click a Summit function, move a control), rekordbox map import, save/export/import, and the passive
/// Pro DJ Link listener for following CDJs.
struct CtlScreen: View {
    @Environment(LibraryStore.self) private var library
    @State private var model = CtlModel.shared
    @AppStorage("controllers.tab") private var tab = 0
    @State private var rbFilter = ""
    @State private var functionFilter = ""
    @State private var previewMap: ControllerMapDoc?

    private var effectiveMap: ControllerMapDoc? {
        if model.audioOn { return model.map }
        if let p = previewMap { return p }
        return model.saved.first ?? model.builtin.first
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            if tab == 0 { midi } else { CtlLinkView(model: model, library: library.tracks) }
        }
        .uiAnchor("ctl.screen")
        .background(Tokens.bg)
        .onScreenShown { model.appear() }   // [fixedlayout] kept alive: shown / hidden, not appear / disappear
        .onScreenHidden { model.disappear() }
        .onExitCommand { if model.learning != nil { model.cancelLearn() } }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            for p in providers {
                _ = p.loadObject(ofClass: URL.self) { url, _ in
                    if let url, url.pathExtension == "json" { Task { @MainActor in CtlModel.shared.importFile(url) } }
                }
            }
            return true
        }
        .sheet(isPresented: Binding(get: { model.importReport != nil }, set: { if !$0 { model.importReport = nil } })) {
            if let r = model.importReport { CtlImportSheet(model: model, report: r) }
        }
        .onChange(of: model.saved) { old, new in
            if !model.audioOn, let added = new.first(where: { m in !old.contains(where: { $0.id == m.id }) }) {
                previewMap = added
            }
        }
    }

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            // [fixlight] At the content's left edge (a fixed 300 pt frame centred it ~85 pt in; QA lighting.md 14).
            Segmented(selection: $tab, options: [(0, CtlS.tabMidi), (1, CtlS.tabLink)], compact: true).fixedSize()
                .uiAnchor("ctl.tabs")
            Spacer()
            if let e = model.error {
                Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger).lineLimit(2)
                IconButton("xmark", size: 9) { model.clearMessage() }
            } else if let m = model.message {
                Text(m).font(Typo.body(11)).foregroundStyle(Tokens.muted).lineLimit(1)
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: Tokens.topBarHeight)
    }

    // MARK: MIDI

    private var midi: some View {
        HStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    devices
                    Hairline(color: Tokens.lineSoft)
                    maps
                    Hairline(color: Tokens.lineSoft)
                    rekordbox
                }
                .padding(Tokens.s3)
            }
            .frame(width: 280)
            Hairline(.vertical)
            VStack(spacing: 0) {
                if !model.audioOn {
                    audioOffBanner
                    Hairline()
                }
                mapHeader
                Hairline()
                if model.audioOn {
                    CtlMonitorView(model: model)
                    Hairline()
                }
                CtlFunctionTable(model: model, activeMap: effectiveMap, filter: $functionFilter)
            }
        }
    }

    private var audioOffBanner: some View {
        HStack(spacing: Tokens.s3) {
            Image(systemName: "slider.vertical.3")
                .font(.system(size: 12))
                .foregroundStyle(Tokens.muted)
            Text(CtlS.needsAudio)
                .font(Typo.body(11.5))
                .foregroundStyle(Tokens.muted)
                .lineLimit(2)
            Spacer(minLength: Tokens.s2)
            FlatButton(CtlS.startAudio, icon: "power", kind: .primary, compact: true) {
                PerformModel.shared.startAudio()
                model.poll()
            }
            .fixedSize()
        }
        .padding(.horizontal, Tokens.s4)
        .padding(.vertical, Tokens.s2)
        .background(Tokens.panel)
        .uiAnchor("ctl.audioOffBanner")
    }

    private var devices: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(CtlS.devices).labelStyle(9.5)
            let ports = model.state?.ports ?? []
            if !model.audioOn {
                // [fixlight] The pane on the right explains it (with Start audio); here just the state (QA 16).
                Text(CtlS.audioOffShort).font(Typo.body(11)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            } else if ports.isEmpty {
                Text(CtlS.noPorts).font(Typo.body(11)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(ports, id: \.self) { p in
                let on = model.state?.connected == true && model.state?.port == p
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 7) {
                        PerformLED(on: on)
                        Text(p).font(Typo.body(12, on ? .medium : .regular)).foregroundStyle(on ? Tokens.hi : Tokens.text).lineLimit(1)
                        Spacer()
                        if CtlModel.isXdjAz(p) {
                            EmptyView()
                        } else if on {
                            Text(CtlS.connected).font(Typo.body(10.5)).foregroundStyle(Tokens.green)
                        } else {
                            FlatButton(CtlS.connect, compact: true) { model.connect(p) }
                        }
                    }
                    if CtlModel.isXdjAz(p) {
                        Text(CtlS.azNote).font(Typo.body(10)).foregroundStyle(Tokens.faint).padding(.leading, 14)
                    }
                }
            }
        }
    }

    private var maps: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(CtlS.maps).labelStyle(9.5)
            HStack {
                FlatButton(CtlS.importFile, icon: "square.and.arrow.down", compact: true) { model.importFile() }
                FlatButton(CtlS.export, icon: "square.and.arrow.up", compact: true) { model.exportMap() }.disabled(model.map == nil)
            }
            Text(CtlS.savedMaps).labelStyle(8.5, color: Tokens.muted).padding(.top, 4)   // [fixlight] a sub-heading, not body text
            if model.saved.isEmpty {
                Text(CtlS.noSaved).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(model.saved) { m in mapRow(m, deletable: true) }
            Text(CtlS.builtinMaps).labelStyle(8.5, color: Tokens.muted).padding(.top, 4)
            ForEach(model.builtin) { m in mapRow(m, deletable: false) }
        }
    }

    private func mapRow(_ m: ControllerMapDoc, deletable: Bool) -> some View {
        let active = effectiveMap?.id == m.id
        return HStack(spacing: 6) {
            Button {
                if model.audioOn {
                    if !active { model.use(m) }
                } else {
                    previewMap = m
                }
            } label: {
                Text(m.name).font(Typo.body(11.5, active ? .medium : .regular))
                    .foregroundStyle(active ? Tokens.hi : Tokens.text)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if !active && model.audioOn { FlatButton(CtlS.use, compact: true) { model.use(m) } }
            if deletable {
                IconButton("trash", size: 9) {
                    if previewMap?.id == m.id { previewMap = nil }
                    model.deleteSaved(m)
                }
            }
        }
    }

    private var rekordbox: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(CtlS.rekordbox).labelStyle(9.5)
            Text(CtlS.rekordboxHelp).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            if model.rekordboxError != nil {
                Text(CtlS.rekordboxMissing).font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
            } else {
                NativeTextField(CtlS.filter, text: $rbFilter, fontSize: 11.5)   // [aksearch] native, no body per key
                    .padding(.horizontal, 6).frame(height: 24)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
                let files = model.rekordboxFiles.filter { rbFilter.isEmpty || $0.name.localizedCaseInsensitiveContains(rbFilter) }
                ForEach(files) { f in
                    Button { model.importRekordbox(f) } label: {
                        HStack {
                            Text(f.name).font(Typo.body(11.5)).foregroundStyle(Tokens.text).lineLimit(1)
                            Spacer()
                            Image(systemName: "chevron.right").font(.system(size: 8)).foregroundStyle(Tokens.faint)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .frame(height: 20)
                }
            }
        }
    }

    private var mapHeader: some View {
        HStack(spacing: Tokens.s3) {
            if let m = effectiveMap {
                VStack(alignment: .leading, spacing: 1) {
                    Text(m.name).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi)
                    Text("\(m.source ?? "") · " + CtlS.mapInfo(m.inputs.count, m.outputs?.count ?? 0))
                        .font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
                }
            } else {
                Text(CtlS.noMap).font(Typo.body(13)).foregroundStyle(Tokens.muted)
            }
            Spacer()
            if model.audioOn, let s = model.state {
                if s.shift { Text("SHIFT").labelStyle(9, color: Tokens.cyan) }
                Text(s.vinyl ? "VINYL" : "CDJ").labelStyle(9, color: Tokens.faint)
            } else if !model.audioOn && effectiveMap != nil {
                Text(L("ctl.preview", en: "Preview")).labelStyle(9, color: Tokens.faint)
            }
            if model.audioOn {
                FlatButton(CtlS.undo, icon: "arrow.uturn.backward", compact: true) { model.undo() }
                    .disabled(model.undoStack.isEmpty)
                    .screenShortcut("z", modifiers: .command)   // [fixedlayout] not while hidden (kept alive)
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 48)
    }
}

/// The live monitor: the last control moved, large, and the recent ones below.
struct CtlMonitorView: View {
    let model: CtlModel
    static let history = 4
    static let rowH: CGFloat = 15
    /// Fixed, so the table below doesn't move when the first message arrives.
    static let height: CGFloat = 15 + 4 + 22 + 4 + CGFloat(history) * rowH + 2 * Tokens.s2

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(CtlS.monitor).labelStyle(9.5)
            if let e = model.monitor.last {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(e.control).font(Typo.mono(15)).foregroundStyle(Tokens.tube)
                    Text("\(e.value)").font(Typo.mono(12)).foregroundStyle(Tokens.faint).frame(width: 28, alignment: .leading)
                    Image(systemName: "arrow.right").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    Text(describe(e)).font(Typo.body(15, .medium)).foregroundStyle(e.command == nil ? Tokens.muted : Tokens.green)
                        .lineLimit(1)
                }
                // [fixlight] The last few, whole rows only (a 64 pt scroller cut its last row in half; QA 15).
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(model.monitor.suffix(Self.history + 1).reversed().dropFirst()) { e in
                        HStack(spacing: 8) {
                            Text(e.bytes).font(Typo.mono(10.5)).foregroundStyle(Tokens.tube).frame(width: 70, alignment: .leading)
                            Text(describe(e)).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                        }
                        .frame(height: Self.rowH)
                        .uiAnchor("ctl.monitor.row")
                    }
                }
                .frame(maxWidth: .infinity, minHeight: CGFloat(Self.history) * Self.rowH, alignment: .topLeading)
            } else {
                Text(CtlS.monitorEmpty).font(Typo.body(12)).foregroundStyle(Tokens.faint)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .frame(height: Self.height, alignment: .top)
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s2)
        .textSelection(.enabled)
    }

    /// The user-facing name of a controller action id (nil if unknown: then nothing, not the raw id).
    static func actionName(_ id: String?, _ actions: [ControllerAction]) -> String? {
        guard let id, let a = actions.first(where: { $0.id == id }) else { return nil }
        return a.en
    }

    private func describe(_ e: ControllerMonitorEntry) -> String {
        var parts: [String] = []
        if !e.label.isEmpty { parts.append(e.label) }
        // [fixlight] The function's name, never its id ("Play A · toggle_play"; QA 15): only when there's no label.
        if parts.isEmpty, let c = e.command, let name = Self.actionName(c["type"]?.string, model.actions) { parts.append(name) }
        if let n = e.note { parts.append(n) }
        return parts.isEmpty ? CtlS.noCommand : parts.joined(separator: " · ")
    }
}

/// Every Summit function with the controls bound to it per deck. Click a cell, move a control: learned.
struct CtlFunctionTable: View {
    let model: CtlModel
    var activeMap: ControllerMapDoc?
    @Binding var filter: String

    struct Row: Identifiable {
        let action: ControllerAction
        let params: ControllerJSON?
        let title: String
        var id: String { action.id + (params?.short ?? "") }
    }

    private var rows: [(String, [Row])] {
        let all = CKFunctionsView.groups(model.actions)
        let q = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return all }
        return all.compactMap { group, items in
            if group.localizedCaseInsensitiveContains(q) { return (group, items) }
            let filtered = items.filter { $0.title.localizedCaseInsensitiveContains(q) }
            return filtered.isEmpty ? nil : (group, filtered)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text(CtlS.functions).labelStyle(9.5)
                // [fixlight] Wraps to a second line rather than cutting off what happens to your changes (QA 15).
                Text(model.audioOn ? CtlS.functionsHelp : L("ctl.functions.readonly", en: "Start audio to learn or edit bindings."))
                    .font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true).uiAnchor("ctl.functionsHelp")
                Spacer(minLength: Tokens.s2)
                if model.learning != nil {
                    Text(CtlS.learnArmed).font(Typo.body(11.5, .medium)).foregroundStyle(Tokens.sign)
                    FlatButton(CtlS.cancel, compact: true) { model.cancelLearn() }
                } else {
                    NativeTextField(CtlS.filter, text: $filter, fontSize: 11.5)
                        .padding(.horizontal, 6)
                        .frame(width: 180, height: 22)
                        .overlay(Rectangle().strokeBorder(Tokens.line))
                }
            }
            .padding(.horizontal, Tokens.s4).frame(minHeight: 32).padding(.vertical, 2)
            Hairline(color: Tokens.lineSoft)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rows, id: \.0) { g in
                        Text(g.0.uppercased()).labelStyle(9, color: Tokens.faint).padding(.top, 10).padding(.bottom, 3)
                        ForEach(g.1) { r in row(r) }
                    }
                    if let un = activeMap?.unmapped, !un.isEmpty { unmapped(un) }
                }
                .padding(.horizontal, Tokens.s4).padding(.bottom, Tokens.s4)
            }
        }
    }

    private func bindings(for r: Row, deck: Int?) -> [ControllerBinding] {
        if model.audioOn { return model.bindings(r.action.id, deck: deck, params: r.params) }
        guard let m = activeMap else { return [] }
        let route = m.routing ?? []
        return m.inputs.filter { b in
            guard b.action == r.action.id else { return false }
            if let deck {
                let sd = b.deck.map { $0 < route.count ? (route[$0] ?? -1) : $0 }
                if sd != deck { return false }
            }
            if let params = r.params, b.params != params { return false }
            return true
        }
    }

    private func row(_ r: Row) -> some View {
        let pair = min(1, max(0, model.deckPair))
        let d0 = pair * 2, d1 = pair * 2 + 1
        return HStack(spacing: 0) {
            Text(r.title).font(Typo.body(12)).foregroundStyle(Tokens.text).frame(width: 220, alignment: .leading).lineLimit(1)
            if r.action.deck {
                cell(r, deck: d0, title: performDeckLetter(d0))
                cell(r, deck: d1, title: performDeckLetter(d1))
            } else {
                cell(r, deck: nil, title: CtlS.global)
            }
            Spacer(minLength: 0)
        }
        .frame(height: 26)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    private func cell(_ r: Row, deck: Int?, title: String) -> some View {
        let bound = bindings(for: r, deck: deck)
        let armed = model.audioOn && (model.learning.map { $0.action == r.action.id && $0.deck == deck && ($0.params ?? .null) == (r.params ?? .null) } ?? false)
        return CtlCell(title: title, bound: bound, armed: armed, canEdit: model.audioOn,
                       learn: { if model.audioOn { model.learn(r.action, deck: deck, params: r.params) } },
                       remove: { if model.audioOn { model.remove($0) } })
            .frame(width: r.action.deck ? 190 : 380, alignment: .leading)
    }

    private func unmapped(_ un: [ControllerUnmapped]) -> some View {
        DisclosureGroup {
            let byReason = Dictionary(grouping: un, by: { $0.reason })
            VStack(alignment: .leading, spacing: 2) {
                ForEach(byReason.keys.sorted(), id: \.self) { k in
                    Text(k).font(Typo.body(10.5, .medium)).foregroundStyle(Tokens.muted).padding(.top, 4)
                    Text(byReason[k]!.map(\.function).prefix(60).joined(separator: ", ") + (byReason[k]!.count > 60 ? " …" : ""))
                        .font(Typo.body(10.5)).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                }
            }
            .textSelection(.enabled)
        } label: {
            Text("\(CtlS.unmappedTitle) (\(un.count))").labelStyle(9, color: Tokens.faint)
        }
        .padding(.top, 12)
    }
}

/// One function × deck cell: the bound controls (× to remove), click to learn.
struct CtlCell: View {
    let title: String
    let bound: [ControllerBinding]
    let armed: Bool
    var canEdit: Bool = true
    let learn: () -> Void
    let remove: (ControllerBinding) -> Void
    @State private var hover = false

    var body: some View {
        HStack(spacing: 4) {
            Text(title).font(Typo.label(9)).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize()   // "Global" wrapped in the decks' 14 pt
                .frame(minWidth: 14)
            if armed {
                Text(CtlS.learnArmed).font(Typo.body(10.5, .medium)).foregroundStyle(Tokens.sign).lineLimit(1)
            } else if bound.isEmpty {
                Text(hover && canEdit ? "+" : "—").font(Typo.body(11)).foregroundStyle(hover && canEdit ? Tokens.tube : Tokens.faint)
            } else {
                ForEach(bound, id: \.self) { b in
                    HStack(spacing: 2) {
                        Text((b.layer == "shift" ? "⇧ " : "") + b.midi + (b.lsb != nil ? "+" : ""))
                            .font(Typo.mono(10.5)).foregroundStyle(Tokens.tube)
                        if hover && canEdit {
                            Button { remove(b) } label: { Image(systemName: "xmark").font(.system(size: 7, weight: .bold)) }
                                .buttonStyle(.plain).foregroundStyle(Tokens.muted)
                        }
                    }
                    .tip(b.label)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 6)
        .frame(maxHeight: .infinity)
        .background(armed ? Tokens.sign.opacity(0.18) : (hover && canEdit) ? Tokens.tint(0.05) : .clear)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture { if canEdit { learn() } }
    }
}

/// rekordbox import result: what mapped and what didn't, then "use".
struct CtlImportSheet: View {
    let model: CtlModel
    let report: RekordboxImport

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(report.map.name).font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi)
            Text(CtlS.importSummary(report.mapped, report.leds, report.unmapped)).font(Typo.body(12)).foregroundStyle(Tokens.text)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(report.map.notes ?? [], id: \.self) { n in
                Text(n).font(Typo.body(11)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Hairline(color: Tokens.lineSoft)
            Text(CtlS.unmappedTitle).labelStyle(9.5)
            ScrollView {
                let names = Array(Set((report.map.unmapped ?? []).map { $0.function.split(separator: " ").first.map(String.init) ?? $0.function })).sorted()
                Text(names.joined(separator: ", ")).font(Typo.body(11)).foregroundStyle(Tokens.faint)
                    .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
            }
            .frame(height: 160)
            HStack {
                Spacer()
                FlatButton(CtlS.close) { model.importReport = nil }.keyboardShortcut(.cancelAction)
                FlatButton(CtlS.adopt, kind: .primary) { model.adoptImport() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(Tokens.s4)
        .frame(width: 520)
        .background(Tokens.panel)
    }
}
