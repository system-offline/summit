import Foundation

// [changelog] What's New: the release notes (CHANGELOG.md at the repo root, copied into the app's Resources by
// bundle.sh), which release this build is, and the once-per-release "Updated to Release N" toast.
// Pure logic here (tested in Tests/ChangelogTests); the window is CLGWindow.swift.

/// One `- **Lead:** text` bullet. `markdown` is the bullet's inline Markdown (rendered with bold and code);
/// `lead` / `body` are the plain-text halves (lead = the leading bold run without its colon, may be empty).
struct CLGBullet: Equatable, Identifiable {
    var id: Int
    var markdown: String
    var lead: String
    var body: String
    /// Plain text (Markdown markers removed), for search.
    var plain: String { lead.isEmpty ? body : "\(lead): \(body)" }
}

/// `## Release N · date · commit` and its top-level bullets.
struct CLGRelease: Equatable, Identifiable {
    var number: Int
    var date: String
    var commit: String
    var bullets: [CLGBullet]
    var id: Int { number }

    /// Short hashes of different lengths name the same commit when one is a prefix of the other (7+ chars).
    func matches(commit c: String) -> Bool {
        let a = commit.lowercased(), b = c.lowercased().trimmingCharacters(in: .whitespaces)
        guard a.count >= 7, b.count >= 7 else { return false }
        return a.hasPrefix(b) || b.hasPrefix(a)
    }

    /// Bullets containing every word of `query` (case- and diacritic-insensitive). A query that matches the
    /// heading ("release 11", the date, the commit) keeps every bullet.
    func filtered(_ query: String) -> [CLGBullet] {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return bullets }
        let head = "release \(number) \(date) \(commit)"
        func has(_ s: String) -> Bool { words.allSatisfy { s.range(of: $0, options: [.caseInsensitive, .diacriticInsensitive]) != nil } }
        if has(head) { return bullets }
        return bullets.filter { has($0.plain) }
    }
}

enum CLGParser {
    /// Parses the changelog; releases newest first (by number, whatever order the file has). Lines that aren't a
    /// release heading or a top-level bullet are skipped (the intro); an indented line continues the bullet above
    /// unless it is a nested bullet (only top-level bullets are kept).
    static func parse(_ text: String) -> [CLGRelease] {
        var out: [CLGRelease] = []
        var cur: CLGRelease?
        var bullet: String?
        func flushBullet() {
            if let b = bullet, cur != nil {
                let (lead, body) = split(b)
                cur!.bullets.append(CLGBullet(id: cur!.bullets.count, markdown: b, lead: lead, body: body))
            }
            bullet = nil
        }
        func flushRelease() { flushBullet(); if let c = cur { out.append(c) }; cur = nil }
        for raw in text.components(separatedBy: .newlines) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if raw.hasPrefix("## ") {
                flushRelease()
                cur = heading(String(raw.dropFirst(3)))
            } else if raw.hasPrefix("#") {
                flushRelease()
            } else if raw.hasPrefix("- ") || raw.hasPrefix("* ") {
                flushBullet()
                if cur != nil { bullet = String(raw.dropFirst(2)).trimmingCharacters(in: .whitespaces) }
            } else if line.isEmpty {
                flushBullet()
            } else if raw.first == " " || raw.first == "\t", bullet != nil {
                if line.hasPrefix("- ") || line.hasPrefix("* ") { continue }   // nested bullet: not top-level
                bullet! += " " + line
            }
        }
        flushRelease()
        return out.sorted { $0.number > $1.number }
    }

    /// "Release 12 · 2026-12-18 · c37a9da" (the date and commit are optional).
    static func heading(_ s: String) -> CLGRelease? {
        let parts = s.components(separatedBy: "·").map { $0.trimmingCharacters(in: .whitespaces) }
        guard let first = parts.first else { return nil }
        let digits = first.split(separator: " ").last.flatMap { Int($0) }
        guard first.lowercased().hasPrefix("release"), let n = digits else { return nil }
        return CLGRelease(number: n, date: parts.count > 1 ? parts[1] : "",
                          commit: parts.count > 2 ? parts[2].trimmingCharacters(in: CharacterSet(charactersIn: "`")) : "",
                          bullets: [])
    }

    /// "**Lead:** text" → ("Lead", "text"); plain text with `code` and ** markers removed.
    static func split(_ md: String) -> (String, String) {
        if md.hasPrefix("**"), let end = md.range(of: "**", range: md.index(md.startIndex, offsetBy: 2)..<md.endIndex) {
            var lead = String(md[md.index(md.startIndex, offsetBy: 2)..<end.lowerBound])
            var rest = String(md[end.upperBound...])
            if lead.hasSuffix(":") { lead.removeLast() }
            if rest.hasPrefix(":") { rest.removeFirst() }
            return (plain(lead).trimmingCharacters(in: .whitespaces), plain(rest).trimmingCharacters(in: .whitespaces))
        }
        return ("", plain(md))
    }

    static func plain(_ md: String) -> String {
        if let a = try? AttributedString(markdown: md, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)) {
            return String(a.characters)
        }
        return md.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
    }
}

/// Where the changelog comes from: the app bundle's Resources/CHANGELOG.md, or (swift run / snap.sh) the repo's.
enum CLGSource {
    static var repoFile: URL {
        // Sources/Summit/Changelog/CLGModel.swift → repo root
        var u = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { u.deleteLastPathComponent() }
        return u.appendingPathComponent("CHANGELOG.md")
    }

    static func candidates(bundle: Bundle = .main) -> [URL] {
        var out: [URL] = []
        if let r = bundle.resourceURL { out.append(r.appendingPathComponent("CHANGELOG.md")) }
        out.append(repoFile)
        return out
    }

    /// The first changelog that exists, and its releases (nil: none found).
    static func load(bundle: Bundle = .main) -> (url: URL, releases: [CLGRelease])? {
        for u in candidates(bundle: bundle) {
            if let s = try? String(contentsOf: u, encoding: .utf8) { return (u, CLGParser.parse(s)) }
        }
        return nil
    }
}

/// Which release this build is. bundle.sh writes `SummitCommit` (git rev-parse --short HEAD) and `SummitRelease`
/// (the newest changelog release whose commit is HEAD or an ancestor of it) into Info.plist. A dev build has neither.
struct CLGBuild: Equatable {
    var commit: String?
    var release: Int?

    static var current: CLGBuild {
        let i = Bundle.main.infoDictionary
        let c = (ProcessInfo.processInfo.environment["SUMMIT_BUILD_COMMIT"] ?? i?["SummitCommit"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        let r = (i?["SummitRelease"] as? String).flatMap(Int.init) ?? (i?["SummitRelease"] as? Int)
        return CLGBuild(commit: c, release: r)
    }

    /// The running release: the one whose commit is this build's commit; otherwise the release bundle.sh found by
    /// ancestry (a build made after that release's commit, e.g. the changelog commit itself), if it's listed.
    func running(in releases: [CLGRelease]) -> CLGRelease? {
        if let c = commit, let r = releases.first(where: { $0.matches(commit: c) }) { return r }
        if let n = release { return releases.first { $0.number == n } }
        return nil
    }
}

/// The once-per-release "Updated to Release N" toast. Remembers the newest release announced (or opened).
struct CLGSeen {
    static let key = "summit.changelog.lastSeenRelease"
    let defaults: UserDefaults

    var lastSeen: Int? { defaults.object(forKey: Self.key) as? Int }

    /// True once for each release newer than any seen before (records it). A downgrade or the same release: false.
    func claim(_ running: Int?) -> Bool {
        guard let r = running, r > (lastSeen ?? 0) else { return false }
        defaults.set(r, forKey: Self.key)
        return true
    }

    /// Opening the window counts as seeing the release (no toast for it later).
    func markSeen(_ running: Int?) {
        guard let r = running, r > (lastSeen ?? 0) else { return }
        defaults.set(r, forKey: Self.key)
    }
}

/// `Summit --changelog-check [file]`: parse the bundled (or given) changelog, print a summary, exit 1 if it is
/// missing or has no releases. bundle.sh runs it on the built app.
enum CLGCheck {
    static func runIfRequested() {
        let a = CommandLine.arguments
        guard let k = a.firstIndex(of: "--changelog-check") else { return }
        let found: (url: URL, releases: [CLGRelease])?
        if k + 1 < a.count, let s = try? String(contentsOfFile: a[k + 1], encoding: .utf8) {
            found = (URL(fileURLWithPath: a[k + 1]), CLGParser.parse(s))
        } else {
            found = CLGSource.load()
        }
        guard let f = found, let newest = f.releases.first, f.releases.allSatisfy({ !$0.bullets.isEmpty }) else {
            print("changelog: missing, empty, or a release has no bullets (\(found?.url.path ?? "not found"))"); ProcessExit.leave(1)
        }
        let run = CLGBuild.current.running(in: f.releases).map { "Release \($0.number)" } ?? "not listed"
        print("changelog: \(f.releases.count) releases, newest Release \(newest.number); running: \(run) (\(f.url.path))")
        ProcessExit.leave(0)
    }
}
