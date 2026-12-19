import Foundation
@testable import Summit
import Testing

/// [changelog] What's New: parsing, newest-first order, the running-release match, the once-per-release toast.
@Suite struct ChangelogTests {
    let sample = """
    # Summit changelog

    Newest first. Each release is a build (`~/summit/mac/build/Summit.app`).

    ## Release 9 · 2026-12-18 · f4d54c9
    - **Crash-proofing:** fixes for every crash, plus `35` more guarded.
    - **Mid-set freeze fixed:** a microscopic loop
      could lock the audio thread.
      - a nested detail that is not top-level

    ## Release 11 · 2026-12-19 · 925f359
    - **Accent markers:** off-beat stabs.
    - Plain bullet with no lead.

    ## Release 10 · 2026-12-18 · 5c1c584
    - **Undo (⌘Z)** restores the previous show.
    """

    @Test func testParsesHeadingsBulletsAndBold() {
        let r = CLGParser.parse(sample)
        #expect(r.map(\.number) == [11, 10, 9])
        let r9 = r.first { $0.number == 9 }!
        #expect(r9.date == "2026-12-18")
        #expect(r9.commit == "f4d54c9")
        #expect(r9.bullets.count == 2, "nested bullets are dropped, continuation lines joined")
        #expect(r9.bullets[0].lead == "Crash-proofing")
        #expect(r9.bullets[0].body == "fixes for every crash, plus 35 more guarded.")
        #expect(r9.bullets[1].body == "a microscopic loop could lock the audio thread.")
        let r11 = r.first!
        #expect(r11.bullets[1].lead == "")
        #expect(r11.bullets[1].body == "Plain bullet with no lead.")
        // bold lead without a colon
        #expect(r[1].bullets[0].lead == "Undo (⌘Z)")
        #expect(r[1].bullets[0].body == "restores the previous show.")
    }

    @Test func testRenderMakesBoldAndCodeRuns() {
        let a = CLGRender.attributed("**Lead:** text with `code`", query: "")
        #expect(String(a.characters) == "Lead: text with code")
        let runs = a.runs.map { (String(a[$0.range].characters), $0.font != nil) }
        #expect(runs.first?.0 == "Lead:")
        #expect(runs.first?.1 ?? false, "the lead has its own (semibold) font")
        #expect(runs.contains { $0.0 == "code" && $0.1 }, "inline code gets the monospaced font")
        #expect(runs.contains { $0.0 == " text with " && !$0.1 })
    }

    @Test func testFilter() {
        let r = CLGParser.parse(sample)
        let r9 = r.first { $0.number == 9 }!
        #expect(r9.filtered("FREEZE").map(\.lead) == ["Mid-set freeze fixed"])
        #expect(r9.filtered("audio loop").count == 1, "every word must match")
        #expect(r9.filtered("release 9").count == 2, "a heading match keeps the whole release")
        #expect(r9.filtered("f4d54c9").count == 2)
        #expect(r9.filtered("zebra").isEmpty)
        #expect(r9.filtered("  ").count == 2)
    }

    @Test func testRunningMatch() {
        let r = CLGParser.parse(sample)
        #expect(CLGBuild(commit: "925f359", release: nil).running(in: r)?.number == 11)
        #expect(CLGBuild(commit: "925f3591ab", release: nil).running(in: r)?.number == 11, "longer hash, same commit")
        #expect(CLGBuild(commit: "5C1C584", release: 11).running(in: r)?.number == 10, "exact commit wins over the hint")
        #expect(CLGBuild(commit: "abcdef0", release: 9).running(in: r)?.number == 9, "ancestry hint from bundle.sh")
        #expect(CLGBuild(commit: "abcdef0", release: nil).running(in: r) == nil)
        #expect(CLGBuild(commit: "925", release: nil).running(in: r) == nil, "too short to match")
        #expect(CLGBuild(commit: nil, release: 42).running(in: r) == nil, "a release not in the notes")
        #expect(CLGBuild(commit: nil, release: nil).running(in: r) == nil, "dev build")
    }

    @Test func testToastOncePerRelease() {
        let d = UserDefaults(suiteName: "ChangelogTests-\(UUID().uuidString)")!
        let seen = CLGSeen(defaults: d)
        #expect(!(seen.claim(nil)), "dev build: never")
        #expect(seen.claim(11), "first launch on 11")
        #expect(!(seen.claim(11)), "only once")
        #expect(!(seen.claim(10)), "a downgrade doesn't announce")
        #expect(seen.claim(12))
        #expect(!(CLGSeen(defaults: d).claim(12)), "remembered across launches")
        seen.markSeen(13)   // opened the window on 13 before the toast came up
        #expect(!(seen.claim(13)))
        #expect(seen.lastSeen == 13)
    }

    /// The file bundle.sh copies into Resources (the repo's CHANGELOG.md) exists and parses; and so does the
    /// built app's copy, when a bundle has been built in this tree.
    @Test func testShippedChangelogParses() throws {
        let s = try String(contentsOf: CLGSource.repoFile, encoding: .utf8)
        let r = CLGParser.parse(s)
        #expect(!(r.isEmpty))
        #expect(r.map(\.number) == r.map(\.number).sorted(by: >), "newest first")
        #expect(Set(r.map(\.number)).count == r.count, "release numbers are unique")
        for x in r {
            #expect(!(x.bullets.isEmpty), "Release \(x.number) has bullets")
            #expect(x.commit.count >= 7, "Release \(x.number) names its commit")
            for b in x.bullets { #expect(!(b.plain.contains("**")), "bold markers are parsed: \(b.markdown)") }
        }
        let bundled = CLGSource.repoFile.deletingLastPathComponent().appendingPathComponent("mac/build/Summit.app/Contents/Resources/CHANGELOG.md")
        if let b = try? String(contentsOf: bundled, encoding: .utf8) { #expect(!(CLGParser.parse(b).isEmpty)) }
        let script = try String(contentsOf: CLGSource.repoFile.deletingLastPathComponent().appendingPathComponent("mac/scripts/bundle.sh"), encoding: .utf8)
        #expect(script.contains("CHANGELOG.md \"$APP/Contents/Resources/CHANGELOG.md\""), "bundle.sh copies the notes")
        #expect(script.contains("SummitCommit"), "bundle.sh embeds the commit")
    }
}
