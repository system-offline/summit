import AppKit
import PerformEngine
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

// [onebar] "Beat 1 Checks": the tracks whose tempo or bar line Summit isn't sure of, one after another. Each loops
// four bars from a clear point with two answers marked; one key answers and the next track plays. An answer is the
// user's own grid (perform/BEAT1.md): decks, sections, cues and lights follow it, and undo takes it back exactly.
// The sound is the Grid & Cues editor's own preview with its click (`GridEditorAudition`), so the library player's
// queue and the decks are left alone.

struct Beat1Item: Decodable, Identifiable {
    var uid: String
    var title: String?
    var artist: String?
    var path: String?
    var durationMs: Double
    var plays: Int
    var playlists: Int
    /// tempo | octave | unsure | bar | rekordbox (its grid and a sure analysis disagree)
    var reason: String
    var knownBpm: Double?
    var startS: Double
    /// Kept as stored: an answer writes back every field, also the ones this screen doesn't know.
    var this: CoreJSON
    var that: CoreJSON?
    var id: String { uid }
    /// The first answer (what the deck plays now) is rekordbox's grid; else the second is.
    var rekordboxFirst: Bool {
        if case .object(let o) = this, case .string("imported")? = o["source"] { return true }
        return false
    }
}

@MainActor @Observable
final class Beat1Model {
    enum Side { case this, that }
    /// One candidate, ready to draw and to click.
    struct Marks { var beats: [GEBeat] = []; var bpm = 0.0 }

    @ObservationIgnored let core: SummitCore
    private(set) var items: [Beat1Item] = []
    private(set) var left = 0
    private(set) var answered = 0
    private(set) var loaded = false
    private(set) var error: String?
    private(set) var this = Marks()
    private(set) var that = Marks()
    private(set) var wave: GEWave?
    /// Whose beats the click plays.
    private(set) var heard = Side.this
    private(set) var playing = false
    private(set) var loop = 0.0...8.0
    var playhead = 0.0
    @ObservationIgnored let audition = GridEditorAudition()
    @ObservationIgnored private var done: [(item: Beat1Item, answered: Bool)] = []
    @ObservationIgnored private var skipped: Set<String> = []
    private(set) var canUndo = false
    /// Test and screenshot hosts don't start the sound by themselves.
    @ObservationIgnored var autoplay = true

    init(core: SummitCore) {
        self.core = core
        GridEditRefresh.shared.start()
    }

    var item: Beat1Item? { items.first }

    private struct Reply: Decodable { var total: Int; var answered: Int; var items: [Beat1Item] }
    private struct Edit: Decodable { var grid: CoreJSON; var beats: [GEBeat]; var bpm: Double }

    func load() async {
        let core = self.core, limit = Int64(20 + skipped.count)   // skipped ones come back first in the list
        let r = await Task.detached { Result { try core.call("grid.checks", ["limit": CoreJSON.int(limit)], as: Reply.self) } }.value
        switch r {
        case .success(let r):
            let have = Set(items.map(\.uid))
            items += r.items.filter { !have.contains($0.uid) && !skipped.contains($0.uid) }
            left = max(0, r.total - skipped.count)
            answered = r.answered
            error = nil
        case .failure(let e): error = "\(e)"
        }
        let first = !loaded
        loaded = true
        if first { show() }
    }

    /// Every grid may have changed (rekordbox's were read, or taken back): the list from the start.
    func reload() async {
        items = []
        done = []
        canUndo = false
        skipped = []
        loaded = false
        await load()
    }

    private func edit(_ grid: CoreJSON, _ op: String, at: Double? = nil) -> Edit? {
        guard let it = item else { return nil }
        var p: [String: CoreJSON] = ["grid": grid, "op": .string(op), "duration_s": .double(max(it.durationMs / 1000, 1))]
        if let at { p["at_s"] = .double(at) }
        do { return try core.call("grid.edit", p, as: Edit.self) } catch { self.error = "\(error)"; return nil }
    }

    /// The first track in the list: both candidates' beats, the four bars to loop, and play.
    private func show() {
        audition.stop()
        playing = false
        heard = .this
        wave = nil
        this = Marks(); that = Marks()
        guard let it = item else { return }
        if let r = edit(it.this, "none") { this = Marks(beats: r.beats, bpm: r.bpm) }
        if let g = it.that, let r = edit(g, "none") { that = Marks(beats: r.beats, bpm: r.bpm) }
        let from = this.beats.first { $0.b == 1 && $0.t >= it.startS - 0.05 }?.t ?? it.startS
        loop = from...(from + max(2, 16 * 60 / max(this.bpm, 30)))
        playhead = from
        let uid = it.uid, core = self.core
        Task { [weak self] in
            let w = await Task.detached { () -> GEWave? in
                guard let t = try? core.track(uid: uid) else { return nil }
                return core.waveform(trackID: t.id, resolution: "detail").map { GEWave(bps: $0.binsPerSecond, bytes: [UInt8]($0.data)) }
            }.value
            if self?.item?.uid == uid { self?.wave = w }
        }
        if autoplay { play() }
    }

    private var clicks: [GEBeat] { heard == .this ? this.beats : that.beats }

    func play() {
        guard let p = item?.path else { return }
        audition.play(path: p, from: playhead, beats: clicks, metronome: true)
        playing = audition.playing
        error = playing ? nil : GridEditorAudition.blocked ? GES.decksPlaying : Beat1S.noFile
    }

    func toggle() { if playing { audition.stop(); playing = false } else { play() } }

    func hear(_ s: Side) {
        guard s == .this || !that.beats.isEmpty else { return }
        heard = s
        audition.updateBeats(clicks, metronome: true)
    }

    func seek(_ t: Double) {
        playhead = min(max(loop.lowerBound, t), loop.upperBound)
        audition.jump(to: playhead)
    }

    func tick() {
        guard playing else { return }
        guard audition.playing else { playing = false; return }   // a deck started
        let t = audition.position
        if t >= loop.upperBound { audition.jump(to: loop.lowerBound); playhead = loop.lowerBound } else { playhead = t }
    }

    // MARK: answers

    func answer(_ s: Side) {
        guard let it = item, let g = s == .this ? it.this : it.that else { return }
        store(it, g, how: s == .this ? "this" : "that")
    }

    /// The beat sounding now is a 1: the bar line of the candidate being heard moves there, its beats stay.
    func tap() {
        guard let it = item, let g = heard == .this ? it.this : it.that else { return }
        let now = playing ? audition.position : playhead
        guard let near = clicks.min(by: { abs($0.t - now) < abs($1.t - now) }), let r = edit(g, "relabel_downbeat", at: near.t) else { return }
        store(it, r.grid, how: "tap")
    }

    private func store(_ it: Beat1Item, _ grid: CoreJSON, how: String) {
        do {
            _ = try core.call("grid.answer", ["uid": .string(it.uid), "grid": grid, "how": .string(how), "reason": .string(it.reason),
                                              "this": it.this, "that": it.that ?? .null], as: CoreJSON.self)
        } catch { self.error = "\(error)"; return }
        answered += 1
        next(it, answered: true)
    }

    func skip() {
        guard let it = item else { return }
        skipped.insert(it.uid)
        next(it, answered: false)
    }

    private func next(_ it: Beat1Item, answered: Bool) {
        done.append((it, answered))
        canUndo = true
        left = max(0, left - 1)
        items.removeFirst()
        show()
        if answered { changed(it.uid) }
        if items.count < 8, left > items.count { Task { await load() } }
    }

    func undo() {
        guard let d = done.last else { return }
        if d.answered {
            do { _ = try core.call("grid.unanswer", ["uid": CoreJSON.string(d.item.uid)], as: CoreJSON.self) } catch { self.error = "\(error)"; return }
            answered -= 1
        }
        done.removeLast()
        canUndo = !done.isEmpty
        skipped.remove(d.item.uid)
        items.removeAll { $0.uid == d.item.uid }
        items.insert(d.item, at: 0)
        left += 1
        show()
        if d.answered { changed(d.item.uid) }
    }

    /// Decks, the library row and the lights follow, as after an edit in the Grid & Cues editor.
    private func changed(_ uid: String) {
        guard let t = try? core.track(uid: uid) else { return }
        var info: [String: Any] = ["uid": uid]
        if let b = t.bpm { info["bpm"] = b }
        if let k = t.key { info["key"] = k }
        NotificationCenter.default.post(name: .summitGridEdited, object: nil, userInfo: info)
    }

    /// The answers as a truth set for scoring the analysis (perform/BEAT1.md).
    func truth() throws -> Data {
        let v = try core.call("grid.truth", [String: CoreJSON](), as: CoreJSON.self)
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try e.encode(v)
    }

    func close() { audition.stop(); playing = false }
}

struct Beat1View: View {
    @Bindable var model: Beat1Model
    @FocusState private var keys: Bool
    @State private var importing = false
    static let thisColor = GEColors.downbeat
    static let thatColor = Color(hex: 0xFFD200)

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let it = model.item {
                header(it)
                Hairline()
                waves.frame(height: 220).uiAnchor("b1.wave")
                Hairline()
                answers(it)
                Hairline()
            } else if model.loaded {
                EmptyState(Beat1S.emptyTitle, symbol: "checkmark.circle", message: Beat1S.emptyBody(model.answered))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                Hairline()
            } else {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            footer
        }
        .background(Tokens.bg)
        .foregroundStyle(Tokens.text)
        .focusable().focusEffectDisabled().focused($keys)
        .onKeyPress(phases: .down) { handle($0) }
        .task {
            keys = true
            await model.load()
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(33))
                model.tick()
            }
        }
        .onDisappear { model.close() }
        .sheet(isPresented: $importing) {
            RBGridSheet(model: RBGridModel(core: model.core), checks: nil) { changed in
                importing = false
                keys = true
                if changed { Task { await model.reload() } }
            }
        }
    }

    private func handle(_ p: KeyPress) -> KeyPress.Result {
        guard !p.modifiers.contains(.command), !p.modifiers.contains(.control) else { return .ignored }
        if p.key == .space { model.toggle(); return .handled }
        if p.key == .tab { model.hear(model.heard == .this ? .that : .this); return .handled }
        if p.key == .escape { NSApp.keyWindow?.performClose(nil); return .handled }
        switch p.characters.lowercased() {
        case "1": model.answer(.this)
        case "2": model.answer(.that)
        case "t": model.tap()
        case "s": model.skip()
        default: return .ignored
        }
        return .handled
    }

    private func header(_ it: Beat1Item) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s4) {
            VStack(alignment: .leading, spacing: 3) {
                Text(it.title ?? GES.untitled).font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1).truncationMode(.middle)
                Text(it.artist ?? "").font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s4)
            Text(Beat1S.question(it, model.this.bpm, model.that.bpm)).font(Typo.body(13)).foregroundStyle(Tokens.text).lineLimit(2)
                .multilineTextAlignment(.trailing).frame(maxWidth: 560, alignment: .trailing)
        }
        .padding(.horizontal, Tokens.s4).frame(height: 62)
        .uiAnchor("b1.header")
    }

    /// The four bars being looped: candidate 1's lines hang from the top, candidate 2's stand on the bottom.
    private var waves: some View {
        GeometryReader { geo in
            Canvas { ctx, size in
                let pad = 0.25
                let t0 = model.loop.lowerBound - pad, t1 = model.loop.upperBound + pad
                let x = { (t: Double) in (t - t0) / (t1 - t0) * size.width }
                if let w = model.wave { drawWave(&ctx, w, CGRect(x: 0, y: 34, width: size.width, height: size.height - 68), t0, t1, dim: true) }
                for (m, top, color, side) in [(model.this, true, Self.thisColor, Beat1Model.Side.this), (model.that, false, Self.thatColor, .that)] {
                    let on = model.heard == side
                    for b in m.beats where b.t >= t0 && b.t <= t1 {
                        let one = b.b == 1
                        let len = one ? size.height / 2 : 12
                        let r = CGRect(x: x(b.t) - (one ? 1 : 0.5), y: top ? 0 : size.height - len, width: one ? 2 : 1, height: len)
                        ctx.fill(Path(r), with: .color(color.opacity(on ? 1 : 0.55)))
                        if one {
                            ctx.draw(Text("1").font(Typo.label(on ? 15 : 12)).foregroundStyle(color), at: CGPoint(x: x(b.t) + 9, y: top ? 11 : size.height - 11))
                        }
                    }
                }
                ctx.fill(Path(CGRect(x: x(model.playhead) - 1, y: 0, width: 2, height: size.height)), with: .color(Tokens.hi))
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onEnded { g in
                let pad = 0.25, span = model.loop.upperBound - model.loop.lowerBound + 2 * pad
                model.seek(model.loop.lowerBound - pad + g.location.x / max(geo.size.width, 1) * span)
            })
            .help(Beat1S.waveHelp)
        }
    }

    private func answers(_ it: Beat1Item) -> some View {
        HStack(spacing: Tokens.s4) {
            choice(.this, "1", Beat1S.this(it, model.this.bpm), Self.thisColor)
            if it.that != nil { choice(.that, "2", Beat1S.that(it, model.that.bpm), Self.thatColor) }
            Spacer(minLength: Tokens.s2)
            FlatButton(Beat1S.tap, icon: "hand.tap") { model.tap(); keys = true }.help(Beat1S.tapHelp).fixedSize()
            FlatButton(Beat1S.skip, icon: "forward.end") { model.skip(); keys = true }.help(Beat1S.skipHelp).fixedSize()
        }
        .padding(.horizontal, Tokens.s4).frame(height: 64)
        .uiAnchor("b1.answers")
    }

    private func choice(_ s: Beat1Model.Side, _ key: String, _ text: String, _ color: Color) -> some View {
        HStack(spacing: Tokens.s2) {
            Rectangle().fill(color).frame(width: 3, height: 28)
            FlatButton("\(key)  \(text)", kind: .primary) { model.answer(s); keys = true }.help(Beat1S.answerHelp(key)).fixedSize()
            IconButton(model.heard == s ? "speaker.wave.2.fill" : "speaker", size: 12, help: Beat1S.hearHelp) { model.hear(s); keys = true }
        }
    }

    private var footer: some View {
        HStack(spacing: Tokens.s4) {
            if model.item != nil {
                IconButton(model.playing ? "pause.fill" : "play.fill", size: 13, help: Beat1S.playHelp) { model.toggle(); keys = true }
            }
            Text(model.error ?? Beat1S.count(model.left, model.answered)).font(Typo.small)
                .foregroundStyle(model.error == nil ? Tokens.muted : Tokens.danger).lineLimit(1)
            Spacer(minLength: Tokens.s2)
            if model.item != nil { Text(Beat1S.keys).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1) }
            FlatButton(Beat1S.undo, icon: "arrow.uturn.backward", compact: true) { model.undo(); keys = true }
                .disabled(!model.canUndo).keyboardShortcut("z", modifiers: .command).fixedSize()
            FlatButton(RBGridS.open, icon: "square.and.arrow.down", compact: true) { if model.playing { model.toggle() }; importing = true }
                .help(RBGridS.openHelp).fixedSize()
            FlatButton(Beat1S.export, icon: "square.and.arrow.up", compact: true) { export() }
                .disabled(model.answered == 0).help(Beat1S.exportHelp).fixedSize()
        }
        .padding(.horizontal, Tokens.s4).frame(height: 40)
        .uiAnchor("b1.footer")
    }

    private func export() {
        let p = NSSavePanel()
        p.nameFieldStringValue = "Summit Beat 1 answers.json"
        p.allowedContentTypes = [.json]
        guard p.runModal() == .OK, let u = p.url else { return }
        do { try model.truth().write(to: u, options: .atomic) } catch { Beep.play() }
        keys = true
    }
}

@MainActor
final class Beat1Window: NSObject, NSWindowDelegate {
    static let shared = Beat1Window()
    private var window: NSWindow?

    func open(core: SummitCore?) {
        if let window { window.makeKeyAndOrderFront(nil); return }
        guard let core else { Beep.play(); return }
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1240, height: 412),
                         styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        w.title = Beat1S.title
        w.titlebarAppearsTransparent = true
        w.backgroundColor = NSColor(Tokens.bg)
        w.appearance = NSAppearance(named: .darkAqua)
        w.minSize = NSSize(width: 1040, height: 412)
        w.collectionBehavior.insert(.fullScreenAuxiliary)   // over the full-screen app, not in a Space of its own
        w.isReleasedWhenClosed = false
        w.contentView = NSHostingView(rootView: Beat1View(model: Beat1Model(core: core)).padding(.top, 22).background(Tokens.bg))
        w.center()
        w.delegate = self
        window = w
        w.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ n: Notification) {
        let w = window
        window = nil
        DispatchQueue.main.async { w?.contentView = nil }   // the preview engine goes with the model
    }
}

@MainActor
enum Beat1S {
    static var title: String { L("b1.title", en: "Beat 1 Checks") }
    static var menu: String { L("b1.menu", en: "Beat 1 Checks…") }
    static var open: String { L("b1.open", en: "Beat 1 checks") }
    static var openHelp: String { L("b1.openHelp", en: "Go through the tracks whose tempo or first beat Summit isn't sure of: a few seconds each") }
    static var notChecked: String { L("b1.notChecked", en: "grid not checked") }
    static func question(_ i: Beat1Item, _ a: Double, _ b: Double) -> String {
        let bpm = { (v: Double) in String(format: "%.2f", v) }
        switch i.reason {
        case "tempo": return L("b1.q.tempo", en: "Two tempos: {a} BPM measured, {b} BPM known until now. Which clicks fit?", ["a": bpm(a), "b": bpm(b)])
        case "octave": return L("b1.q.octave", en: "Do you count it at {a} or at {b} BPM?", ["a": bpm(a), "b": bpm(b)])
        case "rekordbox":
            return abs(a - b) > 0.01 * a
                ? L("b1.q.rbTempo", en: "rekordbox says {a} BPM, Summit measured {b}. Which clicks fit?", ["a": bpm(i.rekordboxFirst ? a : b), "b": bpm(i.rekordboxFirst ? b : a)])
                : L("b1.q.rb", en: "rekordbox and Summit put the beats in different places. Which clicks are right?")
        default: return L("b1.q.bar", en: "Where does the bar start? The high click is beat 1.")
        }
    }
    static func this(_ i: Beat1Item, _ bpm: Double) -> String { i.reason == "rekordbox" ? (i.rekordboxFirst ? L("b1.rb", en: "rekordbox (upper)") : L("b1.summitUp", en: "Summit (upper)")) : label(i, bpm, L("b1.top", en: "Upper marks")) }
    static func that(_ i: Beat1Item, _ bpm: Double) -> String { i.reason == "rekordbox" ? (i.rekordboxFirst ? L("b1.summit", en: "Summit (lower)") : L("b1.rbLow", en: "rekordbox (lower)")) : label(i, bpm, L("b1.bottom", en: "Lower marks")) }
    private static func label(_ i: Beat1Item, _ bpm: Double, _ bar: String) -> String {
        i.reason == "tempo" || i.reason == "octave" ? String(format: "%.2f BPM", bpm) : bar
    }
    static func answerHelp(_ k: String) -> String { L("b1.answerHelp", en: "This one is right (key {k}): saved as your grid, next track", ["k": k]) }
    static var hearHelp: String { L("b1.hearHelp", en: "Hear the click on these beats (Tab switches)") }
    static var tap: String { L("b1.tap", en: "T  Tap the 1") }
    static var tapHelp: String { L("b1.tapHelp", en: "Neither: press T when you hear beat 1. The bar line moves to that beat") }
    static var skip: String { L("b1.skip", en: "S  Skip") }
    static var skipHelp: String { L("b1.skipHelp", en: "Not now: nothing is saved, and it is asked again next time") }
    static var undo: String { L("b1.undo", en: "Undo") }
    static var playHelp: String { L("b1.playHelp", en: "Play / pause the four bars (Space)") }
    static var waveHelp: String { L("b1.waveHelp", en: "Click to hear from there") }
    static var keys: String { L("b1.keys", en: "1 / 2 answer · T tap · S skip · Tab other click · Space pause · ⌘Z undo") }
    static func count(_ left: Int, _ done: Int) -> String { L("b1.count", en: "{l} to check · {d} answered", ["l": left, "d": done]) }
    static var noFile: String { L("b1.noFile", en: "This track's file can't be played: skip it") }
    static var emptyTitle: String { L("b1.emptyTitle", en: "Nothing to check") }
    static func emptyBody(_ n: Int) -> String {
        n > 0 ? L("b1.emptyDone", en: "Summit is sure of the beats of every other track. You answered {n}.", ["n": n])
            : L("b1.emptyBody", en: "Summit is sure of the beats of every analyzed track. New ones it isn't sure of show up here.")
    }
    static var export: String { L("b1.export", en: "Export answers…") }
    static var exportHelp: String { L("b1.exportHelp", en: "Save your answers as a file for scoring Summit's beat analysis. Music files and rekordbox are never changed") }
}
