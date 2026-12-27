// The Export sheet: playlists on the left; on the right where to (USB stick for CDJ/XDJ, or a rekordbox XML),
// "Preview changes" (dry run: what's new / updated / removed and why a track is worse than it could be), Export with
// progress, and the read-back check. Flat: hairlines, no panels.
import AppKit
import PerformEngine
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

/// The button that opens the sheet (Sync header). Owns its sheet state so the hook in other screens is one line.
struct ExpOpenButton: View {
    @Environment(AppModel.self) private var app
    @State private var open = false

    var body: some View {
        FlatButton(L("exp.open", en: "CDJ / rekordbox"), icon: "externaldrive.badge.plus", kind: .ghost, compact: true) { open = true }
            .tip(L("exp.openTip", en: "Put playlists on a USB stick for CDJ / XDJ players, or save a rekordbox XML"))
            .sheet(isPresented: $open) { ExpSheet(core: app.core.core) { open = false } }
            .overlay(alignment: .topTrailing) {
                // Snapshot-only (SUMMIT_EXPORT_SHOT, with SUMMIT_CORE_DB on a scratch copy): sheets are separate windows the
                // offscreen snapshot can't capture, so the sheet is drawn over the screen instead.
                if ExpSheet.shot != nil, let core = app.core.core {
                    ExpSheet(core: core) {}.frame(width: 980, height: 680).border(Tokens.line)
                }
            }
    }
}

struct ExpSheet: View {
    @State private var m: ExpModel
    let close: () -> Void
    @State private var dropTarget = false
    @State private var filter: ExpFilter = .changes
    @State private var openTrack: String?

    enum ExpFilter: Hashable { case changes, problems, all }

    /// `SUMMIT_EXPORT_SHOT=usb|xml:<target path>:<playlist ids,…>[:export]` (snapshots only).
    static let shot = ProcessInfo.processInfo.environment["SUMMIT_EXPORT_SHOT"]

    init(core: SummitCore?, close: @escaping () -> Void) {
        _m = State(initialValue: ExpModel(core: core))
        self.close = close
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(L("exp.title", en: "Export for CDJ / rekordbox")).font(Typo.label(13))
                Spacer()
                IconButton("xmark", help: L("exp.close", en: "Close")) { m.stop(); close() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 40)
            Hairline()
            if m.core == nil {
                EmptyState(L("exp.noCore", en: "Summit's library database isn't open"),
                           symbol: "externaldrive.badge.xmark",
                           message: L("exp.noCoreMsg", en: "Export reads Summit's own database. Open it in Settings › Library database."))
            } else {
                HStack(spacing: 0) {
                    playlistColumn.frame(width: 280)
                    Hairline(.vertical)
                    rightColumn
                }
            }
        }
        .frame(minWidth: 860, idealWidth: 980, minHeight: 560, idealHeight: 680)
        .background(Tokens.bg)
        .task {
            ExpModel.shown = m
            await m.load()
            if let shot = Self.shot { m.applyShot(shot) }
        }
        .onDisappear {
            m.stop()
            if ExpModel.shown === m { ExpModel.shown = nil }
            // [swshell] The export goes on without the sheet (reopening shows it again): say so.
            if m.running {
                LiveMode.shared.toasts?.show(L("exp.goesOn", en: "The export goes on in the background. Open Export again to see how far it is; keep the stick plugged in."))
                m.watchWithoutSheet(LiveMode.shared.toasts)
            }
        }
    }

    // MARK: playlists

    var playlistColumn: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(L("exp.playlists", en: "Playlists")).font(Typo.label())
                Spacer()
                if !m.selected.isEmpty {
                    FlatButton(L("exp.none", en: "None"), kind: .ghost, compact: true) { m.selected = []; m.plan = nil }
                }
                if m.playlists.contains(where: \.export) {
                    FlatButton(L("exp.flagged", en: "Usual"), kind: .ghost, compact: true) { m.selectFlagged() }
                        .tip(L("exp.flaggedTip", en: "The playlists marked for export"))
                }
            }
            .padding(.horizontal, Tokens.s3).frame(height: 34)
            Hairline(color: Tokens.lineSoft)
            if m.playlists.isEmpty {
                EmptyState(L("exp.noPlaylists", en: "No playlists yet"), symbol: "music.note.list",
                           message: L("exp.noPlaylistsMsg", en: "Make playlists in Summit first; they're what goes on the stick."))
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(m.playlists) { p in playlistRow(p) }
                    }
                }
            }
            Hairline(color: Tokens.lineSoft)
            Text(selectionLine).font(Typo.small).foregroundStyle(Tokens.muted)
                .padding(.horizontal, Tokens.s3).frame(height: 28)
        }
    }

    var selectionLine: String {
        let n = m.playlists.filter { !$0.isFolder && m.selected.contains($0.id) }
        return L("exp.selLine", en: "{p} playlists · {t} entries", ["p": n.count, "t": n.map(\.count).reduce(0, +)])
    }

    func playlistRow(_ p: ExpPlaylist) -> some View {
        let on = m.selected.contains(p.id)
        return Button { m.toggle(p) } label: {
            HStack(spacing: 6) {
                Image(systemName: on ? "checkmark.square.fill" : "square").foregroundStyle(on ? Tokens.sign : Tokens.faint)
                Image(systemName: p.isFolder ? "folder" : "music.note.list").font(.system(size: 10)).foregroundStyle(Tokens.muted)
                Text(p.name).lineLimit(1)
                Spacer(minLength: 4)
                if !p.isFolder { Text("\(p.count)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint) }
            }
            .font(Typo.body(12))
            .padding(.leading, Tokens.s3 + CGFloat(m.depth(p)) * 14).padding(.trailing, Tokens.s3)
            .frame(height: Tokens.rowHeight).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: right side

    var rightColumn: some View {
        VStack(alignment: .leading, spacing: 0) {
            targetSection
            Hairline(color: Tokens.lineSoft)
            actionRow
            Hairline(color: Tokens.lineSoft)
            results
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    var targetSection: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Segmented(selection: Binding(get: { m.kind }, set: { m.kind = $0; m.plan = nil }),
                      options: [(.usb, L("exp.usb", en: "USB stick for CDJ / XDJ")), (.xml, L("exp.xml", en: "rekordbox XML"))], compact: true)
            if m.kind == .usb { usbTarget } else { xmlTarget }
        }
        .padding(Tokens.s3)
        .background(dropTarget ? Tokens.selection : .clear)
        .onDrop(of: [.fileURL], isTargeted: $dropTarget) { providers in
            guard let pr = providers.first else { return false }
            _ = pr.loadObject(ofClass: URL.self) { url, _ in
                if let url { Task { @MainActor in m.dropped(url) } }
            }
            return true
        }
    }

    @ViewBuilder var usbTarget: some View {
        if m.volumes.isEmpty && m.usbPath == nil {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "externaldrive").foregroundStyle(Tokens.faint)
                Text(L("exp.plugIn", en: "Plug in a USB stick (FAT32 or exFAT), or drop a folder here to try it out"))
                    .font(Typo.small).foregroundStyle(Tokens.muted)
                Spacer()
                FlatButton(L("exp.rescan", en: "Look again"), icon: "arrow.clockwise", kind: .ghost, compact: true) { Task { await m.refreshVolumes() } }
                FlatButton(L("exp.folder", en: "Folder…"), kind: .ghost, compact: true) { m.chooseFolder() }
            }
        } else {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(m.volumes) { v in volumeRow(v) }
                if let p = m.usbPath, !m.volumes.contains(where: { $0.path == p }) {
                    HStack(spacing: 6) {
                        Image(systemName: "largecircle.fill.circle").foregroundStyle(Tokens.sign)
                        Image(systemName: "folder").foregroundStyle(Tokens.muted)
                        Text(p).lineLimit(1).truncationMode(.middle)
                    }.font(Typo.body(12)).frame(height: Tokens.rowHeight)
                }
                HStack {
                    FlatButton(L("exp.rescan", en: "Look again"), icon: "arrow.clockwise", kind: .ghost, compact: true) { Task { await m.refreshVolumes() } }
                    FlatButton(L("exp.folder", en: "Folder…"), kind: .ghost, compact: true) { m.chooseFolder() }
                    Spacer()
                    Toggle(L("exp.devlib", en: "CDJ-3000 and older (export.pdb)"), isOn: Binding(get: { m.deviceLibrary }, set: { m.deviceLibrary = $0; m.plan = nil }))
                    Toggle(L("exp.onelib", en: "XDJ-AZ / OPUS-QUAD (OneLibrary)"), isOn: Binding(get: { m.oneLibrary }, set: { m.oneLibrary = $0; m.plan = nil }))
                }
                .toggleStyle(.checkbox).font(Typo.small)
                if (m.selectedVolume?.foreignRekordbox ?? false) || (m.plan?.foreign ?? false) {
                    HStack(spacing: 6) {
                        Image(systemName: "exclamationmark.triangle").foregroundStyle(Tokens.danger)
                        Text(L("exp.foreign", en: "The rekordbox library on this stick isn't as Summit left it: rekordbox or a player wrote it. Exporting replaces its databases (a copy is kept on the stick); no music file of it is touched."))
                            .font(Typo.small).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
                        Toggle(L("exp.replace", en: "Replace it"), isOn: $m.replaceForeign).toggleStyle(.checkbox).font(Typo.small)
                    }
                }
            }
        }
    }

    func volumeRow(_ v: ExpVolume) -> some View {
        let on = m.usbPath == v.path
        return Button { m.usbPath = v.path; m.plan = nil } label: {
            HStack(spacing: 6) {
                Image(systemName: on ? "largecircle.fill.circle" : "circle").foregroundStyle(on ? Tokens.sign : Tokens.faint)
                Image(systemName: "externaldrive").foregroundStyle(Tokens.muted)
                Text(v.name)
                Text(!v.usable ? L("exp.holdsLibrary", en: "your music library is on it: Summit never writes there")
                     : v.foreignRekordbox ? (v.summitStick ? L("exp.changedStick", en: "changed by rekordbox or a player since Summit wrote it") : L("exp.rbStick", en: "has a rekordbox library"))
                     : v.summitStick ? L("exp.summitStick", en: "Summit stick: updates only what changed")
                     : L("exp.newStick", en: "new"))
                    .font(Typo.small).foregroundStyle(v.foreignRekordbox ? Tokens.danger : Tokens.muted)
                Spacer()
            }
            .font(Typo.body(12)).frame(height: Tokens.rowHeight).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!v.usable).opacity(v.usable ? 1 : 0.6)
    }

    var xmlTarget: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            xmlRow
            if m.xmlExists && !m.running {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(m.replaceXML ? Tokens.muted : Tokens.danger)
                    Text(L("exp.xmlThere", en: "There is already a file with this name.")).font(Typo.small).foregroundStyle(Tokens.text)
                    Toggle(L("exp.replace", en: "Replace it"), isOn: $m.replaceXML).toggleStyle(.checkbox).font(Typo.small)
                }
            }
        }
    }

    var xmlRow: some View {
        HStack(spacing: Tokens.s2) {
            Image(systemName: "doc.text").foregroundStyle(Tokens.muted)
            if let p = m.xmlPath {
                Text(p).font(Typo.body(12)).lineLimit(1).truncationMode(.middle)
            } else {
                Text(L("exp.xmlHint", en: "Pick where to save it, then import it in rekordbox (Preferences › Advanced › rekordbox xml). Ratings and colors are never written."))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
            FlatButton(L("exp.saveAs", en: "Save as…"), kind: .ghost, compact: true) { m.chooseXML() }
        }
    }

    var actionRow: some View {
        HStack(spacing: Tokens.s2) {
            if m.running, let p = m.progress {
                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        Text(ExpText.phase(p.phase)).font(Typo.small)
                        if let c = p.current { Text(c).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1) }
                        Spacer()
                        if p.bytesTotal > 0 { Text("\(ExpText.bytes(p.bytesDone)) / \(ExpText.bytes(p.bytesTotal))").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted) }
                    }
                    ProgressView(value: p.total > 0 ? Double(p.done) / Double(p.total) : 0).progressViewStyle(.linear).tint(Tokens.sign)
                }
                FlatButton(L("exp.cancel", en: "Stop"), kind: .danger, compact: true) { m.cancel() }
            } else if m.running {
                ProgressView().controlSize(.small)
                Text(ExpText.phase("starting")).font(Typo.small)
                Spacer()
            } else {
                if let e = m.error {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(Tokens.danger)
                    Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(2)
                } else if m.selected.isEmpty {
                    Text(L("exp.tickHint", en: "Tick the playlists to export")).font(Typo.small).foregroundStyle(Tokens.muted)
                } else if m.targetPath == nil {
                    Text(m.kind == .usb ? L("exp.pickUSB", en: "Choose the stick") : L("exp.pickXMLShort", en: "Choose where to save"))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
                Spacer()
                FlatButton(m.planning ? L("exp.previewing", en: "Checking…") : L("exp.preview", en: "Preview changes"), icon: "eye", kind: .outline, compact: true) { m.preview() }
                    .disabled(m.targetPath == nil || m.selected.isEmpty || m.planning)
                    .tip(L("exp.previewTip", en: "See what would be added, updated and removed, and why, without writing anything"))
                FlatButton(L("exp.go", en: "Export"), icon: "square.and.arrow.down", kind: .primary, compact: true) { m.start() }
                    .disabled(!m.canRun)
            }
        }
        .padding(.horizontal, Tokens.s3).frame(minHeight: 44)
    }

    // MARK: results

    var report: ExpReport? { m.progress?.report ?? m.plan?.report }

    @ViewBuilder var results: some View {
        if let r = report {
            VStack(alignment: .leading, spacing: 0) {
                summary(r)
                if let v = r.verify { verifyBlock(v) }
                Hairline(color: Tokens.lineSoft)
                HStack {
                    Segmented(selection: $filter, options: [(.changes, L("exp.f.changes", en: "Changes")), (.problems, L("exp.f.problems", en: "Needs attention")), (.all, L("exp.f.all", en: "All"))], compact: true)
                    Spacer()
                }
                .padding(.horizontal, Tokens.s3).frame(height: 34)
                let rows = rowsFor(r)
                if rows.isEmpty {
                    Text(filter == .problems ? L("exp.noProblems", en: "Nothing to fix: every track has a grid, key and waveform.")
                         : L("exp.noChanges", en: "Nothing changed since the last export."))
                        .font(Typo.small).foregroundStyle(Tokens.muted).padding(Tokens.s3)
                    Spacer()
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(rows) { c in changeRow(c, verify: r.verify) }
                        }
                    }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                Text(L("exp.howTitle", en: "How it works")).font(Typo.label())
                Text(L("exp.how", en: "Summit writes the stick itself: the music files, beat grids, waveforms (incl. 3-band color), cues, loops and phrases from its own analysis, and both player databases. Next time only what changed is copied, and tracks you took out are removed. Nothing is written until you press Export; Preview shows what would change first."))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            .padding(Tokens.s3)
            Spacer()
        }
    }

    func rowsFor(_ r: ExpReport) -> [ExpChange] {
        let all = r.changes ?? []
        switch filter {
        case .changes: return all.filter { $0.what != "unchanged" }
        case .problems: return all.filter { !$0.reasons.isEmpty || r.verify?.tracks[$0.uid] != nil }
        case .all: return all
        }
    }

    func summary(_ r: ExpReport) -> some View {
        let dry = r.dryRun ?? false
        var parts: [String] = []
        if let a = r.added, a > 0 { parts.append(L("exp.s.added", en: "{n} new", ["n": a])) }
        if let u = r.updated, u > 0 { parts.append(L("exp.s.updated", en: "{n} updated", ["n": u])) }
        if let x = r.removed, x > 0 { parts.append(L("exp.s.removed", en: "{n} removed", ["n": x])) }
        if let s = r.unchanged, s > 0 { parts.append(L("exp.s.unchanged", en: "{n} unchanged", ["n": s])) }
        if let s = r.skipped, s > 0 { parts.append(L("exp.s.skipped", en: "{n} skipped", ["n": s])) }
        if let k = r.kept, k > 0 { parts.append(L("exp.s.kept", en: "{n} kept (missing on this Mac)", ["n": k])) }
        let pl = (r.playlistsAdded ?? []).map { "+ \($0)" } + (r.playlistsChanged ?? []).map { "~ \($0)" } + (r.playlistsRemoved ?? []).map { "− \($0)" }
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(dry ? L("exp.wouldDo", en: "Would export") : L("exp.did", en: "Exported")).font(Typo.label())
                Text(parts.joined(separator: " · ")).font(Typo.small)
                Spacer()
                if !dry, let b = r.copiedBytes, b > 0 { Text(L("exp.copied", en: "{b} copied", ["b": ExpText.bytes(b)])).font(Typo.small).foregroundStyle(Tokens.muted) }
                if !dry, let ms = r.ms { Text(String(format: "%.1f s", Double(ms) / 1000)).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint) }
            }
            if !pl.isEmpty {
                Text(L("exp.plChanges", en: "Playlists: {l}", ["l": pl.joined(separator: "  ")])).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
            }
            if dry, let need = r.needBytes, let free = r.freeBytes, r.room == "no" || r.room == "after_removing" {
                Text(r.room == "no"
                     ? L("exp.noRoom", en: "Not enough space: this needs {n} and {f} is free.", ["n": ExpText.bytes(need), "f": ExpText.bytes(free)])
                     : L("exp.roomAfter", en: "Tight on space: what was taken out is removed before the new songs are copied."))
                    .font(Typo.small).foregroundStyle(r.room == "no" ? Tokens.danger : Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            if !dry, let l = r.leftAlone, !l.isEmpty {
                Text(L("exp.leftAlone", en: "{n} files or analyses on the stick stay: they aren't as Summit left them, so it doesn't delete them.", ["n": l.count]))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).help(l.joined(separator: "\n"))
            }
            if !dry, let k = r.replacedKept {
                Text(L("exp.replacedKept", en: "The databases that were replaced are kept on the stick in {p}.", ["p": k]))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            if !dry, r.verify?.ok != false, m.volumes.contains(where: { $0.path == r.target }) {
                Text(L("exp.canEject", en: "Everything is on the stick. Eject it before you pull it out."))
                    .font(Typo.small).foregroundStyle(Tokens.green)
            }
            if let d = r.playlistsDoubled, !d.isEmpty {
                Text(L("exp.doubled", en: "Players list a song once per playlist; these have one more than once: {l}", ["l": d.joined(separator: ", ")]))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2).help(d.joined(separator: "\n"))
            }
        }
        .padding(Tokens.s3)
    }

    func verifyBlock(_ v: ExpVerify) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Image(systemName: v.ok ? "checkmark.seal" : "xmark.seal").foregroundStyle(v.ok ? Tokens.green : Tokens.danger)
                Text(v.ok ? L("exp.v.ok", en: "Read back and checked: everything matches")
                          : L("exp.v.bad", en: "Read-back found problems")).font(Typo.small)
            }
            ForEach(v.checks, id: \.name) { c in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: c.ok ? "checkmark" : "xmark").font(.system(size: 9)).foregroundStyle(c.ok ? Tokens.green : Tokens.danger)
                    Text(c.name).font(Typo.small)
                    Text(c.detail).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.tail)
                }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.bottom, Tokens.s2)
    }

    @ViewBuilder func changeRow(_ c: ExpChange, verify: ExpVerify?) -> some View {
        let open = openTrack == c.id
        let problems = c.reasons + (verify?.tracks[c.uid] ?? [])
        Button { openTrack = open ? nil : c.id } label: {
            HStack(spacing: 8) {
                Text(ExpText.what(c.what)).font(Typo.small).foregroundStyle(c.what == "skipped" || c.what == "removed" ? Tokens.danger : c.what == "unchanged" ? Tokens.faint : Tokens.cyan)
                    .frame(width: 84, alignment: .leading)
                Text(c.title).font(Typo.body(12)).lineLimit(1)
                Spacer(minLength: 4)
                if !problems.isEmpty {
                    Image(systemName: "exclamationmark.circle").font(.system(size: 10)).foregroundStyle(c.reasons.contains("file_missing") ? Tokens.danger : Tokens.muted)
                    Text("\(problems.count)").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                }
                Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 9)).foregroundStyle(Tokens.faint)
            }
            .padding(.horizontal, Tokens.s3).frame(height: Tokens.rowHeight).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        if open { whyView(c, extra: verify?.tracks[c.uid] ?? []) }
        Hairline(color: Tokens.lineSoft)
    }

    /// Why a track is (or isn't) exported the way it is.
    @ViewBuilder func whyView(_ c: ExpChange, extra: [String]) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(c.reasons, id: \.self) { r in Label(ExpText.issue(r), systemImage: "exclamationmark.circle").font(Typo.small) }
            ForEach(extra, id: \.self) { r in Label(r, systemImage: "xmark.octagon").font(Typo.small).foregroundStyle(Tokens.danger) }
            if let w = m.why[c.uid] {
                if let p = w.path {
                    Text(p).font(Typo.mono(10.5)).foregroundStyle(w.fileOk ? Tokens.muted : Tokens.danger).lineLimit(1).truncationMode(.middle)
                }
                HStack(spacing: Tokens.s3) {
                    if let g = w.grid {
                        Text(L("exp.why.grid", en: "Grid: {s} · {b} BPM · first beat {f} ms",
                               ["s": g.importedFrom.map { "\(g.source)/\($0)" } ?? g.source, "b": String(format: "%.2f", g.bpm), "f": String(format: "%.1f", g.firstBeatMs)]))
                    }
                    if let k = w.key { Text(L("exp.why.key", en: "Key {k}", ["k": k])) }
                    Text(L("exp.why.cues", en: "{n} cues", ["n": w.cues]))
                }
                .font(Typo.small).foregroundStyle(Tokens.muted)
                if let t = w.timing, t.basis != "none" {
                    Text(L("exp.why.timing", en: "MP3 timing: +{ms} ms ({why})", ["ms": String(format: "%.1f", t.offsetMs), "why": ExpText.basis(t.basis)]))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
            } else if c.what == "kept" {
                Text(L("exp.why.kept", en: "Its file is missing on this Mac, so the copy on the stick stays as it is."))
                    .font(Typo.small).foregroundStyle(Tokens.muted)
            } else if c.what == "removed" {
                Text(L("exp.why.removed", en: "No longer in the chosen playlists: its file and analysis are removed from the stick."))
                    .font(Typo.small).foregroundStyle(Tokens.muted)
            }
        }
        .padding(.leading, Tokens.s3 + 92).padding(.trailing, Tokens.s3).padding(.bottom, Tokens.s2)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
