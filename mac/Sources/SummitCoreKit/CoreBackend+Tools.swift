// Tools paths the Python helper used to serve, answered from Summit's own database (2026-12-18):
//
//   GET /api/version                 {"version"}: the app's version
//   GET /api/pending                 what isn't analysed / on the map yet, and the update job
//   GET|POST|DELETE /api/update      "Update library": scan the music folder (read only) → queue analysis and sound
//                                    fingerprints → place new tracks on the map. Analysis itself runs in the core's
//                                    background workers; this job only kicks it and lays out what's ready.
//   POST /api/reload                 no-op (the library reloads itself when the core changes)
//   GET /api/loudness                coverage, median, histogram, outliers (EBU R128 from the core's analysis)
//   POST|DELETE /api/loudness/run    queue loudness for tracks that have none (the analysis workers measure it)
//   GET /api/loudness/outliers       every quiet / loud outlier + a playlist name
import Foundation
import PerformEngine
import SummitKit

/// The update job's state (one at a time).
final class ToolsJob: @unchecked Sendable {
    private let lock = NSLock()
    private var _running = false, _stage: String?, _code: Int?, _stopped = false, _log: [String] = []
    private var task: Task<Void, Never>?

    func snapshot() -> [String: Any] {
        lock.withLock {
            ["running": _running, "stage": _stage ?? NSNull(), "code": _code ?? NSNull(), "stopped": _stopped, "log": _log] as [String: Any]
        }
    }
    var running: Bool { lock.withLock { _running } }
    func stage(_ s: String, _ line: String) { lock.withLock { _stage = s; _log.append(line); if _log.count > 40 { _log.removeFirst() } } }
    func begin(_ t: Task<Void, Never>?) { lock.withLock { _running = true; _stopped = false; _code = nil; _log = []; task = t } }
    func set(task t: Task<Void, Never>) { lock.withLock { task = t } }
    func finish(code: Int) { lock.withLock { _running = false; _code = code; _stage = nil } }
    func stop() { lock.withLock { _stopped = true; task?.cancel() } }
    var stopped: Bool { lock.withLock { _stopped } }
}

extension CoreBackend {
    static let outlierDB = 3.0
    static let listN = 40

    /// The Tools paths, or nil when `a` (the path without "api") isn't one of them.
    func tool(_ method: String, _ a: [String], query: [String: String], body: [String: Any]) throws -> Data? {
        switch (method, a) {
        case ("GET", ["version"]):
            let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "dev"
            return try enc(["version": "Summit for Mac \(v)"])
        case ("GET", ["pending"]): return try enc(pending())
        case ("GET", ["update"]): return try enc(tools.snapshot())
        case ("POST", ["update"]): startUpdate(); return try enc(tools.snapshot())
        case ("DELETE", ["update"]): tools.stop(); return try enc(tools.snapshot())
        case ("POST", ["reload"]): return try enc(["ok": true])
        case ("GET", ["loudness"]): return try enc(loudness())
        case ("POST", ["loudness", "run"]):
            _ = try ok("analysis.queue_missing", ["kinds": ["loudness"]])
            return try enc(loudJob())
        case ("DELETE", ["loudness", "run"]):
            // Measuring is part of background analysis (Settings › Library database pauses it); nothing to stop here.
            return try enc(loudJob())
        case ("GET", ["loudness", "outliers"]):
            let which = query["which"] ?? ""
            guard which == "quiet" || which == "loud" else { throw SummitError.http(status: 400, detail: "which = quiet | loud") }
            return try enc(outliers(which))
        default: return nil
        }
    }

    private func enc(_ v: Any) throws -> Data { try JSONSerialization.data(withJSONObject: v, options: [.fragmentsAllowed]) }

    // MARK: library update

    private func mlCounts() -> [String: Int] {
        ((try? json("ml.status")) as? [String: Any])?["counts"] as? [String: Int] ?? [:]
    }

    func pending() throws -> [String: Any] {
        let st = try? core.status()
        let counts = st?.analysis.counts ?? [:]
        let queued = counts.values.map { $0["queued"] ?? 0 }.max() ?? 0
        let failed = counts.values.map { $0["failed"] ?? 0 }.max() ?? 0
        let ml = mlCounts()
        var job = tools.snapshot()
        if let s = st?.scan, s.running, !tools.running {
            job = ["running": true, "stage": "scan", "progress": [s.done, s.total], "log": [] as [String]] as [String: Any]
        }
        return ["new": 0, "unanalyzed": queued + (ml["queued"] ?? 0), "unplaced": ml["unplaced"] ?? 0,
                "failed": failed + (ml["failed"] ?? 0), "job": job]
    }

    func startUpdate() {
        guard !tools.running else { return }
        let core = self.core
        tools.begin(nil)
        let t = Task.detached(priority: .utility) { [tools] in
            tools.stage("scan", "Scanning the music folder (read only)…")
            try? core.scan(force: false)
            for _ in 0..<1200 {
                if Task.isCancelled { break }
                if let p = try? core.scanProgress(), !p.running { break }
                try? await Task.sleep(for: .milliseconds(250))
            }
            if Task.isCancelled || tools.stopped { tools.finish(code: 1); return }
            tools.stage("analyze", "Queueing analysis and sound fingerprints for new tracks…")
            _ = try? core.callRaw("analysis.queue_missing", "{}")
            _ = try? core.callRaw("ml.queue_missing", "{}")
            if Task.isCancelled || tools.stopped { tools.finish(code: 1); return }
            tools.stage("layout", "Placing analysed tracks on the map…")
            let r = (try? core.callRaw("ml.layout_new", "{}")).map { String(decoding: $0, as: UTF8.self) } ?? "no reply"
            tools.stage("layout", "Map: \(r.prefix(200))")
            tools.finish(code: 0)
        }
        tools.set(task: t)
    }

    // MARK: loudness

    struct LoudTrack { var id: String; var lufs: Double; var artist: String; var title: String }

    private func loudRows() -> (rows: [LoudTrack], total: Int) {
        let all = (try? core.tracks(CoreTrackQuery())) ?? []
        let present = all.filter { !$0.missing }
        let rows = present.compactMap { t in t.lufs.map { LoudTrack(id: t.uid, lufs: $0, artist: t.artist ?? "", title: t.title ?? "") } }
        return (rows, present.count)
    }

    private static func median(_ v: [Double]) -> Double? {
        guard !v.isEmpty else { return nil }
        let s = v.sorted(), n = s.count
        let m = n % 2 == 1 ? s[n / 2] : (s[n / 2 - 1] + s[n / 2]) / 2
        return (m * 10).rounded() / 10
    }

    private func loudJob() -> [String: Any] {
        let st = try? core.status()
        let q = st?.analysis.counts["loudness"]?["queued"] ?? 0
        return ["running": (st?.analysis.running ?? false) && q > 0, "stage": "loudness", "log": [] as [String]]
    }

    func loudness() -> [String: Any] {
        let (rows, total) = loudRows()
        let failed = (try? core.status())?.analysis.counts["loudness"]?["failed"] ?? 0
        let ref = Self.median(rows.map(\.lufs))
        var out: [String: Any] = ["total": total, "measured": rows.count, "failed": failed, "pending": max(0, total - rows.count),
                                  "median": ref ?? NSNull(), "outlier_db": Self.outlierDB, "job": loudJob()]
        guard let ref else { return out.merging(["hist": [], "quiet": [], "loud": [], "n_quiet": 0, "n_loud": 0]) { $1 } }
        func row(_ r: LoudTrack) -> [String: Any] {
            ["id": r.id, "lufs": r.lufs, "peak": NSNull(), "lra": NSNull(), "artist": r.artist, "title": r.title,
             "trim": ((ref - r.lufs) * 10).rounded() / 10, "clips": false]
        }
        let lo = max(rows.map { Int(($0.lufs).rounded(.down)) }.min() ?? -30, -30)
        let hi = min(rows.map { Int(($0.lufs).rounded(.down)) }.max() ?? 0, 0)
        var hist: [[Int]] = []
        if lo <= hi {
            var n = [Int](repeating: 0, count: hi - lo + 1)
            for r in rows { n[min(hi, max(lo, Int(r.lufs.rounded(.down)))) - lo] += 1 }
            hist = n.enumerated().map { [lo + $0.offset, $0.element] }
        }
        let quiet = rows.filter { ref - $0.lufs >= Self.outlierDB }.sorted { $0.lufs < $1.lufs }
        let loud = rows.filter { ref - $0.lufs <= -Self.outlierDB }.sorted { $0.lufs > $1.lufs }
        out["hist"] = hist
        out["n_quiet"] = quiet.count
        out["n_loud"] = loud.count
        out["quiet"] = quiet.prefix(Self.listN).map(row)
        out["loud"] = loud.prefix(Self.listN).map(row)
        return out
    }

    func outliers(_ which: String) -> [String: Any] {
        let (rows, _) = loudRows()
        guard let ref = Self.median(rows.map(\.lufs)) else { return ["ids": [], "name": ""] }
        let picked = which == "quiet"
            ? rows.filter { ref - $0.lufs >= Self.outlierDB }.sorted { $0.lufs < $1.lufs }
            : rows.filter { ref - $0.lufs <= -Self.outlierDB }.sorted { $0.lufs > $1.lufs }
        let word = which == "quiet" ? "Quiet" : "Loud", sign = which == "quiet" ? "−" : "+"
        return ["ids": picked.map(\.id), "name": "\(word): \(sign)\(String(format: "%g", Self.outlierDB)) dB or more from \(ref) LUFS"]
    }
}
