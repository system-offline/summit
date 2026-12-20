// Summit is English only (the user dropped Japanese on 2026-12-19; mac/scripts/strip-japanese.py did the removal).
// These fail if Japanese text (Hiragana, Katakana, CJK ideographs) comes back into code or string literals under
// mac/Sources or mac/Tests, or if a `ja:` argument / parameter does. Comments may still mention Japanese.
import Foundation
import Testing

private let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../..").standardized

private func swiftFiles(_ dir: String) -> [(String, String)] {
    let base = root.appendingPathComponent(dir)
    var out: [(String, String)] = []
    for case let u as URL in FileManager.default.enumerator(at: base, includingPropertiesForKeys: nil) ?? .init()
    where u.pathExtension == "swift" {
        if let s = try? String(contentsOf: u, encoding: .utf8) { out.append((u.path.replacingOccurrences(of: root.path + "/", with: ""), s)) }
    }
    return out.sorted { $0.0 < $1.0 }
}

/// The source with comments blanked out (string literals kept, newlines kept so line numbers hold).
/// Knows `//` and nested `/* */` comments, `"…"`, `"""…"""` and `#"…"#` literals and `\"` escapes.
func codeWithoutComments(_ src: String) -> String {
    let c = Array(src.unicodeScalars)
    var out = String.UnicodeScalarView()
    var i = 0
    func at(_ k: Int, _ s: String) -> Bool {
        let u = Array(s.unicodeScalars)
        guard k + u.count <= c.count else { return false }
        return Array(c[k..<k + u.count]) == u
    }
    while i < c.count {
        if at(i, "//") {
            while i < c.count, c[i] != "\n" { i += 1 }
        } else if at(i, "/*") {
            var depth = 0
            repeat {
                if at(i, "/*") { depth += 1; i += 2 } else if at(i, "*/") { depth -= 1; i += 2 } else { if c[i] == "\n" { out.append("\n") }; i += 1 }
            } while i < c.count && depth > 0
        } else if c[i] == "\"" || (c[i] == "#" && (i + 1..<c.count).first(where: { c[$0] != "#" }).map { c[$0] == "\"" } == true) {
            var hashes = 0
            while c[i] == "#" { hashes += 1; out.append(c[i]); i += 1 }
            let multi = at(i, "\"\"\"")
            let close = (multi ? "\"\"\"" : "\"") + String(repeating: "#", count: hashes)
            let open = multi ? 3 : 1
            for _ in 0..<open { out.append(c[i]); i += 1 }
            while i < c.count, !at(i, close) {
                if c[i] == "\\" && i + 1 < c.count { out.append(c[i]); i += 1 }
                out.append(c[i]); i += 1
            }
            for _ in 0..<close.unicodeScalars.count where i < c.count { out.append(c[i]); i += 1 }
        } else {
            out.append(c[i]); i += 1
        }
    }
    return String(out)
}

private func isJapanese(_ u: Unicode.Scalar) -> Bool {
    switch u.value {
    case 0x3040...0x30FF, 0x31F0...0x31FF, 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xF900...0xFAFF, 0xFF66...0xFF9F: return true
    default: return false
    }
}

private func offendersIn(_ code: String) -> [Substring] {
    code.split(separator: "\n").filter { $0.unicodeScalars.contains(where: isJapanese) }
}

/// The only Japanese literals allowed: (file, exact literal). The 氷 ("ice") brand ornament next to the SUMMIT logo
/// is design, not interface text (the user kept it). Spelled with escapes so this file stays Japanese-free.
private let allowed: [(path: String, literal: String)] = [
    ("Sources/Summit/Shell/Sidebar.swift", "Text(\"\u{6C37}\")"),
]

private func offenders(_ match: (String) -> Bool) -> [String] {
    (swiftFiles("Sources") + swiftFiles("Tests")).flatMap { path, src in
        codeWithoutComments(src).split(separator: "\n", omittingEmptySubsequences: false).enumerated()
            .filter { line in
                let l = allowed.filter { $0.path == path }.reduce(String(line.element)) { $0.replacingOccurrences(of: $1.literal, with: "") }
                return match(l)
            }
            .map { "\(path):\($0.offset + 1): \($0.element.trimmingCharacters(in: .whitespaces).prefix(100))" }
    }
}

@Test func noJapaneseTextInCodeOrStrings() {
    let bad = offenders { $0.unicodeScalars.contains(where: isJapanese) }
    #expect(bad.isEmpty, "Japanese text in code or string literals (Summit is English only):\n\(bad.joined(separator: "\n"))")
}

@Test func noJapaneseArguments() {
    let ja = try! NSRegularExpression(pattern: #"(^|[^\w.$])ja\s*:(?!:)"#)
    let bad = offenders { line in
        // Only code, not string contents ("ja": in a JSON fixture is data).
        let code = line.replacingOccurrences(of: #""(?:[^"\\]|\\.)*""#, with: "\"\"", options: .regularExpression)
        return ja.firstMatch(in: code, range: NSRange(location: 0, length: (code as NSString).length)) != nil
    }
    #expect(bad.isEmpty, "`ja:` is back (Summit is English only; run mac/scripts/strip-japanese.py):\n\(bad.joined(separator: "\n"))")
}

@Test func commentStripperKeepsStringsAndDropsComments() {
    let j = "\u{65E5}\u{672C}"   // spelled with escapes so this file stays Japanese-free itself
    let src = "let a = \"// not a comment \(j)\" // \(j)X\n/* \(j) /* nested */ */ let b = #\"raw \"\(j)\"\"#\nlet c = \"\"\"\nmulti \(j)\n\"\"\""
    let code = codeWithoutComments(src)
    #expect(code.contains("// not a comment \(j)"))
    #expect(!code.contains("\(j)X"))
    #expect(!code.contains("nested"))
    #expect(code.contains("raw \"\(j)\""))
    #expect(code.contains("multi \(j)"))
    #expect(code.split(separator: "\n", omittingEmptySubsequences: false).count == src.split(separator: "\n", omittingEmptySubsequences: false).count)
    #expect(offendersIn(code).count == 3)
}
