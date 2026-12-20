import AppKit
import SwiftUI
import Testing
@testable import Summit

/// [uilint] The lint must catch what it claims to: a small window with one known fault per invariant (and a clean
/// twin with none). If a SwiftUI / AppKit change makes the lint blind (no accessibility tree, text layers renamed…),
/// this fails instead of the matrix passing quietly.
extension UIQA {
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["SUMMIT_UILINT"] == "1",
                                        "UI lint runs in a process of its own: scripts/uiqa.sh"))
struct UILintSelfTests {

    struct Faulty: View {
        let broken: Bool
        var body: some View {
            HStack(spacing: 0) {
                VStack(alignment: .leading) { Text("Sidebar item"); Spacer() }
                    .padding(8).frame(width: 200).frame(maxHeight: .infinity).background(Color.gray.opacity(0.2))
                    .uiAnchor("sidebar")
                ZStack(alignment: .topLeading) {
                    Color.black
                    // crosses-region: a strip drawn from the main column over the sidebar.
                    Color.red.frame(width: 300, height: 20).offset(x: broken ? -60 : 20, y: 20)
                    // controls-overlap: two buttons on top of each other.
                    Button("Alpha") {}.offset(x: 20, y: 60)
                    Button("Beta") {}.offset(x: broken ? 50 : 160, y: 64)
                    // truncated: a number that doesn't fit its frame.
                    Text("12345678").lineLimit(1).frame(width: broken ? 30 : 80, alignment: .leading).offset(x: 20, y: 110)
                    // wrapped: a short status label on two lines.
                    Text("44 fps").frame(width: broken ? 20 : 60, alignment: .leading).offset(x: 20, y: 150)
                    // text-overlap: two labels in the same place.
                    Text("Left label").offset(x: 20, y: 200)
                    Text("Right label").offset(x: broken ? 40 : 140, y: 200)
                    // clipped: chips cut by a clip that isn't a scroll view.
                    HStack(spacing: 6) { ForEach(["Chip one", "Chip two", "Chip three"], id: \.self) { Text($0) } }
                        .fixedSize().frame(width: broken ? 110 : 220, alignment: .leading).clipped().offset(x: 20, y: 240)
                    // off-window: past the window's right edge.
                    Color.blue.frame(width: 60, height: 20).offset(x: broken ? 580 : 500, y: 280)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .uiAnchor("shell.main")
            }
        }
    }

    @Test func catchesEveryFaultAndPassesTheCleanTwin() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            for broken in [true, false] {
                let h = UIHost(size: CGSize(width: 800, height: 400)) { Faulty(broken: broken) }
                h.pump(0.3)
                let v = UILint.check(host: h, screen: "SelfTest", state: broken ? "broken" : "clean")
                let all = v.map(\.description).joined(separator: "\n")
                if broken {
                    func has(_ k: UILint.Violation.Kind, _ text: String) -> Bool {
                        v.contains { $0.kind == k && ($0.a + " " + ($0.b ?? "")).contains(text) }
                    }
                    #expect(v.contains { $0.kind == .crossesRegion && $0.b == "sidebar" }, "no crosses-region:\n\(all)")
                    #expect(has(.controlsOverlap, "Alpha") && has(.controlsOverlap, "Beta"), "no controls-overlap:\n\(all)")
                    #expect(has(.truncated, "12345678"), "no truncated:\n\(all)")
                    #expect(has(.wrapped, "44 fps"), "no wrapped:\n\(all)")
                    #expect(has(.textOverlap, "Left label"), "no text-overlap:\n\(all)")
                    #expect(has(.clipped, "Chip"), "no clipped:\n\(all)")
                    #expect(v.contains { $0.kind == .offWindow }, "no off-window:\n\(all)")
                } else {
                    #expect(v.isEmpty, "clean twin has violations:\n\(all)")
                }
                h.close()
            }
        }
    }

    /// AppKit labels: a number in a table-like cell narrower than its string ("…" in a # column).
    @Test func catchesATruncatedAppKitLabel() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let h = UIHost(size: CGSize(width: 400, height: 200)) { Color.black }
            let f = NSTextField(labelWithString: "128")
            f.font = .systemFont(ofSize: 13)
            f.lineBreakMode = .byTruncatingTail
            f.frame = NSRect(x: 20, y: 100, width: 14, height: 18)
            h.host.addSubview(f)
            h.pump(0.2)
            let v = UILint.check(host: h, screen: "SelfTest", state: "appkit")
            #expect(v.contains { $0.kind == .truncated && $0.a.contains("128") }, "\(v.map(\.description))")
            f.removeFromSuperview()
            h.close()
        }
    }
}
}
