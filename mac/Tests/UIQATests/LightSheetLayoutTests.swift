import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [rows] The Generate sheet at the user's full-screen sizes (1512×982 first, then 1512×945): Feel, Busy, Flash,
/// Colours, every Effects row and the buttons are visible without scrolling, nothing leaves the window, and the sheet
/// keeps its size whatever the sliders say. The "Why is this here?" card fits next to the timeline.
extension UIQA {
@MainActor @Suite(.serialized) struct LightSheetLayoutTests {
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]

    private func host(_ size: CGSize, _ p: LightGenParams, shot: String? = nil) -> (UIHost, [String: CGRect]) {
        LightModel.shared.sheetStart = p
        let app = AppModel(route: Route(.lighting), snapshot: true)
        let h = UIHost(size: size) {
            ZStack { Color.black.opacity(0.5); LightGenerateSheet(ids: ["t1"], windowHeight: size.height).environment(app) }
        }
        h.pump(0.5)
        if let shot { h.savePNG(shot) }
        return (h, h.frames(prefix: "lsheet"))
    }

    @Test(arguments: sizes)
    func mainSectionsFitWithoutScrolling(_ size: CGSize) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            defer { LightModel.shared.sheetStart = nil }
            var p = LightGenParams.fresh()
            p.rows?.moments = "hand"   // the banner too (the tallest the main sections get)
            let (h, f) = host(size, p)
            defer { h.close() }
            let bounds = CGRect(origin: .zero, size: size)
            guard let sheet = f["lsheet"], let scroll = f["lsheet.scroll"], let footer = f["lsheet.footer"] else {
                Issue.record("sheet anchors missing: \(f.keys.sorted())"); return
            }
            #expect(bounds.contains(sheet), "the sheet leaves the window at \(size): \(sheet)")
            #expect(bounds.contains(footer), "the buttons are off screen at \(size)")
            var must = ["lsheet.preview", "lsheet.busy", "lsheet.flash", "lsheet.colours", "lsheet.handBanner"]
            must += LightRow.allCases.map { "lsheet.row.\($0.rawValue)" }
            for id in must {
                guard let r = f[id] else { Issue.record("\(id) missing at \(size)"); continue }
                #expect(r.maxY <= scroll.maxY + 0.5 || id == "lsheet.preview", "\(id) needs scrolling at \(size): \(r) vs \(scroll)")
                #expect(sheet.contains(r.insetBy(dx: 0.5, dy: 0.5)), "\(id) outside the sheet at \(size)")
            }
            let rows = Dictionary(uniqueKeysWithValues: LightRow.allCases.compactMap { r in f["lsheet.row.\(r.rawValue)"].map { (r.rawValue, $0) } })
            #expect(UIGeometry.overlaps(rows).isEmpty, "effects rows overlap: \(UIGeometry.overlaps(rows))")
        }
    }

    @Test(arguments: sizes)
    func sizeStaysPutWhileSlidersMove(_ size: CGSize) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            defer { LightModel.shared.sheetStart = nil }
            var sheets: [CGRect] = []
            for (busy, flash) in [(0.0, 0.0), (0.3, 0.5), (0.6, 0.7), (1.0, 1.0)] {
                var p = LightGenParams.fresh("club")
                p.movement = busy; p.strobe = flash
                let (h, f) = host(size, p)
                if let s = f["lsheet"] { sheets.append(s) }
                h.close()
            }
            #expect(sheets.count == 4)
            for s in sheets.dropFirst() {
                #expect(abs(s.width - sheets[0].width) < 0.5 && abs(s.height - sheets[0].height) < 0.5,
                        "the sheet resized while the sliders moved at \(size): \(sheets)")
            }
        }
    }

    /// [rig] Opening Fine tune, Variation or the moves scrolls inside the sheet: its height never changes while open.
    @Test(arguments: sizes)
    func sizeStaysPutWhileFoldsOpen(_ size: CGSize) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let d = UserDefaults.standard, keys = ["light.sheet.fine", "light.sheet.variation", "light.sheet.moves"]
            let keep = keys.map { d.object(forKey: $0) }
            defer { LightModel.shared.sheetStart = nil; for (k, v) in zip(keys, keep) { if let v { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } } }
            for k in keys { d.set(false, forKey: k) }
            let (h, f) = host(size, LightGenParams.fresh())
            defer { h.close() }
            let first = try #require(f["lsheet"])
            for k in keys {
                d.set(true, forKey: k); h.pump(0.4)
                #expect(h.frame("lsheet") == first, "\(k) resized the sheet: \(first) → \(String(describing: h.frame("lsheet")))")
                if k == "light.sheet.fine", let b = h.frame("lsheet.fineBody"), let s = h.frame("lsheet.scroll") {
                    #expect(b.minY < s.maxY - 20, "Fine tune opened out of sight: \(b) below \(s)")
                }
            }
        }
    }

    @Test func whyCardFits() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let t = LightWhyTarget(title: "Centre out · Drop 1",
                                   what: "Two lights burst from the centre wedges to the edges; every bar opens from its middle, the centre bar first",
                                   why: String(repeating: "the drop move for a centre-out motif; straight four-on-the-floor at 128 BPM. ", count: 4),
                                   from: ["Effects › Sweeps & moves › Centre out (wedges)", "Effects › Along the bars (the bar part)"],
                                   leaveOut: .move("centre_out"), leaveOutName: "Centre out", wedgesOnly: true, at: 64)
            let h = UIHost(size: CGSize(width: 600, height: 600)) { LightWhyCard(target: t).fixedSize().background(Tokens.panel) }
            defer { h.close() }
            h.pump(0.3)
            guard let c = h.frame("lwhy.card") else { Issue.record("no card"); return }
            #expect(c.width <= 330 && c.height <= 380, "the why card is \(c.size): too big for a popover over the timeline")
        }
    }
}
}

/// The sheet's height cap comes from the app window under it, never from the sheet's own window (it is the key window
/// while open; measuring it shrank the sheet 40 pt on every click or slider move).
@MainActor
@Suite struct LightSheetHostWindowTests {
    @Test func capUsesTheWindowUnderTheSheet() async throws {
        let parent = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1512, height: 945), styleMask: [.titled], backing: .buffered, defer: true)
        let sheet = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 660, height: 500), styleMask: [.titled], backing: .buffered, defer: true)
        parent.isReleasedWhenClosed = false
        sheet.isReleasedWhenClosed = false
        parent.alphaValue = 0
        parent.orderBack(nil)
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            parent.beginSheet(sheet) { _ in }
            c.resume()
        }
        try await Task.sleep(for: .milliseconds(100))
        let h = LightGenerateSheet.hostWindowHeight(main: nil, key: sheet)
        #expect(h == parent.frame.height, "sheet resolved to \(String(describing: h)), parent \(parent.frame.height)")
        #expect(LightGenerateSheet.hostWindowHeight(main: parent, key: sheet) == parent.frame.height)
        parent.endSheet(sheet)
        parent.close()
    }
}
