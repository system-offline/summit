import SummitKit
import SummitUI
import SwiftUI

/// Sidebar footer: Export to rekordbox, Import rekordbox export, Mirror / Stop mirroring, and the status line.
/// Everything goes through the service's endpoints (which use rbguard for anything rekordbox); nothing here unlocks.
struct RekordboxFooter: View {
    let select: (String) -> Void
    @Environment(AppModel.self) private var model
    @Environment(PlaylistStore.self) private var store
    @Environment(LibraryStore.self) private var library
    @Environment(ToastCenter.self) private var toasts
    @State private var ui = PlaylistsUI.shared
    @State private var importing = false
    @State private var importPath = ""
    @State private var askStop = false
    /// Collapsed to one line by default so the playlists get the sidebar's height.
    @AppStorage("summit.pl.rbOpen") private var open = false

    var body: some View {
        let rb = ui.rekordbox ?? library.rekordbox
        let mirror = rb?.mirrorState
        let status = statusLine(rb)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            summaryRow(rb, status: status)
            if open { controls(rb, mirror: mirror, status: status) }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
        .task { await refreshStatus() }
        .task(id: mirror != nil) {
            // While mirroring, a new rekordbox export updates the mirror on the server: pick that up.
            guard mirror != nil else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(20))
                await refreshStatus()
            }
        }
    }

    /// "rekordbox · synced 11 days ago ⌄": click to show the controls; the full status is the tooltip.
    func summaryRow(_ rb: RekordboxStatus?, status: String) -> some View {
        let when = rb?.mirrorState?.at ?? (rb?.imported != nil ? rb?.exported : nil)
        let failed = rb?.mirrorState?.error != nil
        return Button { withAnimation(Tokens.quick) { open.toggle() } } label: {
            HStack(spacing: 6) {
                if ui.job != nil { ProgressView().controlSize(.mini) }
                else if failed { Image(systemName: "exclamationmark.triangle").font(.system(size: 10)).foregroundStyle(Tokens.danger) }
                Text(PLS.rbSummary(when.map(PLS.agoText)))
                    .font(Typo.body(11)).foregroundStyle(failed ? Tokens.danger.opacity(0.85) : Tokens.muted)
                    .lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 4)
                Image(systemName: open ? "chevron.down" : "chevron.up").font(.system(size: 9, weight: .semibold)).foregroundStyle(Tokens.faint)
            }
            .frame(height: 22).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(status.isEmpty ? PLS.rbExpandTip : status + "\n\n" + PLS.rbExpandTip)
    }

    @ViewBuilder func controls(_ rb: RekordboxStatus?, mirror: MirrorState?, status: String) -> some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Button { Task { await export() } } label: {
                HStack(spacing: 6) {
                    if ui.job == .export { ProgressView().controlSize(.mini) } else { Image(systemName: "square.and.arrow.up") }
                    Text(L("exportRb"))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(FlatButtonStyle(.primary))
            .disabled(ui.job != nil || (store.playlists.isEmpty && library.liked.isEmpty))
            .tip(store.playlists.isEmpty && library.liked.isEmpty ? PLS.exportNeed : L("exportHint"))

            HStack(spacing: Tokens.s2) {
                Button { importPath = rb?.path ?? ""; importing = true } label: {
                    HStack(spacing: 5) {
                        if ui.job == .importing { ProgressView().controlSize(.mini) } else { Image(systemName: "square.and.arrow.down") }
                        Text(L("rbImport")).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(FlatButtonStyle(.outline, compact: true))
                .disabled(ui.job != nil)
                .tip(PLS.importTip)
                .popover(isPresented: $importing, arrowEdge: .top) { importPopover }
            }

            if mirror == nil {
                Button { Task { await runMirror(force: nil) } } label: {
                    HStack(spacing: 5) {
                        if ui.job == .mirror { ProgressView().controlSize(.mini) } else { Image(systemName: "arrow.triangle.2.circlepath") }
                        Text(L("rbMirror")).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(FlatButtonStyle(.outline, compact: true))
                .disabled(ui.job != nil || store.rbPlaylists.isEmpty)
                .tip(store.rbPlaylists.isEmpty ? L("rbMirrorNeed") : L("rbMirrorTip", ["p": store.rbPlaylists.count.formatted()]) + "\n" + PLS.rbMirrorExplain)
            } else {
                Button { askStop = true } label: {
                    HStack(spacing: 5) {
                        if ui.job == .unmirror { ProgressView().controlSize(.mini) } else { Image(systemName: "stop.circle") }
                        Text(L("rbMirrorStop")).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true))
                .disabled(ui.job != nil)
                .tip(L("rbMirrorStopAsk"))
                .confirmationDialog(L("rbMirrorStop"), isPresented: $askStop) {
                    Button(L("rbMirrorStop"), role: .destructive) { Task { await unmirror() } }
                    Button(PLS.cancel, role: .cancel) {}
                } message: { Text(L("rbMirrorStopAsk")) }
            }

            Text(status)
                .font(Typo.body(10.5)).foregroundStyle(rb?.mirrorState?.error != nil ? Tokens.danger.opacity(0.85) : Tokens.faint)
                .fixedSize(horizontal: false, vertical: true)
                .help(status)
        }
        .transition(.opacity)
    }

    var importPopover: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(L("rbPathPrompt")).labelStyle(10.5)
            TextField("~/Documents/rekordbox.xml", text: $importPath)
                .textFieldStyle(.plain).font(Typo.mono(12))
                .padding(6).background(Tokens.ink)
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
                .frame(width: 380)
                .onSubmit { importing = false; Task { await runImport() } }
            Text(PLS.importTip).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).frame(width: 380)
            HStack {
                Spacer()
                FlatButton(PLS.cancel, kind: .ghost, compact: true) { importing = false }
                FlatButton(PLS.importGo, kind: .primary, compact: true) { importing = false; Task { await runImport() } }
            }
        }
        .padding(Tokens.s4)
        .background(Tokens.menuBg)
    }

    func statusLine(_ rb: RekordboxStatus?) -> String {
        guard let rb else { return "" }
        guard rb.imported != nil else { return L("rbNone", ["p": rb.path ?? "~/Documents/rekordbox.xml"]) }
        var s = L("rbStatus", ["n": (rb.matched ?? 0).formatted(), "p": (rb.playlists ?? 0).formatted(), "a": rb.exported.map(PLS.agoPhrase) ?? "–"])
        if rb.stale == true { s += L("rbStale") }
        if let m = rb.mirrorState {
            let root = Strings.mirrorFolderName
            s += L("rbMirrorOn", ["f": root, "a": m.at.map(PLS.agoText) ?? "–"])
            let kept = store.playlists.filter { p in PlaylistLogic.mirror(of: p, rb: store.rbPlaylists).map { !$0.following } ?? false }.count
            if kept > 0 { s += L("rbMirrorKept", ["n": kept]) }
            if let e = m.error { s += L("rbMirrorErr", ["e": e]) }
        }
        return s
    }

    // MARK: actions (all off the main thread: the API client is nonisolated)

    func refreshStatus() async {
        if let s = try? await model.api.rekordboxStatus() { ui.rekordbox = s }
    }

    func export() async {
        ui.job = .export
        defer { ui.job = nil }
        do {
            let r = try await model.api.exportPlaylists()
            toasts.show(L("exported", ["p": r.playlists.formatted(), "n": r.tracks.formatted()]))
            await refreshStatus()
        } catch { toasts.error(error, prefix: PLS.couldntExport()) }
    }

    func runImport() async {
        ui.job = .importing
        defer { ui.job = nil }
        let path = importPath.trimmingCharacters(in: .whitespaces)
        do {
            let r = try await model.api.rekordboxImport(path: path.isEmpty ? nil : path)
            await model.reload()   // rekordbox status, its playlists and BPMs, in place
            await refreshStatus()
            toasts.show(L("rbImported", ["m": (r.matched ?? 0).formatted(), "n": (r.tracks ?? 0).formatted(), "p": (r.playlists ?? 0).formatted()]))
        } catch { toasts.error(error, prefix: PLS.couldntImport()) }
    }

    func runMirror(force: [Int]?) async {
        ui.job = .mirror
        defer { ui.job = nil }
        do {
            let r = try await model.api.rekordboxMirror(force: force)
            await PlaylistsScreenModel.applyMirror(r, model: model, select: select)
        } catch { toasts.error(error, prefix: PLS.couldntMirror()) }
    }

    func unmirror() async {
        ui.job = .unmirror
        defer { ui.job = nil }
        do {
            let r = try await model.api.rekordboxUnmirror()
            store.replace(playlists: r.playlists, folders: r.folders, rbPlaylists: r.rbPlaylists)
            if let s = r.rekordbox { ui.rekordbox = s }
            toasts.show(L("rbUnmirrored", ["r": r.result.removed ?? 0, "k": r.result.kept ?? 0]))
        } catch { toasts.error(error, prefix: PLS.couldntMirror()) }
    }
}

@MainActor
enum PlaylistsScreenModel {
    /// After a mirror run: take the server's playlists, open the mirror folder, select the copy of the rekordbox
    /// playlist that was showing, and say what happened.
    static func applyMirror(_ r: MirrorReply, model: AppModel, select: (String) -> Void) async {
        let store = model.playlists, ui = PlaylistsUI.shared
        let shownRB = model.router.route.screen == .playlists ? model.router.route.param.flatMap { p in
            store.rbPlaylists.first { $0.id == p } } : nil
        store.replace(playlists: r.playlists, folders: r.folders, rbPlaylists: r.rbPlaylists)
        if let s = r.rekordbox { ui.rekordbox = s }
        if let root = r.rekordbox?.mirrorState?.root { ui.open([root]) }
        if let rb = shownRB, let copy = store.playlists.first(where: { $0.data?["key"]?.string == rb.key }) {
            ui.open(PlaylistLogic.ancestors(of: copy.folder, folders: store.folders))
            select(String(copy.id))
        }
        let c = r.result
        var msg = L("rbMirrored", ["p": (c.playlists ?? 0).formatted(), "a": (c.added ?? 0).formatted(), "u": (c.updated ?? 0).formatted(), "r": (c.removed ?? 0).formatted()])
        if (c.kept ?? 0) > 0 { msg += L("rbMirroredKept", ["k": c.kept ?? 0]) }
        model.toasts.show(msg)
    }
}
