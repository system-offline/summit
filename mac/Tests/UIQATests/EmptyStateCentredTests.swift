import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swlib] The empty states: symbol, title, text and button all centred, checked in what is drawn (Playlists' title sat
/// far left: its frame was centred, its text wasn't).
extension UIQA {
@MainActor @Suite(.serialized) struct EmptyStateCentredTests {
    /// Per band of drawn rows (a line of text, the symbol, the button): how far its middle is from the middle, in points.
    static func offCentre(_ v: NSView) throws -> [CGFloat] {
        v.layoutSubtreeIfNeeded()
        let rep = try #require(v.bitmapImageRepForCachingDisplay(in: v.bounds))
        v.cacheDisplay(in: v.bounds, to: rep)
        let k = CGFloat(rep.pixelsWide) / v.bounds.width
        var out: [CGFloat] = [], band: (Int, Int)?
        for y in 0..<rep.pixelsHigh {
            var lo = Int.max, hi = -1
            for x in 0..<rep.pixelsWide {
                if let c = rep.colorAt(x: x, y: y), c.alphaComponent > 0.5, max(c.redComponent, c.greenComponent, c.blueComponent) > 0.35 { lo = min(lo, x); hi = max(hi, x) }
            }
            if hi >= 0 { band = band.map { (min($0.0, lo), max($0.1, hi)) } ?? (lo, hi) }
            else if let b = band { out.append((CGFloat(b.0 + b.1) / 2 - CGFloat(rep.pixelsWide) / 2) / k); band = nil }
        }
        return out
    }
    @Test func everyPartIsCentred() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            for size in [NSSize(width: 1030, height: 836), NSSize(width: 520, height: 500)] {
                let r = NSRect(origin: .zero, size: size)
                let pl = PLEmptyView(frame: r)
                pl.set(PLS.noPlaylistsTitle, symbol: "music.note.list", message: PLS.noPlaylistsHow, action: L("newPlaylist")) {}
                let lk = LKEmptyState(frame: r)
                lk.set("No liked songs yet", symbol: "heart", message: "Click the heart next to a song.", actionTitle: "Library") {}
                let sw = NSHostingView(rootView: EmptyState("Nothing here yet", symbol: "tray", message: "Some words about it.", actionTitle: "Do it") {}
                    .frame(width: size.width, height: size.height))
                sw.frame = r
                for (n, v) in [("Playlists", pl), ("Library, Liked, Search, Lighting", lk), ("SwiftUI screens", sw)] as [(String, NSView)] {
                    v.appearance = NSAppearance(named: .darkAqua)
                    let w = NSWindow(contentRect: r, styleMask: .borderless, backing: .buffered, defer: true)
                    w.isReleasedWhenClosed = false
                    w.contentView = v
                    let off = try Self.offCentre(v)
                    print("[empty] \(n) \(Int(size.width)): " + off.map { String(format: "%.1f", $0) }.joined(separator: " "))
                    #expect(off.count >= 4, "\(n): symbol, title, text and button drawn (\(off.count))")
                    #expect(off.allSatisfy { abs($0) < 5 }, "\(n) at \(Int(size.width)): off centre by \(off)")
                }
            }
        }
    }

    /// The real Playlists screen without a playlist, at both full-screen sizes. SUMMIT_EMPTY_SHOTS=<folder>: pictures.
    @Test(arguments: [982.0, 945.0]) func playlistsScreenWithoutPlaylists(_ height: Double) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.playlists), snapshot: true)
            var p = try UIQALibrary.payload(count: 40)
            p.playlists = []
            app.library.apply(p); app.playlists.apply(p)
            let h = UIHost(size: CGSize(width: 1512, height: height)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            let v = try #require(PlaylistRowsDrawnTests.root(h.host)?.detailView?.emptyView)
            #expect(!v.isHiddenOrVeiled)
            let off = try Self.offCentre(v)
            #expect(off.count >= 4 && off.allSatisfy { abs($0) < 5 }, "off centre by \(off)")
            if let dir = ProcessInfo.processInfo.environment["SUMMIT_EMPTY_SHOTS"], let rep = h.host.bitmapImageRepForCachingDisplay(in: h.host.bounds) {
                h.host.cacheDisplay(in: h.host.bounds, to: rep)
                try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("playlists-empty-\(Int(height)).png"))
            }
        }
    }
}
}
