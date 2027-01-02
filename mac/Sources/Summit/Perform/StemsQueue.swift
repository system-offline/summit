import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Stems from the shared right-click track menu (perform/STEMS.md §5): "Prepare Stems" for the whole selection
/// (Cmd-/Shift-click several, right-click), progress in the top bar with Cancel All, and the small waveform after the
/// title of tracks whose stems are cached (accent while queued / separating).
///
/// Stems stay lazy: nothing is separated unless asked for. One track goes to the front of the queue (on demand);
/// several are a background batch, behind on-demand jobs (deck loads jump ahead) and held in Live mode.
/// The service (pe_stems_*) owns the queue and the cache; this keeps uid ↔ file path and the cached set for the
/// menu labels and the row glyphs, and polls only while something is queued or running.
@MainActor @Observable
final class StemsQueue {
    static let shared = StemsQueue()

    /// The batch the progress entry counts ("Stems 3 of 12"): every path asked for since the queue was last idle.
    struct Batch: Equatable {
        var paths: [String] = []
        var started = Date()
        var failed = 0
        /// Last time paths were added: a status read just before that can't end the batch.
        var touched = Date()
    }

    private(set) var status: StemsStatus?
    private(set) var batch: Batch?
    /// Paths with cached stems (scanned from the cache once, then kept up to date as jobs finish).
    @ObservationIgnored private(set) var readyPaths: Set<String> = []
    /// Queued or running paths, from the last status.
    @ObservationIgnored private(set) var workingPaths: Set<String> = []
    @ObservationIgnored private var pathByID: [String: String] = [:]
    @ObservationIgnored private var idByPath: [String: String] = [:]
    @ObservationIgnored private var mapRevision: Int?
    @ObservationIgnored private var mapLoadingRevision: Int?
    @ObservationIgnored private var scanned = false
    @ObservationIgnored private var scanning = false
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var busy = false
    @ObservationIgnored private var seenRecent: Set<String> = []

    /// Snapshot QA only (`SUMMIT_STEMS_MENU_DEMO=<ready>,<working>`): mark the library's first rows ready / working.
    static let demo: (ready: Int, working: Int)? = {
        guard PerformModel.isSnapshot, let v = ProcessInfo.processInfo.environment["SUMMIT_STEMS_MENU_DEMO"] else { return nil }
        let p = v.split(separator: ",").compactMap { Int($0) }
        return (p.first ?? 0, p.count > 1 ? p[1] : 0)
    }()
    @ObservationIgnored private var demoReady: Set<String> = []
    @ObservationIgnored private var demoWorking: Set<String> = []

    nonisolated static var cacheDir: URL {
        if let e = ProcessInfo.processInfo.environment["SUMMIT_STEMS_CACHE"], !e.isEmpty { return URL(fileURLWithPath: e) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/cache/stems")
    }

    /// Called on launch and whenever the library changes: row glyphs need uid ↔ path only when the cache has stems.
    func attach(_ app: AppModel) {
        let first = self.app == nil
        self.app = app
        if first { TrackBadges.stems = { [weak self] id in self?.badge(id) } }
        if Self.demo != nil, first { batch = Batch(paths: (0..<12).map { "demo:\($0)" }, started: Date().addingTimeInterval(-24)); return }
        guard Self.demo == nil else { return }
        let hasCache = ((try? FileManager.default.contentsOfDirectory(atPath: Self.cacheDir.path))?.isEmpty == false)
        guard hasCache || !pathByID.isEmpty else { return }
        Task {
            let ready = await Task.detached(priority: .utility) { StemsQueue.scanCache(StemsQueue.cacheDir) }.value
            readyPaths.formUnion(ready); scanned = true
            loadMap()
            NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
        }
    }

    // MARK: menu

    /// How a selection stands: cached, queued, separating now, or still to do (unknown files count as to do).
    func counts(_ ids: [String]) -> StemsMenuCounts {
        if let d = Self.demo {
            if demoReady.isEmpty && demoWorking.isEmpty {   // the first rows of the selection the menu opens on
                demoReady = Set(ids.prefix(d.ready)); demoWorking = Set(ids.dropFirst(d.ready).prefix(d.working))
                NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
            }
            return StemsMenuCounts(total: ids.count, ready: ids.filter(demoReady.contains).count,
                                   queued: ids.filter(demoWorking.contains).count, running: 0)
        }
        loadMap()
        if !scanned && !scanning {
            scanning = true
            let dir = Self.cacheDir
            Task.detached(priority: .utility) {
                let ready = StemsQueue.scanCache(dir)
                await MainActor.run {
                    let q = StemsQueue.shared
                    q.readyPaths.formUnion(ready)
                    q.scanned = true
                    q.scanning = false
                    NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
                }
            }
        }
        var c = StemsMenuCounts(total: ids.count)
        let running = status?.running?.path
        for id in ids {
            guard let p = pathByID[id] else { continue }
            if readyPaths.contains(p) { c.ready += 1 }
            else if p == running { c.running += 1 }
            else if workingPaths.contains(p) { c.queued += 1 }
        }
        return c
    }

    /// The "Prepare Stems" entry of the shared track menu.
    func menuItem(_ ids: [String]) -> TrackMenuItem {
        let l = StemsMenuLabel.make(counts(ids))
        return .action(l.title, symbol: l.symbol, enabled: l.enabled) { [weak self] in self?.prepare(ids) }
    }

    /// One track: front of the queue (on demand; also promotes a queued one). Several: a background batch; cached
    /// and already-queued tracks are skipped.
    func prepare(_ ids: [String]) {
        guard Self.demo == nil else { return }
        loadMap()
        let known = ids.compactMap { pathByID[$0] }
        if known.count == ids.count { enqueue(known, front: ids.count == 1, asked: ids.count); return }
        // No core (or tracks the map doesn't know yet): ask the library service for each file.
        guard let api = app?.api else { return }
        Task { [weak self] in
            var paths: [String] = []
            for id in ids {
                if let p = self?.pathByID[id] { paths.append(p) }
                else if let info = try? await api.performTrack(id), info.exists { paths.append(info.path) }
            }
            self?.enqueue(paths, front: ids.count == 1, asked: ids.count)
        }
    }

    private func enqueue(_ paths: [String], front: Bool, asked: Int) {
        let todo = paths.filter { !readyPaths.contains($0) }
        let toasts = app?.toasts
        if todo.isEmpty {
            toasts?.show(asked == 1 ? StemsQS.allReadyOne : StemsQS.allReady(asked))
            return
        }
        var queued: [String] = []
        if front {
            if Stems.prepare(todo[0], front: true) { queued = [todo[0]] }
        } else {
            Stems.prepareBatch(todo)   // skips cached and missing files; already-queued ones stay where they are
            let st = Stems.status()
            let now = Set(st?.queue ?? []).union(st?.running.map { [$0.path] } ?? [])
            queued = todo.filter(now.contains)
        }
        if !queued.isEmpty {
            if batch == nil { batch = Batch() }
            for p in queued where !(batch?.paths.contains(p) ?? false) { batch?.paths.append(p) }
            batch?.touched = Date()
        }
        let skipped = asked - queued.count
        if queued.isEmpty { toasts?.show(StemsQS.nothingQueued) }
        else if !front { toasts?.show(StemsQS.queuedMany(queued.count, skipped: skipped)) }
        workingPaths.formUnion(queued)
        NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
        start()
        poll()
    }

    /// Cancel everything queued and the running job (the progress entry's Cancel All).
    func cancelAll() {
        if Self.demo != nil { batch = nil; return }
        Stems.cancel()
        batch = nil
        poll()
    }

    // MARK: badges and progress

    func badge(_ id: String) -> TrackStemsBadge? {
        if Self.demo != nil { return demoReady.contains(id) ? .ready : demoWorking.contains(id) ? .working : nil }
        guard let p = pathByID[id] else { return nil }
        if readyPaths.contains(p) { return .ready }
        return workingPaths.contains(p) ? .working : nil
    }

    /// Progress entry: is there anything to show?
    var active: Bool { batch != nil || status?.running != nil || !(status?.queue.isEmpty ?? true) }

    /// (position "3", total "12", current track name, overall fraction, seconds left)
    struct Progress: Equatable {
        var index: Int
        var total: Int
        var title: String?
        var fraction: Double
        var eta: Double?
        var paused: Bool
        /// [perflib] Batch work waits while a deck plays (not Live mode).
        var waitsForDecks = false
    }

    var progress: Progress? {
        if let d = Self.demo, let b = batch {
            let t = demoWorking.first.flatMap { app?.library.track(id: $0) } ?? app?.library.tracks.dropFirst(d.ready).first
            return Progress(index: 3, total: b.paths.count, title: t.map { "\($0.artist) – \($0.title)" }, fraction: 2.42 / Double(max(1, b.paths.count)),
                            eta: 70, paused: false)
        }
        guard active else { return nil }
        let running = status?.running
        let paths = batch?.paths ?? []
        let left = paths.filter { workingPaths.contains($0) }.count
        let done = paths.count - left
        let total = max(paths.count, done + (running == nil ? 0 : 1) + (paths.isEmpty ? (status?.queue.count ?? 0) : 0))
        let frac = total == 0 ? 0 : (Double(done) + (running?.progress ?? 0)) / Double(total)
        var eta: Double?
        let elapsed = Date().timeIntervalSince(batch?.started ?? Date())
        if done > 0 { eta = elapsed / (Double(done) + (running?.progress ?? 0)) * Double(total) - elapsed }
        else if let r = running, r.progress > 0.05 { eta = r.elapsed_ms / 1000 / r.progress * Double(total) - r.elapsed_ms / 1000 }
        let title = running.map { r in idByPath[r.path].flatMap { app?.library.track(id: $0) }.map { "\($0.artist) – \($0.title)" }
            ?? (r.path as NSString).lastPathComponent }
        return Progress(index: min(total, done + 1), total: total, title: title, fraction: min(1, frac),
                        eta: eta.map { max(0, $0) }, paused: (status?.paused == true || status?.held == true) && running == nil,
                        waitsForDecks: status?.held == true && status?.paused != true && running == nil)
    }

    /// PerformStemsModel's poll shares its status, so jobs started from a deck show here too.
    func observe(_ st: StemsStatus?) {
        guard Self.demo == nil else { return }
        apply(st)
        if active { start() }
    }

    private func start() {
        guard timer == nil, Self.demo == nil else { return }
        let t = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.poll() } }
        t.tolerance = 0.1   // [swcpu] wake with the other pollers
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func poll() {
        guard !busy else { return }
        busy = true
        Task {
            let st = await Task.detached(priority: .utility) { Stems.status() }.value
            busy = false
            apply(st)
            if !active { timer?.invalidate(); timer = nil }
        }
    }

    private func apply(_ st: StemsStatus?) {
        guard let st else { return }
        var working = Set(st.queue)
        if let r = st.running { working.insert(r.path) }
        var changed = working != workingPaths
        for f in st.recent where !seenRecent.contains(f.path + "\(f.total_ms)") {
            seenRecent.insert(f.path + "\(f.total_ms)")
            if f.ok { changed = readyPaths.insert(f.path).inserted || changed }
            else if batch?.paths.contains(f.path) == true { batch?.failed += 1 }
        }
        if working != workingPaths { workingPaths = working }
        if st != status { status = st }
        if let b = batch, working.isEmpty, Date().timeIntervalSince(b.touched) > 1.5 {   // batch finished
            let failed = b.failed
            batch = nil
            if b.paths.count > 1 { app?.toasts.show(StemsQS.finished(b.paths.count - failed, failed: failed)) }
        }
        if changed { NotificationCenter.default.post(name: TrackBadges.changed, object: nil) }
    }

    // MARK: uid ↔ path

    /// One `tracks.list` on the core (uid + file for every track), decoded off `@MainActor`, again after the library changes.
    private func loadMap() {
        guard let app, let core = app.core.core else { return }
        let rev = app.library.revision
        guard mapRevision != rev, mapLoadingRevision != rev else { return }
        mapLoadingRevision = rev
        Task.detached(priority: .utility) {
            struct Row: Decodable { var uid: String; var path: String? }
            guard let d = try? core.callRaw("tracks.list", #"{"include_missing":true,"include_hidden":true}"#),
                  let rows = try? JSONDecoder().decode([Row].self, from: d) else {
                await MainActor.run {
                    if StemsQueue.shared.mapLoadingRevision == rev { StemsQueue.shared.mapLoadingRevision = nil }
                }
                return
            }
            var a: [String: String] = [:], b: [String: String] = [:]
            a.reserveCapacity(rows.count); b.reserveCapacity(rows.count)
            for r in rows { if let p = r.path, !p.isEmpty { a[r.uid] = p; b[p] = r.uid } }
            await MainActor.run { [a, b] in
                let q = StemsQueue.shared
                guard q.mapLoadingRevision == rev else { return }
                q.mapLoadingRevision = nil
                q.mapRevision = rev
                q.pathByID = a
                q.idByPath = b
            }
        }
    }

    /// Paths whose stems are complete in the cache and still match the file (same key as the service:
    /// FNV-1a 64 of "path|size|mtime ns", perform/stems `cache_key`).
    nonisolated static func scanCache(_ dir: URL) -> Set<String> {
        let fm = FileManager.default
        guard let names = try? fm.contentsOfDirectory(atPath: dir.path) else { return [] }
        var out: Set<String> = []
        for n in names {
            let d = dir.appendingPathComponent(n)
            guard let data = try? Data(contentsOf: d.appendingPathComponent("meta.json")),
                  let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let path = o["path"] as? String, (o["version"] as? Int) == 1,
                  ["vocals", "drums", "bass"].allSatisfy({ fm.fileExists(atPath: d.appendingPathComponent("\($0).flac").path) }),
                  cacheKey(path) == n else { continue }
            out.insert(path)
        }
        return out
    }

    nonisolated static func cacheKey(_ path: String) -> String? {
        var st = stat()
        guard stat(path, &st) == 0 else { return nil }
        let ns = UInt64(st.st_mtimespec.tv_sec) &* 1_000_000_000 &+ UInt64(st.st_mtimespec.tv_nsec)
        var h: UInt64 = 0xcbf29ce484222325
        for b in "\(path)|\(st.st_size)|\(ns)".utf8 { h ^= UInt64(b); h = h &* 0x100000001b3 }
        return String(format: "%016llx", h)
    }
}

/// How a selection stands for stems.
struct StemsMenuCounts: Equatable {
    var total: Int
    var ready = 0
    var queued = 0
    var running = 0
    var working: Int { queued + running }
    var todo: Int { max(0, total - ready - working) }
}

/// The menu entry's title, symbol and whether it does anything (pure, unit-tested).
@MainActor
enum StemsMenuLabel {
    struct Label: Equatable { var title: String; var symbol: String; var enabled: Bool }

    static func make(_ c: StemsMenuCounts) -> Label {
        if c.total == 1 {
            if c.ready == 1 { return Label(title: StemsQS.ready, symbol: "checkmark.circle", enabled: false) }
            if c.running == 1 { return Label(title: StemsQS.preparing, symbol: "waveform", enabled: false) }
            if c.queued == 1 { return Label(title: StemsQS.prepareNow, symbol: "waveform.badge.plus", enabled: true) }
            return Label(title: StemsQS.prepare, symbol: "waveform.badge.plus", enabled: true)
        }
        if c.ready == c.total { return Label(title: StemsQS.ready, symbol: "checkmark.circle", enabled: false) }
        var parts: [String] = []
        if c.ready > 0 { parts.append(StemsQS.alreadyReady(c.ready)) }
        if c.working > 0 { parts.append(StemsQS.inProgress(c.working)) }
        let tail = parts.isEmpty ? "" : " · " + parts.joined(separator: " · ")
        if c.todo == 0 { return Label(title: StemsQS.preparing + tail, symbol: "waveform", enabled: false) }
        return Label(title: StemsQS.prepareMany(c.total) + tail, symbol: "waveform.badge.plus", enabled: true)
    }
}

// MARK: - top-bar progress entry

/// Quiet top-bar entry while stems are being prepared: "STEMS 3/12 · 1:10". Click: the current track, overall
/// progress, time left, Live-mode pause, and Cancel All.
struct StemsActivityButton: View {
    @State private var q = StemsQueue.shared
    @State private var open = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let p = q.progress {
            Button { open.toggle() } label: {
                HStack(spacing: 6) {
                    Image(systemName: "waveform").font(.system(size: 11, weight: .semibold))
                        .symbolEffect(.pulse, options: .repeating, isActive: !p.paused)
                    Text(StemsQS.badge(p)).font(Typo.label(9.5)).textCase(.uppercase).tracking(0.8).lineLimit(1)
                        .monospacedDigit()
                }
                .foregroundStyle(Tokens.tube.opacity(0.85))
                .padding(.horizontal, 6).frame(height: 24)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .tip(StemsQS.badgeTip(p))
            .framedPopover("stems", isPresented: $open) { StemsActivityPopover().frame(width: 340) }
            .uiAnchor("stems.activity")
        }
    }
}

struct StemsActivityPopover: View {
    @State private var q = StemsQueue.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(StemsQS.title).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi)
            if let p = q.progress {
                Text(StemsQS.line(p)).font(Typo.body(11.5)).foregroundStyle(Tokens.text).lineLimit(2)
                ProgressView(value: p.fraction).progressViewStyle(.linear).tint(Tokens.tube)
                HStack {
                    Text(p.waitsForDecks ? StemsQS.waitsForDecks : p.paused ? StemsQS.paused : p.eta.map(StemsQS.left) ?? StemsQS.estimating)
                        .font(Typo.body(11)).foregroundStyle(p.paused ? Tokens.tube : Tokens.muted)
                    Spacer()
                    if (q.batch?.failed ?? 0) > 0 {
                        Text(StemsQS.failedN(q.batch?.failed ?? 0)).font(Typo.body(11)).foregroundStyle(Tokens.danger)
                    }
                }
                Divider().overlay(Tokens.lineSoft)
                HStack {
                    Text(StemsQS.hint).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: Tokens.s2)
                    FlatButton(StemsQS.cancelAll, kind: .ghost, compact: true) { q.cancelAll() }
                }
            } else {
                Text(StemsQS.idle).font(Typo.body(11.5)).foregroundStyle(Tokens.muted)
            }
        }
        .padding(Tokens.s3)
        .background(Tokens.menuBg)
    }
}

/// Strings (EN / JA). Keys are `stems.q.*`.
@MainActor
enum StemsQS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("stems.q." + k, en: en, v)
    }
    static var prepare: String { t("prepare", "Prepare Stems") }
    static var prepareNow: String { t("prepareNow", "Prepare Stems Now") }
    static func prepareMany(_ n: Int) -> String { t("prepareMany", "Prepare Stems for {n} Tracks", ["n": n]) }
    static func alreadyReady(_ n: Int) -> String { t("alreadyReady", "{n} already ready", ["n": n]) }
    static func inProgress(_ n: Int) -> String { t("inProgress", "{n} in progress", ["n": n]) }
    static var ready: String { t("ready", "Stems Ready") }
    static var preparing: String { t("preparing", "Preparing Stems…") }
    static var allReadyOne: String { t("allReadyOne", "This track's stems are already ready") }
    static func allReady(_ n: Int) -> String { t("allReady", "All {n} tracks already have stems", ["n": n]) }
    static var nothingQueued: String { t("nothingQueued", "Nothing to prepare: the files are missing or already queued") }
    static func queuedMany(_ n: Int, skipped: Int) -> String {
        skipped > 0 ? t("queuedSkip", "Preparing stems for {n} tracks ({s} skipped: ready, queued or missing)", ["n": n, "s": skipped])
                    : t("queuedMany", "Preparing stems for {n} tracks", ["n": n])
    }
    static func finished(_ n: Int, failed: Int) -> String {
        failed > 0 ? t("finishedErr", "Stems ready for {n} tracks; {f} failed", ["n": n, "f": failed])
                   : t("finished", "Stems ready for {n} tracks", ["n": n])
    }
    static var title: String { t("title", "Stems") }
    static func badge(_ p: StemsQueue.Progress) -> String {
        let base = t("badge", "Stems {i}/{n}", ["i": p.index, "n": p.total])
        if p.waitsForDecks { return base + " · " + t("waitsShort", "waits for decks") }   // [perflib]
        if p.paused { return base + " · " + t("pausedShort", "paused") }
        return base + (p.eta.map { " · " + clock($0) } ?? "")
    }
    static func badgeTip(_ p: StemsQueue.Progress) -> String { line(p) + " — " + t("tip", "click for details or Cancel All") }
    static func line(_ p: StemsQueue.Progress) -> String {
        t("line", "Stems {i} of {n}", ["i": p.index, "n": p.total]) + (p.title.map { " · " + $0 } ?? "")
    }
    static func left(_ s: Double) -> String { t("left", "about {t} left", ["t": clock(s)]) }
    static var estimating: String { t("estimating", "estimating time left…") }
    /// [perflib]
    static var waitsForDecks: String { t("waitsForDecks", "Waits for decks: background stems resume when every deck stops (a deck's Prepare stems still runs)") }
    static var paused: String { t("paused", "Paused for Live mode: background stems wait until it ends (a deck's Prepare stems still runs)") }
    static func failedN(_ n: Int) -> String { t("failedN", "{n} failed", ["n": n]) }
    static var hint: String { t("hint", "One at a time on the GPU; a deck's Prepare stems goes first") }
    static var cancelAll: String { t("cancelAll", "Cancel All") }
    static var idle: String { t("idle", "Nothing being prepared.") }
    static func clock(_ s: Double) -> String {
        let n = Int(s.rounded())
        return n >= 3600 ? String(format: "%d:%02d:%02d", n / 3600, n / 60 % 60, n % 60) : String(format: "%d:%02d", n / 60, n % 60)
    }
}
