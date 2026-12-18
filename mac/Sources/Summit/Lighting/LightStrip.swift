import AppKit
import PerformEngine
import SummitKit
import SwiftUI

/// A show as the renderer actually plays it (engine `show.strip`): one row per fixture, colour × intensity over
/// time. The timeline's group lanes draw this, so the lanes show what the stage does (chases, pixel patterns,
/// builds, strobes, accents), not the cues' base colours.
struct LightStrip: @unchecked Sendable {
    var fps: Double
    var startS: Double
    var samples: Int
    var fixtures: [UInt32]
    /// Venue group → rows.
    var groups: [(name: String, rows: [Int])]
    var rgb: [UInt8]
    /// Per group: an image `samples` wide, `rows × rowPx` tall.
    var images: [String: CGImage] = [:]
    static let rowPx = 4

    var duration: Double { Double(samples) / fps }

    /// Colour × intensity of `row` at track time `t` (nil outside).
    func color(row: Int, at t: Double) -> (Double, Double, Double)? {
        let k = Int(((t - startS) * fps).rounded(.down))
        guard k >= 0, k < samples, row < fixtures.count else { return nil }
        let o = (row * samples + k) * 3
        return (Double(rgb[o]), Double(rgb[o + 1]), Double(rgb[o + 2]))
    }

    private struct Raw: Decodable {
        var fps: Double; var start_s: Double; var samples: Int; var fixtures: [UInt32]; var groups: [G]; var rgb: String
        struct G: Decodable {
            var name: String; var rows: [Int]
            init(from d: Decoder) throws {
                var c = try d.unkeyedContainer()
                name = try c.decode(String.self); rows = try c.decode([Int].self)
            }
        }
    }

    /// Render a saved show (off the main thread; ~1 s of CPU for a long SoundSwitch show).
    static func load(_ l: Lighting, trackId: String, fps: Double = 20) -> LightStrip? {
        guard let r = try? l.call("show.strip", ["track_id": .string(trackId), "fps": .number(fps)], as: Raw.self),
              let data = Data(base64Encoded: r.rgb) else { return nil }
        var s = LightStrip(fps: r.fps, startS: r.start_s, samples: r.samples, fixtures: r.fixtures,
                           groups: r.groups.map { ($0.name, $0.rows) }, rgb: [UInt8](data))
        guard s.rgb.count == s.samples * s.fixtures.count * 3 else { return nil }
        for g in s.groups { s.images[g.name] = s.image(rows: g.rows) }
        return s
    }

    private func image(rows: [Int]) -> CGImage? {
        let w = samples, h = rows.count * Self.rowPx
        guard w > 0, h > 0 else { return nil }
        var px = [UInt8](repeating: 255, count: w * h * 4)
        for (ri, row) in rows.enumerated() {
            for k in 0..<w {
                let o = (row * samples + k) * 3
                for y in 0..<Self.rowPx {
                    let p = (((ri * Self.rowPx + y) * w) + k) * 4
                    px[p] = rgb[o]; px[p + 1] = rgb[o + 1]; px[p + 2] = rgb[o + 2]
                }
            }
        }
        let cs = CGColorSpaceCreateDeviceRGB()
        guard let prov = CGDataProvider(data: Data(px) as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: cs,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: prov,
                       decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }
}

extension LightModel {
    /// Render a track's saved show for the timeline: on the live engine when lighting is on, else the worker.
    func loadStrip(_ id: String) async -> LightStrip? {
        var usedWorker = false
        let l: Lighting
        if let live = liveLighting {
            l = live
        } else {
            guard let w = try? acquireWorker() else { return nil }
            usedWorker = true
            if !w.lighting.isEnabled { try? w.lighting.enable(venue: nil) }
            l = w.lighting
        }
        let s = await Task.detached(priority: .userInitiated) { LightStrip.load(l, trackId: id) }.value
        if usedWorker { releaseWorker() }
        return s
    }
}
