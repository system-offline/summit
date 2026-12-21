import AppKit
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// [perfwave] Before / after of the mixer knobs (SummitUI `Knob` vs the frame-loop `PerformKnob`): the same values
/// side by side, normal and hovered, plus the Perform mixer at 1512×982 with 4 decks. `PERFWAVE_SHOTS=<dir>` only.
extension UIQA {
@MainActor @Suite(.serialized) struct KnobShots {
    static func render(_ v: NSView, _ path: String, scale: CGFloat = 2) {
        guard let layer = v.layer else { return }
        let w = Int(v.bounds.width * scale), h = Int(v.bounds.height * scale)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
        ctx.scaleBy(x: scale, y: scale)
        if !v.isFlipped { } else { ctx.translateBy(x: 0, y: v.bounds.height); ctx.scaleBy(x: 1, y: -1) }
        layer.render(in: ctx)
        guard let img = ctx.makeImage() else { return }
        let rep = NSBitmapImageRep(cgImage: img)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }

    @Test func knobsBeforeAfter() async throws {
        guard let dir = ProcessInfo.processInfo.environment["PERFWAVE_SHOTS"] else { return }
        try await SharedStateGate.run {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        UIQAEnv.setUp()
        let values: [(String, Double, Color, (Double) -> String)] = [
            (PerfS.hi, 0.5, performDeckColor(0), PerfS.eqDB), (PerfS.mid, 0.82, performDeckColor(1), PerfS.eqDB),
            (PerfS.low, 0.12, performDeckColor(2), PerfS.eqDB), (PerfS.filter, 0.31, Tokens.violet, { PerfS.filterText($0, off: PerfS.filterOff) }),
            (PerfS.filter, 0.88, Tokens.violet, { PerfS.filterText($0, off: PerfS.filterOff) }), (PerfS.hi, 0.0, performDeckColor(3), PerfS.eqDB)]
        for size in [CGFloat(30), 22] {
            let h = UIHost(size: CGSize(width: 520, height: 150)) {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(spacing: 2) {
                        ForEach(values.indices, id: \.self) { i in
                            let v = values[i]
                            Knob(v.0, value: .constant(v.1), defaultValue: 0.5, size: size, color: v.2, format: v.3)
                        }
                        Text("before").font(.caption).foregroundStyle(.gray)
                    }
                    HStack(spacing: 2) {
                        ForEach(values.indices, id: \.self) { i in
                            let v = values[i]
                            PerformKnob(label: v.0, get: { v.1 }, set: { _ in }, defaultValue: 0.5, size: size, color: v.2, format: v.3)
                        }
                        Text("after").font(.caption).foregroundStyle(.gray)
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(Color(hex: PerformColors.bg))
            }
            defer { h.close() }
            h.pump(0.6)
            Self.render(h.host, "\(dir)/knobs-\(Int(size)).png")
        }
        // The mixer in the app: 4 decks, non-default EQ / filter.
        let m = PerformModel.shared
        m.deckCount = 4
        try await PerformLayoutTests.load(4)
        for d in 0..<4 {
            m.send(.eq(deck: d, band: .high, value: [0.5, 0.7, 0.2, 0.95][d]))
            m.send(.eq(deck: d, band: .low, value: [0.1, 0.5, 0.65, 0.4][d]))
            m.send(.filter(deck: d, value: [0.5, 0.3, 0.75, 0.1][d]))
        }
        for legacy in [true, false] {
            PerformKnob.legacy = legacy
            defer { PerformKnob.legacy = false }
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            m.wake()
            h.pump(1.5)
            Self.render(h.host, "\(dir)/perform-1512x982-\(legacy ? "before" : "after").png")
            h.close()
        }
        }
    }
}
}
