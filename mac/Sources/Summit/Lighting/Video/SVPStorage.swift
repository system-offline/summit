import Foundation

/// Where show videos live (PIPELINE.md section 3):
///
///     ~/Documents/Summit Show Videos/                      (SUMMIT_VIDEOS_DIR overrides, for tests and snapshots)
///         Artist – Title · Showcase · 1080p120.mp4      the film
///         Artist – Title · Showcase · 1080p120.json     its sidecar (SVPSidecar)
///         .posters/<id>.jpg                             list thumbnails
///         .queue/<job id>/job.json                      a job in progress (SVPJobRecord), rewritten at each checkpoint
///         .queue/<job id>/edl.json                      the Director's EDL for it
///         .queue/<job id>/chunk-0007.mov                finished video chunks (renamed from .part when complete)
enum SVPStorage {
    static var root: URL {
        if let d = ProcessInfo.processInfo.environment["SUMMIT_VIDEOS_DIR"], !d.isEmpty { return URL(fileURLWithPath: d, isDirectory: true) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Documents/Summit Show Videos", isDirectory: true)
    }
    static var queueDir: URL { root.appendingPathComponent(".queue", isDirectory: true) }
    static var postersDir: URL { root.appendingPathComponent(".posters", isDirectory: true) }

    static func jobDir(_ id: String) -> URL { queueDir.appendingPathComponent(id, isDirectory: true) }
    static func chunkURL(_ id: String, _ k: Int, part: Bool = false) -> URL {
        jobDir(id).appendingPathComponent(String(format: "chunk-%04d.%@", k, part ? "part.mov" : "mov"))
    }
    static func posterURL(_ id: String) -> URL { postersDir.appendingPathComponent("\(id).jpg") }

    static func ensure() throws {
        try FileManager.default.createDirectory(at: queueDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: postersDir, withIntermediateDirectories: true)
    }

    // MARK: jobs

    static func save(_ r: SVPJobRecord) throws {
        try FileManager.default.createDirectory(at: jobDir(r.id), withIntermediateDirectories: true)
        let d = try SVPSidecar.encoder().encode(r)
        try d.write(to: jobDir(r.id).appendingPathComponent("job.json"), options: .atomic)
    }

    /// Every unfinished job, oldest first. Jobs that were running when the app stopped come back as queued, and
    /// their checkpoint is checked against the chunk files actually on disk.
    static func loadJobs() -> [SVPJobRecord] {
        let fm = FileManager.default
        guard let ids = try? fm.contentsOfDirectory(atPath: queueDir.path) else { return [] }
        var out: [SVPJobRecord] = []
        for id in ids where !id.hasPrefix(".") {
            guard let d = try? Data(contentsOf: jobDir(id).appendingPathComponent("job.json")),
                  var r = try? SVPSidecar.decoder().decode(SVPJobRecord.self, from: d) else { continue }
            if r.state.isTerminal { removeJob(id); continue }
            if r.state.isActive { r.apply(.interrupt) }
            r.doneChunks = verifiedChunks(r)
            out.append(r)
        }
        return out.sorted { $0.created < $1.created }
    }

    /// The checkpoint is the files: a chunk counts only if its finished file is there.
    static func verifiedChunks(_ r: SVPJobRecord) -> [Int] {
        // [fixlight] …and isn't empty (a cheap check here; render() reads every chunk before it trusts it).
        r.doneChunks.filter { k in
            ((try? FileManager.default.attributesOfItem(atPath: chunkURL(r.id, k).path)[.size]) as? NSNumber)?.int64Value ?? 0 > 0
        }.sorted()
    }

    static func removeJob(_ id: String) { try? FileManager.default.removeItem(at: jobDir(id)) }

    // MARK: films

    struct Film: Identifiable, Equatable, Sendable {
        var id: String { sidecar.id }
        var sidecar: SVPSidecar
        var url: URL
        var sidecarURL: URL
        var poster: URL?
    }

    /// Finished films with a readable sidecar whose film is present, newest first.
    static func films() -> [Film] {
        let fm = FileManager.default
        guard let names = try? fm.contentsOfDirectory(atPath: root.path) else { return [] }
        var out: [Film] = []
        for n in names where n.hasSuffix(".json") && !n.hasPrefix(".") {
            let u = root.appendingPathComponent(n)
            guard let d = try? Data(contentsOf: u), let s = try? SVPSidecar.decoder().decode(SVPSidecar.self, from: d),
                  s.format == SVPSidecar.kind else { continue }
            let film = root.appendingPathComponent(s.file)
            guard fm.fileExists(atPath: film.path) else { continue }
            let p = posterURL(s.id)
            out.append(Film(sidecar: s, url: film, sidecarURL: u, poster: fm.fileExists(atPath: p.path) ? p : nil))
        }
        return out.sorted { $0.sidecar.created > $1.sidecar.created }
    }

    /// "Artist – Title · Showcase · 1080p120" (+ " · 60 s"), safe for a file name, unique in the folder.
    static func baseName(artist: String, title: String, style: String, length: SVPLength, quality: SVPQuality) -> String {
        var s = [artist, title].filter { !$0.isEmpty }.joined(separator: " – ")
        if s.isEmpty { s = "Show video" }
        s += " · \(style)"
        if let h = length.highlightSeconds { s += " · \(Int(h)) s" }
        s += " · \(quality.label)"
        s = s.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
        if s.count > 180 { s = String(s.prefix(180)) }
        var name = s, k = 2
        while FileManager.default.fileExists(atPath: root.appendingPathComponent(name + ".mp4").path)
            || FileManager.default.fileExists(atPath: root.appendingPathComponent(name + ".json").path) {
            name = "\(s) (\(k))"; k += 1
        }
        return name
    }

    /// A free name in a folder (Copy to Downloads): "x.mp4", "x 2.mp4", …
    static func freeURL(in dir: URL, name: String) -> URL {
        let base = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        var u = dir.appendingPathComponent(name), k = 2
        while FileManager.default.fileExists(atPath: u.path) { u = dir.appendingPathComponent("\(base) \(k).\(ext)"); k += 1 }
        return u
    }
}
