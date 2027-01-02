import AppKit
import AVFoundation
import Observation
import SummitCoreKit
import SummitKit
import SummitUI

/// Show videos: the job queue and the film library (Lighting › Videos). One job at a time, on a utility-QoS thread;
/// held back while Live mode is on or a Perform deck is playing; every 4 s of film is a checkpoint, so a pause, a
/// quit or a crash loses at most one chunk. Costs nothing until used: no timer, no thread, no Metal when idle.
@MainActor @Observable
final class SVPQueue {
    static let shared = SVPQueue()

    struct Progress: Equatable {
        var framesDone = 0
        var totalFrames = 0
        /// Frames per second rendered in this run.
        var fps = 0.0
        var fraction: Double { totalFrames > 0 ? Double(framesDone) / Double(totalFrames) : 0 }
    }

    private(set) var jobs: [SVPJobRecord] = []
    private(set) var films: [SVPStorage.Film] = []
    private(set) var progress: [String: Progress] = [:]
    private(set) var runningID: String?
    /// Why queued jobs are waiting (nil = free to run).
    private(set) var holdReason: String?
    private(set) var loaded = false

    /// The options sheet: track ids it was opened for (nil = closed).
    var sheetIDs: [String]?
    /// The player: film id playing inline (nil = none).
    var playingID: String?
    /// Snapshots only: which Lighting view to show.
    var snapshotView: String?
    /// The Videos list's selection (film and job ids).
    var selection: Set<String> = []
    /// The Videos view is on screen (Space plays).
    @ObservationIgnored var visible = false

    /// Space on the Lighting screen: play / close the selected film. False = not ours (the decks keep Space).
    func handleSpace() -> Bool {
        guard visible, UserDefaults.standard.string(forKey: "light.view") == "videos" else { return false }
        if playingID != nil { playingID = nil; return true }
        guard let f = films.first(where: { selection.contains($0.id) }) else { return false }
        playingID = f.id
        return true
    }

    @ObservationIgnored weak var app: AppModel?
    @ObservationIgnored private var control: SVPControl?
    @ObservationIgnored private var gateObserverID: UUID?
    @ObservationIgnored private var lastPost = 0.0

    private init() {}

    func attach(_ app: AppModel) {
        if self.app == nil { self.app = app }
        load()
    }

    /// Read the queue and the library from disk (once), and start what's waiting.
    /// [aklight] Read off the main thread (about 10 ms of disk and decoding: it ran in the first Lighting show's
    /// frame); snapshots read it in place (their scripts use it right after).
    func load() {
        guard !loaded else { return }
        loaded = true
        if LightModel.isSnapshot {
            apply(SVPStorage.loadJobs(), SVPStorage.films())
            return
        }
        Task.detached(priority: .utility) {
            let j = SVPStorage.loadJobs(), f = SVPStorage.films()
            await MainActor.run { [j, f] in SVPQueue.shared.apply(j, f) }
        }
    }

    private func apply(_ loadedJobs: [SVPJobRecord], _ loadedFilms: [SVPStorage.Film]) {
        // Jobs queued while reading stay (after the saved ones).
        let ids = Set(loadedJobs.map(\.id))
        jobs = loadedJobs + jobs.filter { !ids.contains($0.id) }
        films = loadedFilms
        for j in jobs { progress[j.id] = Progress(framesDone: j.framesDone, totalFrames: j.totalFrames ?? 0) }
        schedule()
    }

    /// Read off the main thread: every film's file is opened and decoded (30 ms on the click that showed Videos).
    func refreshFilms() {
        if LightModel.isSnapshot { films = SVPStorage.films(); return }
        Task.detached(priority: .userInitiated) {
            let f = SVPStorage.films()
            await MainActor.run { if SVPQueue.shared.films != f { SVPQueue.shared.films = f } }
        }
    }

    var totalBytes: Int64 { films.reduce(0) { $0 + $1.sidecar.bytes } }

    // MARK: measured speed

    /// Frames per second this Mac has rendered at this quality (all finished jobs), nil before the first.
    /// (`fps2`: speeds measured before the faster renderer no longer apply.)
    func measuredFPS(_ q: SVPQuality) -> Double? {
        let v = UserDefaults.standard.double(forKey: "video.fps2.\(q.rawValue)")
        return v > 0 ? v : nil
    }
    private func recordSpeed(_ r: SVPJobRecord) {
        guard r.renderSeconds > 1, r.renderedFrames > 0 else { return }
        let fps = Double(r.renderedFrames) / r.renderSeconds
        let old = measuredFPS(r.spec.quality)
        UserDefaults.standard.set(old.map { 0.5 * $0 + 0.5 * fps } ?? fps, forKey: "video.fps2.\(r.spec.quality.rawValue)")
    }

    // MARK: queueing

    /// Queue a film. Resolves the audio file; the show must exist.
    func enqueue(trackID: String, style: SVPStyle, length: SVPLength, quality: SVPQuality, titles: Bool) {
        guard let app, let t = app.library.track(id: trackID) else { return }
        let show = LightModel.showsDir.appendingPathComponent("\(trackID).json").path
        guard FileManager.default.fileExists(atPath: show) else {
            app.toasts.error(SVPS.noShow(t.title)); return
        }
        let strings = SVPS.overlayStrings()
        Task {
            let file = try? await app.api.trackInfo(index: t.index).track.file
            guard let file, FileManager.default.isReadableFile(atPath: file) else {
                app.toasts.error(SVPS.noAudio(t.title)); return
            }
            let spec = SVPJobSpec(trackID: trackID, title: t.title, artist: t.artist, showPath: show, audioPath: file,
                                  style: style, length: length, quality: quality, titles: titles, strings: strings)
            let id = self.add(spec).id
            guard self.jobs.contains(where: { $0.id == id }) else { return }
            app.toasts.show(SVPS.queued(t.title), action: SVPS.open) { [weak self] in self?.open() }
        }
    }

    /// Add a ready spec (tests and the harness use this directly).
    @discardableResult
    func add(_ spec: SVPJobSpec) -> SVPJobRecord {
        load()
        let r = SVPJobRecord(id: Self.newID(), spec: spec, created: Date())
        do { try SVPStorage.ensure(); try SVPStorage.save(r) } catch {
            app?.toasts.error(SVPS.failed(r.spec.title, SVPS.humanError(SVPS.why(error) ?? "")))
            return r
        }
        jobs.append(r)
        progress[r.id] = Progress()
        schedule()
        return r
    }

    nonisolated static func newID() -> String { String(UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(16)).lowercased() }

    func open() {
        UserDefaults.standard.set("videos", forKey: "light.view")
        app?.router.go(.lighting)
    }

    // MARK: control

    func pause(_ id: String) {
        if id == runningID { control?.stop = .pause; return }
        mutate(id) { $0.apply(.pause) }
    }

    func resume(_ id: String) {
        mutate(id) { $0.apply(.resume) }
        schedule()
    }

    func cancel(_ id: String) {
        if id == runningID { control?.stop = .cancel; return }
        jobs.removeAll { $0.id == id }
        progress[id] = nil
        SVPStorage.removeJob(id)
    }

    private func mutate(_ id: String, _ f: (inout SVPJobRecord) -> Void) {
        guard let i = jobs.firstIndex(where: { $0.id == id }) else { return }
        f(&jobs[i])
        try? SVPStorage.save(jobs[i])
    }

    // MARK: gate

    /// Live mode or a playing deck (including its 20 s hold cooldown) holds rendering back via LiveActivityGate (ADR-0013).
    func currentHold() -> String? {
        let gate = LiveActivityGate.shared
        if gate.liveModeOn || SessionGuard.shared.hasPendingLiveModeRestore { return SVPS.holdLive }
        if gate.playbackHeld { return SVPS.holdDecks }
        return nil
    }

    /// Start the next job if nothing runs and nothing holds us back. Observes `LiveActivityGate` directly (ADR-0014).
    func schedule() {
        holdReason = currentHold()
        let waiting = jobs.contains { $0.state == .queued } || runningID != nil
        if waiting && gateObserverID == nil {
            gateObserverID = LiveActivityGate.shared.addObserver { _ in
                SVPQueue.shared.schedule()
            }
        } else if !waiting, let id = gateObserverID {
            LiveActivityGate.shared.removeObserver(id)
            gateObserverID = nil
        }
        if let _ = holdReason, runningID != nil, control?.stop == nil { control?.stop = .interrupt }
        guard runningID == nil, holdReason == nil, let i = jobs.firstIndex(where: { $0.state == .queued }) else { return }
        let hasEDL = jobs[i].totalFrames != nil
            && FileManager.default.fileExists(atPath: SVPStorage.jobDir(jobs[i].id).appendingPathComponent("edl.json").path)
        jobs[i].apply(.start(hasEDL: hasEDL))
        try? SVPStorage.save(jobs[i])
        run(jobs[i])
    }

    private func run(_ r0: SVPJobRecord) {
        let c = SVPControl()
        control = c
        runningID = r0.id
        let id = r0.id
        let thread = Thread {
            var r = r0
            func post(_ rec: SVPJobRecord?, _ p: Progress?) {
                DispatchQueue.main.async { MainActor.assumeIsolated { SVPQueue.shared.update(id, rec, p) } }
            }
            do {
                if r.state == .directing {
                    try SVPWorker.direct(&r)
                    r.apply(.directed)
                    try? SVPStorage.save(r)
                    post(r, Progress(framesDone: 0, totalFrames: r.totalFrames ?? 0))
                }
                let total = r.totalFrames ?? 0
                var last = 0.0
                try SVPWorker.render(&r, control: c, checkpoint: { rec in
                    try? SVPStorage.save(rec)
                    post(rec, nil)
                }, progress: { done, fps in
                    let now = CACurrentMediaTime()
                    if now - last > 0.25 { last = now; post(nil, Progress(framesDone: done, totalFrames: total, fps: fps)) }
                })
                r.apply(.rendered)
                try? SVPStorage.save(r)
                post(r, nil)
                let side = try SVPWorker.finish(r, control: c)
                r.apply(.finished)
                r.output = side.file
                post(r, nil)
            } catch SVPError.stopped(let s) {
                DispatchQueue.main.async { MainActor.assumeIsolated { SVPQueue.shared.stopped(id, r, s) } }
            } catch {
                r.apply(.fail(error is SVPError ? "\(error)" : SVPS.why(error) ?? ""))
                try? SVPStorage.save(r)
                post(r, nil)
            }
        }
        thread.name = "Summit show video"
        thread.qualityOfService = .utility   // below the UI, the audio and the live lights
        thread.start()
    }

    private func update(_ id: String, _ rec: SVPJobRecord?, _ p: Progress?) {
        if let p { progress[id] = p }
        guard let rec, let i = jobs.firstIndex(where: { $0.id == id }) else { return }
        jobs[i] = rec
        if p == nil, var q = progress[id] { q.framesDone = max(q.framesDone, rec.framesDone); q.totalFrames = rec.totalFrames ?? 0; progress[id] = q }
        switch rec.state {
        case .done:
            recordSpeed(rec)
            jobs.remove(at: i)
            progress[id] = nil
            SVPStorage.removeJob(id)
            finishedRun()
            refreshFilms()
            app?.toasts.show(SVPS.done(rec.spec.title), action: SVPS.reveal) { [weak self] in
                if let f = self?.films.first(where: { $0.id == id }) { NSWorkspace.shared.activateFileViewerSelecting([f.url]) }
            }
        case .failed:
            finishedRun()
            app?.toasts.error(SVPS.failed(rec.spec.title, SVPS.humanError(rec.error ?? "")))
        default: break
        }
    }

    private func stopped(_ id: String, _ r: SVPJobRecord, _ s: SVPStop) {
        finishedRun()
        switch s {
        case .cancel:
            jobs.removeAll { $0.id == id }
            progress[id] = nil
            SVPStorage.removeJob(id)
        case .pause, .interrupt:
            var rec = r
            rec.apply(s == .pause ? .pause : .interrupt)
            if let i = jobs.firstIndex(where: { $0.id == id }) { jobs[i] = rec }
            try? SVPStorage.save(rec)
            if var p = progress[id] { p.framesDone = rec.framesDone; p.fps = 0; progress[id] = p }
        }
        schedule()
    }

    private func finishedRun() {
        runningID = nil
        control = nil
        DispatchQueue.main.async { MainActor.assumeIsolated { SVPQueue.shared.schedule() } }
    }

    /// Seconds left for a job, from this run's speed (or the measured / default speed before it has one).
    func eta(_ j: SVPJobRecord) -> Double? {
        guard let p = progress[j.id], p.totalFrames > 0 else { return nil }
        let rate = p.fps > 0.1 ? p.fps : (measuredFPS(j.spec.quality) ?? j.spec.quality.defaultRenderFPS)
        return Double(p.totalFrames - p.framesDone) / rate + 3
    }

    // MARK: films

    func reveal(_ ids: Set<String>) {
        let urls = films.filter { ids.contains($0.id) }.map(\.url)
        if !urls.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(urls) }
    }

    func copyToDownloads(_ ids: Set<String>) {
        let fm = FileManager.default
        guard let dl = fm.urls(for: .downloadsDirectory, in: .userDomainMask).first else { return }
        var copied: [URL] = []
        for f in films where ids.contains(f.id) {
            let dst = SVPStorage.freeURL(in: dl, name: f.url.lastPathComponent)
            do { try fm.copyItem(at: f.url, to: dst); copied.append(dst) } catch { app?.toasts.error(error, prefix: SVPS.copyFailed) }
        }
        guard !copied.isEmpty else { return }
        app?.toasts.show(SVPS.copied(copied.count), action: SVPS.reveal) { NSWorkspace.shared.activateFileViewerSelecting(copied) }
    }

    /// Move films (and their sidecars) to the Trash; Undo puts them back.
    func delete(_ ids: Set<String>) {
        let fm = FileManager.default
        var moved: [(from: URL, to: URL)] = []
        for f in films where ids.contains(f.id) {
            if playingID == f.id { playingID = nil }
            for u in [f.url, f.sidecarURL] {
                var out: NSURL?
                if (try? fm.trashItem(at: u, resultingItemURL: &out)) != nil, let o = out as URL? { moved.append((u, o)) }
            }
        }
        refreshFilms()
        guard !moved.isEmpty else { return }
        let n = ids.count
        let restore: @MainActor () -> Void = { [weak self] in
            for m in moved { try? fm.moveItem(at: m.to, to: m.from) }
            self?.refreshFilms()
        }
        app?.lightUndo.registerUndo(withTarget: self) { _ in MainActor.assumeIsolated { restore() } }
        app?.lightUndo.setActionName(SVPS.deleteAction(n))
        app?.toasts.show(SVPS.deleted(n), undo: restore)
    }

    // MARK: track menu

    func menuItems(_ ids: [String]) -> [TrackMenuItem] {
        guard ids.count == 1, let id = ids.first else { return [] }
        let has = FileManager.default.fileExists(atPath: LightModel.showsDir.appendingPathComponent("\(id).json").path)
        return [.action(has ? SVPS.makeMenu : SVPS.makeMenuNeedsShow, symbol: "film", enabled: has) { [weak self] in
            self?.sheetIDs = [id]
            self?.open()
        }]
    }

    // MARK: snapshots

    /// Snapshot hooks (Lighting `--param`, comma separated): `videos`, `vsheet:<id>`, `vrender:<id>` (a job shown
    /// mid-render, nothing actually runs).
    func snapshot(_ p: String) {
        for part in p.split(separator: ",").map(String.init) {
            if part == "videos" { snapshotView = "videos" }
            else if part.hasPrefix("vsheet:") { snapshotView = "videos"; sheetIDs = [String(part.dropFirst(7))] }
            else if part.hasPrefix("vrender:"), let app, let t = app.library.track(id: String(part.dropFirst(8))) {
                snapshotView = "videos"
                var r = SVPJobRecord(id: "snapshot", spec: SVPJobSpec(trackID: t.id, title: t.title, artist: t.artist, showPath: ""), created: Date())
                r.state = .rendering
                r.totalFrames = max(t.dur, 60) * 120
                r.chunkFrames = 480
                jobs = [r] + jobs.filter { $0.id != "snapshot" }
                progress["snapshot"] = Progress(framesDone: r.totalFrames! * 37 / 100, totalFrames: r.totalFrames!, fps: 11.8)
                runningID = "snapshot"
            }
            // App-path checks in an invisible snapshot process (no window on screen), through the same methods the
            // sheet and the buttons call: `make:<id>` (the sheet's Make with its current choices), `vplay`,
            // `vcopy`, `vdelete`, `vundo` (on the newest film). Each logs what it did to stderr.
            else if part.hasPrefix("make:") {
                snapshotView = "videos"
                let d = UserDefaults.standard
                let style = d.string(forKey: "video.style").flatMap(SVPStyle.init(rawValue:)) ?? .showcase
                let length = d.string(forKey: "video.length").flatMap(SVPLength.init(rawValue:)) ?? .full
                let quality = d.string(forKey: "video.quality2").flatMap(SVPQuality.init(rawValue:)) ?? .p1080_60
                enqueue(trackID: String(part.dropFirst(5)), style: style, length: length, quality: quality, titles: d.bool(forKey: "video.titles"))
                log("make \(part.dropFirst(5)) \(style.rawValue) \(length.rawValue) \(quality.rawValue)")
            }
            else if let f = films.first {
                switch part {
                case "vplay":
                    snapshotView = "videos"; selection = [f.id]; playingID = f.id
                    let a = AVURLAsset(url: f.url)
                    log("play \(f.url.lastPathComponent): playable \(a.isPlayable), \(String(format: "%.3f", a.duration.seconds)) s")
                case "vcopy":
                    copyToDownloads([f.id])
                    log("copied \(f.url.lastPathComponent) to Downloads")
                case "vdelete":
                    delete([f.id])
                    log("deleted \(f.url.lastPathComponent): film there \(FileManager.default.fileExists(atPath: f.url.path)), \(films.count) left")
                default: break
                }
            }
            if part == "vundo" {
                app?.toasts.runAction()   // the toast's Undo button
                log("undo: \(films.count) films, newest \(films.first?.url.lastPathComponent ?? "-")")
            }
        }
    }

    private func log(_ s: String) { FileHandle.standardError.write("video: \(s)\n".data(using: .utf8)!) }
}
