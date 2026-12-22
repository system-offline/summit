import AppKit
import PerformEngine
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

// [onebar] "Use rekordbox's beat grids": what the collection export the user made in rekordbox would change (counted
// first, nothing saved), then one click applies it in the background, and one Undo puts every earlier grid back, also
// after a relaunch. The rules and offsets are Rust's (perform/export/src/rbgrid.rs). Opened from the playlists' footer
// and from the Beat 1 Checks; never by itself.

@MainActor @Observable
final class RBGridModel {
    struct Preview: Decodable, Equatable {
        var path: String
        var fileMs: Double
        var inFile: Int
        var matched: Int
        var change: Int
        var bar: Int
        var held: Int
        var yours: Int
        var otherVersion: Int
        var noGrid: Int
        var fileGone: Int
        var notInFile: Int
        var skipped: Int { otherVersion + noGrid + fileGone }
    }
    struct Last: Decodable, Equatable {
        var at: Double
        var file: String
        var tracks: Int?
        var ask: Int?
    }
    struct Job: Decodable { var running: Bool; var phase: String; var done: Int; var total: Int; var error: String? }
    private struct Reply: Decodable { var found: Bool; var preview: Preview? }
    private struct State: Decodable { var job: Job?; var last: Last? }

    @ObservationIgnored let core: SummitCore
    private(set) var preview: Preview?
    private(set) var last: Last?
    private(set) var job: Job?
    private(set) var reading = false
    private(set) var looked = false
    private(set) var error: String?
    /// Something was written while the sheet was open.
    private(set) var changed = false

    init(core: SummitCore) { self.core = core }

    var busy: Bool { job?.running == true }

    private func call<T: Decodable & Sendable>(_ m: String, _ p: [String: CoreJSON], _ t: T.Type) async -> Result<T, Error> {
        let core = self.core
        return await Task.detached(priority: .userInitiated) { Result { try core.call(m, p, as: T.self) } }.value
    }

    /// Reads the file (a few seconds) and counts. nil = the newest export on the Desktop or in Documents.
    func load(path: String? = nil) async {
        reading = true
        error = nil
        defer { reading = false; looked = true }
        await state()
        if busy { await follow(); return }
        switch await call("export.grids.preview", path.map { ["path": .string($0)] } ?? [:], Reply.self) {
        case .success(let r): preview = r.preview
        case .failure(let e): preview = nil; error = "\(e)"
        }
    }

    private func state() async {
        guard case .success(let s) = await call("export.grids.state", [:], State.self) else { return }
        job = s.job
        last = s.last
    }

    func apply() async {
        guard let p = preview, !busy else { return }
        await run("export.grids.start", ["path": .string(p.path)])
    }

    func undo() async {
        guard last != nil, !busy else { return }
        await run("export.grids.undo", [:])
    }

    private func run(_ m: String, _ p: [String: CoreJSON]) async {
        error = nil
        job = Job(running: true, phase: "read", done: 0, total: 0)
        if case .failure(let e) = await call(m, p, CoreJSON.self) { job = nil; error = "\(e)"; return }
        await follow()
    }

    private func follow() async {
        while busy {
            try? await Task.sleep(for: .milliseconds(150))
            await state()
        }
        error = job?.error
        changed = true
        await Self.refresh()
    }

    /// Decks that stand still, the library rows and the show checks follow. A playing deck keeps its beats until the
    /// next load: nothing may jump in the mix.
    static func refresh() async {
        let pm = PerformModel.shared
        for d in 0..<PerformModel.maxDecks {
            if let uid = pm.trackIDs[d], !pm.trackIDs.indices.contains(where: { pm.trackIDs[$0] == uid && pm.decks[$0].playing }) { pm.regrid(uid: uid, keyChanged: false) }
        }
        if let lib = pm.library { await lib.load() }
        LightSyncModel.shared.rescan()
    }
}

struct RBGridSheet: View {
    @State var model: RBGridModel
    /// Opens the Beat 1 Checks; nil when the sheet is in that window already.
    let checks: (() -> Void)?
    /// Called with "something changed".
    let close: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(RBGridS.title).font(Typo.label(13))
                Spacer()
                IconButton("xmark", help: RBGridS.close) { close(model.changed) }.keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 40)
            Hairline()
            VStack(alignment: .leading, spacing: Tokens.s3) {
                Text(RBGridS.intro).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                fileRow
                numbers
            }
            .padding(Tokens.s4).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            Hairline()
            footer
        }
        .frame(width: 620, height: 380)
        .background(Tokens.bg)
        .foregroundStyle(Tokens.text)
        .task { if !model.looked { await model.load() } }
    }

    private var fileRow: some View {
        HStack(spacing: Tokens.s3) {
            Image(systemName: "doc.text").font(.system(size: 12)).foregroundStyle(Tokens.muted)
            if let p = model.preview {
                Text((p.path as NSString).abbreviatingWithTildeInPath).font(Typo.body(12)).lineLimit(1).truncationMode(.middle)
                Text(RBGridS.fileDate(p.fileMs)).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1).fixedSize()
            } else {
                Text(model.reading ? RBGridS.reading : RBGridS.noFile).font(Typo.body(12)).foregroundStyle(Tokens.muted)
            }
            Spacer(minLength: Tokens.s2)
            FlatButton(RBGridS.choose, compact: true) { choose() }.disabled(model.busy || model.reading).fixedSize()
        }
        .uiAnchor("rbg.file")
    }

    @ViewBuilder private var numbers: some View {
        if let e = model.error { Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(3) }
        if let j = model.job, j.running {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                Text(RBGridS.progress(j)).font(Typo.body(13))
                ProgressView(value: j.total > 0 ? Double(j.done) / Double(j.total) : nil).progressViewStyle(.linear)
            }
            .uiAnchor("rbg.progress")
        } else if model.reading {
            ProgressView().controlSize(.small)
        } else if model.changed, let l = model.last {
            Text(RBGridS.done(l)).font(Typo.body(15, .semibold)).foregroundStyle(Tokens.hi).uiAnchor("rbg.done")
            if let n = l.ask, n > 0 { Text(RBGridS.ask(n)).font(Typo.body(12)).fixedSize(horizontal: false, vertical: true) }
        } else if model.changed {
            Text(RBGridS.undone).font(Typo.body(15, .semibold)).foregroundStyle(Tokens.hi)
        } else if let p = model.preview {
            Text(RBGridS.counts(p)).font(Typo.body(15, .semibold)).foregroundStyle(Tokens.hi).uiAnchor("rbg.counts")
            VStack(alignment: .leading, spacing: 5) {
                ForEach(RBGridS.details(p), id: \.self) { Text($0).font(Typo.body(12)).fixedSize(horizontal: false, vertical: true) }
            }
            .uiAnchor("rbg.details")
        }
    }

    private var footer: some View {
        HStack(spacing: Tokens.s3) {
            if let l = model.last {
                FlatButton(RBGridS.undo, icon: "arrow.uturn.backward", compact: true) { Task { await model.undo() } }
                    .disabled(model.busy || model.reading).keyboardShortcut("z", modifiers: .command).help(RBGridS.undoHelp(l)).fixedSize()
                Text(RBGridS.inUse(l)).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s2)
            if model.changed, model.last?.ask ?? 0 > 0, let checks {
                FlatButton(Beat1S.open, icon: "1.circle", compact: true) { close(true); checks() }.help(Beat1S.openHelp).fixedSize()
            }
            if model.changed {
                FlatButton(RBGridS.finished, kind: .primary, compact: true) { close(true) }.keyboardShortcut(.defaultAction).fixedSize()
            } else {
                FlatButton(RBGridS.apply, kind: .primary, compact: true) { Task { await model.apply() } }
                    .disabled((model.preview?.matched ?? 0) == 0 || model.busy || model.reading).fixedSize()
            }
        }
        .padding(.horizontal, Tokens.s4).frame(height: 48)
        .uiAnchor("rbg.footer")
    }

    private func choose() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.xml]
        p.message = RBGridS.pick
        guard p.runModal() == .OK, let u = p.url else { return }
        Task { await model.load(path: u.path) }
    }
}

@MainActor
enum RBGridS {
    static var open: String { L("rbg.open", en: "rekordbox beat grids") }
    /// Beside "CDJ / rekordbox" in the playlists' footer.
    static var openShort: String { L("rbg.openShort", en: "Beat grids") }
    static var openHelp: String { L("rbg.openHelp", en: "Use the beat grids and first beats from the collection export you made in rekordbox. Shows what would change first") }
    static var title: String { L("rbg.title", en: "Use rekordbox's beat grids") }
    static var intro: String {
        L("rbg.intro", en: "Takes beat 1 and the tempo from the collection export you made in rekordbox (File › Export Collection in xml format). Your own and locked grids stay. rekordbox and your music files are not changed.")
    }
    static var close: String { L("rbg.close", en: "Close") }
    static var finished: String { L("rbg.finished", en: "Done") }
    static var choose: String { L("rbg.choose", en: "Choose…") }
    static var pick: String { L("rbg.pick", en: "The .xml file from rekordbox's File › Export Collection in xml format") }
    static var reading: String { L("rbg.reading", en: "Reading the export and comparing…") }
    static var noFile: String { L("rbg.noFile", en: "No rekordbox.xml on the Desktop or in Documents: export it in rekordbox, or choose it") }
    static var apply: String { L("rbg.apply", en: "Use these grids") }
    static var undo: String { L("rbg.undo", en: "Undo import") }
    static var undone: String { L("rbg.undone", en: "Every grid is back to what it was before.") }
    static func date(_ ms: Double) -> String { Date(timeIntervalSince1970: ms / 1000).formatted(date: .abbreviated, time: .omitted) }
    static func fileDate(_ ms: Double) -> String { L("rbg.fileDate", en: "from {d}", ["d": date(ms)]) }
    static func undoHelp(_ l: RBGridModel.Last) -> String {
        L("rbg.undoHelp", en: "Put every grid back to what it was before {d}. Grids you made yourself since then stay", ["d": date(l.at)])
    }
    static func inUse(_ l: RBGridModel.Last) -> String { L("rbg.inUse", en: "In use since {d}", ["d": date(l.at)]) }
    static func counts(_ p: RBGridModel.Preview) -> String {
        L("rbg.counts", en: "{m} tracks matched · {c} would change · {s} skipped", ["m": p.matched.formatted(), "c": p.change.formatted(), "s": p.skipped.formatted()])
    }
    static func details(_ p: RBGridModel.Preview) -> [String] {
        var o: [String] = []
        let same = p.matched - p.change - p.held
        if same > 0 { o.append(L("rbg.same", en: "{n} have the same beats already. They count as checked from then on.", ["n": same.formatted()])) }
        if p.held > 0 { o.append(L("rbg.held", en: "{n} have their beats somewhere else in Summit's own analysis. They stay as they are until you pick one in the Beat 1 Checks.", ["n": p.held.formatted()])) }
        if p.bar > 0 { o.append(L("rbg.bar", en: "{n} have another beat 1 in Summit's analysis. rekordbox's is used, and the Beat 1 Checks have both marked.", ["n": p.bar.formatted()])) }
        if p.yours > 0 { o.append(L("rbg.yours", en: "{n} with your own, locked or chosen grid: not touched.", ["n": p.yours.formatted()])) }
        if p.otherVersion > 0 { o.append(L("rbg.other", en: "Skipped, {n}: another length, so probably another version of the song.", ["n": p.otherVersion.formatted()])) }
        if p.noGrid > 0 { o.append(L("rbg.noGrid", en: "Skipped, {n}: no usable grid in the file.", ["n": p.noGrid.formatted()])) }
        if p.fileGone > 0 { o.append(L("rbg.gone", en: "Skipped, {n}: the music file is missing.", ["n": p.fileGone.formatted()])) }
        if p.notInFile > 0 { o.append(L("rbg.notIn", en: "{n} are not in this export. A newer one may have them.", ["n": p.notInFile.formatted()])) }
        return o
    }
    static func progress(_ j: RBGridModel.Job) -> String {
        switch j.phase {
        case "apply": L("rbg.p.apply", en: "Saving {a} of {b} grids", ["a": j.done.formatted(), "b": j.total.formatted()])
        case "undo": L("rbg.p.undo", en: "Putting back {a} of {b} grids", ["a": j.done.formatted(), "b": j.total.formatted()])
        default: reading
        }
    }
    static func done(_ l: RBGridModel.Last) -> String { L("rbg.done", en: "{n} tracks use rekordbox's beat grids now.", ["n": (l.tracks ?? 0).formatted()]) }
    static func ask(_ n: Int) -> String {
        L("rbg.doneAsk", en: "{n} are different in Summit's own analysis. Go through them in the Beat 1 Checks: a few seconds each.", ["n": n.formatted()])
    }
}
