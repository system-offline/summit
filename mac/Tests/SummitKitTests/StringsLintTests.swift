// [fixlib] QA bug 8: Library, Explore, Settings, Sync and the shell speak one English (US: "analyze", "color"; QA
// found "1 TO ANALYZE" next to "Analysed" and "ANALYSE...").
// Scans the source of those screens for `L("key", en: "…", ja: …)` calls.
import Foundation
import Testing

private let areas = ["Settings", "Sync", "Shell", "Library", "Playlists", "Search", "Discover", "Tree", "Map", "Tagging"]

private func sources() -> [(String, String)] {
    let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../Sources/Summit").standardized
    var out: [(String, String)] = []
    for a in areas {
        let dir = root.appendingPathComponent(a)
        for case let u as URL in FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil) ?? .init()
        where u.pathExtension == "swift" {
            if let s = try? String(contentsOf: u, encoding: .utf8) { out.append(("\(a)/\(u.lastPathComponent)", s)) }
        }
    }
    return out
}

private let lit = #""(?:[^"\\]|\\.)*""#
/// L("key", en: "…" [+ "…"] [, ja: nil | "…"]
private let call = try! NSRegularExpression(pattern: #"L\(\s*"# + lit + #"\s*,\s*en:\s*("# + lit + #"(?:\s*\+\s*"# + lit + #")*)(\s*,\s*ja:\s*(nil|"# + lit + "))?")

private func calls() -> [(file: String, line: Int, en: String, ja: String?)] {
    sources().flatMap { file, s -> [(file: String, line: Int, en: String, ja: String?)] in
        let ns = s as NSString
        return call.matches(in: s, range: NSRange(location: 0, length: ns.length)).map { m in
            let line = ns.substring(to: m.range.location).filter { $0 == "\n" }.count + 1
            let en = ns.substring(with: m.range(at: 1))
            let ja = m.range(at: 3).location == NSNotFound ? nil : ns.substring(with: m.range(at: 3))
            return (file, line, en, ja)
        }
    }
}

@Test func libraryAndSettingsStringsUseUSSpelling() {
    let uk = try! NSRegularExpression(pattern: #"\b(analys(e|ed|es|ing)|colour\w*)\b"#, options: [.caseInsensitive])
    let bad = calls().filter { uk.firstMatch(in: $0.en, range: NSRange(location: 0, length: ($0.en as NSString).length)) != nil }
        .map { "\($0.file):\($0.line) \($0.en.prefix(80))" }
    #expect(bad.isEmpty, "UK spelling (use analyze / color): \(bad)")
}
