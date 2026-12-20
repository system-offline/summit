import AVFoundation
import VideoToolbox
import AppKit
import CoreVideo
import Foundation
import simd

/// Command-line harness for the show-video renderer: evidence, tests and stills. The app's own trigger is the
/// Producer's job queue (Lighting › Videos); this exists so the renderer can be measured and looked at by itself.
///
///   Summit --video-info <show.json> [--venue name]
///       JSON for shot planning: room bounds, fixtures (position, aim, kind), anchors, sections.
///   Summit --video-render <show.json | demo> <outdir> [--edl edl.json] [--venue name]
///          [--size 1920x1080] [--fps 120] [--format bgra8|rgb10|yuv420_10|yuv422_10] [--samples 6]
///          [--start 30] [--seconds 10] [--clip name]        render a clip → <outdir>/<name>.mov (HEVC, test encode)
///          [--stills 31.2,40,55.5]                         full-resolution PNG stills at these track times
///          [--safe] [--cap 10] [--no-dof] [--haze 1] [--wet 0.6] [--exposure 0] [--tonemap agx|aces] [--grain 0.25]
///          [--edl edl.json | --direct <style> [--cut 30]]   a Director EDL from a file, or directed in process
///          [--from 0]                                      program time the clip starts at (--start is track time, test reel only)
///   Summit --video-check-camera <edl.json> <camera_vectors.json>
///       the camera and show-time evaluators against the Director's reference vectors (EDL.md section 6)
///   Summit --video-check <show.json | demo> [--size 640x360] [--fps 120]
///       determinism: the same frames from two renderers, the second in reverse order, must hash identically;
///       strobe safety: flashes per second in the rendered output, normal and photosensitive-safe.
///
/// Hooked from main.swift with `SVRCLI.runIfRequested()`; does nothing without these flags.
enum SVRCLI {
    static func runIfRequested() {
        let a = CommandLine.arguments
        guard a.contains("--video-render") || a.contains("--video-info") || a.contains("--video-check") || a.contains("--video-check-camera") else { return }
        do {
            if a.contains("--video-check-camera") { try checkCamera(a) }
            else if a.contains("--video-info") { try info(a) }
            else if a.contains("--video-check") { try check(a) }
            else { try render(a) }
        } catch {
            FileHandle.standardError.write("video: \(error)\n".data(using: .utf8)!)
            ProcessExit.leave(1)
        }
        ProcessExit.leave(0)
    }

    private static func value(_ a: [String], _ f: String) -> String? { a.firstIndex(of: f).flatMap { $0 + 1 < a.count ? a[$0 + 1] : nil } }

    private static func source(_ a: [String], _ name: String) throws -> SVRLightSource {
        if name == "demo" { return SVRDemoShow(venue: .builtinMain) }
        return try SVRShow(path: name, venue: value(a, "--venue"))
    }

    private static func settings(_ a: [String], default d: SVRSettings) -> SVRSettings {
        var s = d
        if let p = value(a, "--size")?.lowercased().split(separator: "x").compactMap({ Int($0) }), p.count == 2 { (s.width, s.height) = (p[0], p[1]) }
        if let f = value(a, "--fps").flatMap(Int.init) { s.fps = f }
        if let n = value(a, "--vol").flatMap(Int.init) { s.volumeDownscale = n }
        if let n = value(a, "--steps").flatMap(Int.init) { s.hazeSteps = n }
        if let n = value(a, "--refl-vol").flatMap(Int.init) { s.reflectionHazeDownscale = n }
        if let n = value(a, "--refl-steps").flatMap(Int.init) { s.reflectionHazeSteps = n }
        if let n = value(a, "--refl-stride").flatMap(Int.init) { s.reflectionStride = n }
        if let n = value(a, "--dof-taps").flatMap(Int.init) { s.dofTaps = n }
        if let f = value(a, "--format").flatMap(SVRSettings.PixelFormat.init(rawValue:)) { s.pixelFormat = f }
        if let n = value(a, "--samples").flatMap(Int.init) { s.temporalSamples = n }
        if a.contains("--safe") { s.photosensitiveSafe = true }
        if let c = value(a, "--cap").flatMap(Double.init) { s.strobeCapHz = c }
        if a.contains("--no-dof") { s.depthOfField = false }
        if let h = value(a, "--haze").flatMap(Float.init) { s.haze = h }
        if let h = value(a, "--wet").flatMap(Float.init) { s.wetFloor = h }
        if let h = value(a, "--exposure").flatMap(Float.init) { s.exposure = h }
        if let h = value(a, "--grain").flatMap(Float.init) { s.grain = h }
        if let h = value(a, "--bloom").flatMap(Float.init) { s.bloom = h }
        if let h = value(a, "--flares").flatMap(Float.init) { s.flares = h }
        if let t = value(a, "--tonemap").flatMap(SVRSettings.Tonemap.init(rawValue:)) { s.tonemap = t }
        return s
    }

    static func footprintMB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
        return kr == KERN_SUCCESS ? Double(info.phys_footprint) / 1_048_576 : 0
    }

    // MARK: info

    static func info(_ a: [String]) throws {
        guard let i = a.firstIndex(of: "--video-info"), i + 1 < a.count else { print("--video-info <show.json>"); ProcessExit.leave(2) }
        let src = try source(a, a[i + 1])
        let v = src.venue
        var fixtures: [[String: Any]] = []
        for f in v.fixtures {
            let aim = VizScene.defaultAim(f)
            fixtures.append(["id": f.id, "name": f.name, "kind": f.kind, "cells": f.cellCount, "pos": [f.pos.x, f.pos.y, f.pos.z],
                             "aim": [aim.x, aim.y, aim.z], "beam_angle": f.beam_angle ?? 0])
        }
        var doc: [String: Any] = [
            "title": src.title, "duration": src.duration, "bpm": src.bpm, "venue": v.name,
            "units": "metres; x right (from the audience), y up, z towards the audience",
            "room": ["x": [-VizScene.roomHalfWidth, VizScene.roomHalfWidth], "y": [0, VizScene.ceiling], "z": [VizScene.backWall, VizScene.frontEdge]],
            "anchors": ["booth": [0, 1.1, -1.05], "truss_centre": [0, 4.0, 0.9], "truss_left": [-6.2, 4.0, 0.9], "truss_right": [6.2, 4.0, 0.9],
                        "speaker_left": [-6.4, 1.2, -1.6], "speaker_right": [6.4, 1.2, -1.6], "rig_centre": [0, 1.2, 1.5], "foh": [0, 1.7, 13]],
            "fixtures": fixtures,
        ]
        if let s = src as? SVRShow {
            doc["sections"] = s.info.sections.map { ["kind": $0.kind, "label": $0.label, "start": $0.start_ms / 1000, "end": $0.end_ms / 1000, "energy": $0.energy, "why": $0.why] as [String: Any] }
            doc["beat_offset"] = s.info.beat_offset_ms / 1000
            doc["beats_per_bar"] = s.info.beats_per_bar
        }
        let d = try JSONSerialization.data(withJSONObject: doc, options: [.prettyPrinted, .sortedKeys])
        print(String(data: d, encoding: .utf8)!)
    }

    // MARK: render

    static func png(_ pb: CVPixelBuffer, to path: String) {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb), stride = CVPixelBufferGetBytesPerRow(pb)
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
        let data = Data(bytes: base, count: stride * h)
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let provider = CGDataProvider(data: data as CFData),
              let cg = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: stride, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                               bitmapInfo: info, provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent),
              let out = NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:]) else { return }
        try? out.write(to: URL(fileURLWithPath: path))
    }

    static func render(_ a: [String]) throws {
        guard let i = a.firstIndex(of: "--video-render"), i + 2 < a.count else { print("--video-render <show.json|demo> <outdir>"); ProcessExit.leave(2) }
        let src = try source(a, a[i + 1])
        let dir = a[i + 2]
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let s = settings(a, default: .preset(.p1080, fps: 120))
        let start = value(a, "--start").flatMap(Double.init) ?? 0
        let secondsArg = value(a, "--seconds").flatMap(Double.init) ?? 10
        var edl: SVREDL
        if let f = value(a, "--edl") { edl = try SVREDL.load(path: f) }
        else if let style = value(a, "--direct"), a[i + 1] != "demo" {
            // the Director, in process: --direct festival|club|architectural|hype [--cut 30]
            let json = try SVRShow.direct(showPath: a[i + 1], venue: value(a, "--venue"), style: style, highlightSeconds: value(a, "--cut").flatMap(Double.init))
            try? json.write(to: URL(fileURLWithPath: (dir as NSString).appendingPathComponent("edl.json")))
            edl = try SVREDL.decode(json)
        } else { edl = SVREDL.testReel(duration: max(secondsArg, 1), bpm: src.bpm, start: start) }
        let seconds = value(a, "--seconds").flatMap(Double.init) ?? (value(a, "--edl") != nil || value(a, "--direct") != nil ? edl.duration - (value(a, "--from").flatMap(Double.init) ?? 0) : secondsArg)
        let from = value(a, "--from").flatMap(Double.init) ?? 0
        print("\(src.title): \(String(format: "%.1f", src.duration)) s, \(String(format: "%.1f", src.bpm)) BPM, venue \(src.venue.name) (\(src.venue.fixtures.count) fixtures); EDL \(edl.shots.count) shots")

        if let list = value(a, "--profile") {
            // per-pass GPU time on chosen frames: each pass in its own command buffer, 3 timed repeats after a warm-up
            var ps = s
            ps.pixelFormat = .yuv420_10
            let r = try SVRRenderer(source: src, edl: edl, settings: ps)
            print("profile \(ps.width)x\(ps.height) @ \(ps.fps) fps, \(ps.temporalSamples) sub-frames; ms per output frame")
            var names: [String] = []
            var rows: [(Double, String, [String: Double], Double)] = []
            for t in list.split(separator: ",").compactMap({ Double($0) }) {
                let idx = Int((t * Double(ps.fps)).rounded())
                r.profiling = false
                _ = try r.renderFrame(index: idx)
                let w0 = CACurrentMediaTime()
                for k in 0..<3 { _ = try r.renderFrame(index: idx + k) }
                let wall = (CACurrentMediaTime() - w0) / 3 * 1000
                r.profiling = true
                r.resetProfile()
                for k in 0..<3 { _ = try r.renderFrame(index: idx + k) }
                let m = r.passSeconds.mapValues { $0 / 3 * 1000 }
                for k in m.keys where !names.contains(k) { names.append(k) }
                if !names.contains("lights (count)") { names.append("lights (count)") }
                rows.append((t, edl.shots[edl.shotIndex(atMs: t * 1000)].name, m.merging(["lights (count)": Double(r.lastLightCount)]) { a, _ in a }, wall))
            }
            let order = ["refl.geometry", "refl.volume", "refl.combine+mips", "geometry", "volume", "combine", "dof", "flares", "bloom", "composite", "output"]
            names.sort { (order.firstIndex(of: $0) ?? 99) < (order.firstIndex(of: $1) ?? 99) }
            print("pass".padding(toLength: 20, withPad: " ", startingAt: 0) + rows.map { String(format: "%9.1fs", $0.0) }.joined())
            print("".padding(toLength: 20, withPad: " ", startingAt: 0) + rows.map { String($0.1.prefix(9)).padding(toLength: 10, withPad: " ", startingAt: 0) }.joined())
            for n in names { print(n.padding(toLength: 20, withPad: " ", startingAt: 0) + rows.map { String(format: "%10.1f", $0.2[n] ?? 0) }.joined()) }
            print("sum of passes".padding(toLength: 20, withPad: " ", startingAt: 0) + rows.map { String(format: "%10.1f", $0.2.filter { $0.key != "lights (count)" }.values.reduce(0, +)) }.joined())
            print("wall, unprofiled".padding(toLength: 20, withPad: " ", startingAt: 0) + rows.map { String(format: "%10.1f", $0.3) }.joined())
            return
        }
        if let list = value(a, "--stills") {
            var ss = s
            ss.pixelFormat = .bgra8
            let t0 = CACurrentMediaTime()
            let r = try SVRRenderer(source: src, edl: edl, settings: ss)
            print(String(format: "setup %.2f s (strobe scan: peak %.1f flashes/s in the show, %.1f s re-timed to the %.1f Hz cap)", CACurrentMediaTime() - t0,
                         r.strobeGuard.peakRateHz, r.strobeGuard.limitedSeconds, ss.effectiveStrobeCap))
            for t in list.split(separator: ",").compactMap({ Double($0) }) {
                let pb = try r.renderFrame(at: t)
                let shot = edl.shots[edl.shotIndex(atMs: t * 1000)]
                let path = (dir as NSString).appendingPathComponent(String(format: "still-%07.2f-%@.png", t, shot.name.isEmpty ? "\(shot.id)" : shot.name))
                png(pb, to: path)
                print("wrote \(path)  \(SVRRenderer.frameHash(pb).prefix(16))")
            }
            r.releaseResources()
        }

        if let name = value(a, "--clip") {
            let r = try SVRRenderer(source: src, edl: edl, settings: s)
            let url = URL(fileURLWithPath: (dir as NSString).appendingPathComponent(name.hasSuffix(".mov") ? name : name + ".mov"))
            try? FileManager.default.removeItem(at: url)
            // Test encode only (the Producer owns the real pipeline): HEVC through AVAssetWriter, no audio.
            let writer = try AVAssetWriter(outputURL: url, fileType: .mov)
            let ten = s.pixelFormat.bits == 10
            let bitrate = Double(s.width * s.height) * (s.fps >= 100 ? 9.0 : 6.5)
            let input = AVAssetWriterInput(mediaType: .video, outputSettings: [
                AVVideoCodecKey: AVVideoCodecType.hevc, AVVideoWidthKey: s.width, AVVideoHeightKey: s.height,
                AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: bitrate, AVVideoExpectedSourceFrameRateKey: s.fps,
                                                  AVVideoProfileLevelKey: (ten ? kVTProfileLevel_HEVC_Main10_AutoLevel : kVTProfileLevel_HEVC_Main_AutoLevel) as String,
                                                  AVVideoMaxKeyFrameIntervalKey: s.fps * 2] as [String: Any],
                AVVideoColorPropertiesKey: [AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2, AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                                            AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2],
            ])
            input.expectsMediaDataInRealTime = false
            let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: nil)
            writer.add(input)
            guard writer.startWriting() else { throw SVRError.buffer("writer: \(writer.error?.localizedDescription ?? "?")") }
            writer.startSession(atSourceTime: .zero)
            let f0 = Int((from * Double(s.fps)).rounded()), n = min(Int((seconds * Double(s.fps)).rounded()), r.frameCount - f0)
            let t0 = CACurrentMediaTime()
            var peak = footprintMB()
            for f in r.frames(in: f0..<(f0 + n)) {
                while !input.isReadyForMoreMediaData { usleep(500) }
                let k = f.index - f0
                adaptor.append(f.pixelBuffer, withPresentationTime: CMTime(value: CMTimeValue(k) * 100, timescale: Int32(s.fps) * 100))
                if k % 60 == 0 { peak = max(peak, footprintMB()) }
                if k % 240 == 239 { print(String(format: "  %d / %d frames, %.1f frames/s", k + 1, n, Double(k + 1) / (CACurrentMediaTime() - t0))) }
            }
            if let e = r.lastError { throw e }
            input.markAsFinished()
            let sem = DispatchSemaphore(value: 0)
            writer.finishWriting { sem.signal() }
            sem.wait()
            let wall = CACurrentMediaTime() - t0
            let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
            let st = r.stats
            print(String(format: "clip %@: %d frames %dx%d @ %d fps %@, %d sub-frames", url.path, n, s.width, s.height, s.fps, s.pixelFormat.rawValue, s.temporalSamples))
            print(String(format: "  render %.1f frames/s (%.1f ms/frame, %.1f of it CPU; GPU busy %.1f ms/frame); with encode %.1f frames/s; %.2fx real time",
                         st.framesPerSecond, 1000 / max(st.framesPerSecond, 0.001), st.cpuSeconds / Double(max(st.frames, 1)) * 1000, st.gpuSeconds / Double(max(st.frames, 1)) * 1000, Double(n) / wall, Double(n) / wall / Double(s.fps)))
            print(String(format: "  memory: process footprint peak %.0f MB, GPU allocations %.0f MB", peak, Double(max(st.peakGPUBytes, r.gpuBytes)) / 1_048_576))
            print(String(format: "  file %.1f MB (%.0f MB per minute)", Double(size) / 1_048_576, Double(size) / 1_048_576 * 60 / seconds))
            r.releaseResources()
            print(String(format: "  after release: GPU allocations %.0f MB", Double(r.gpuBytes) / 1_048_576))
        }
    }

    // MARK: checks

    static func checkCamera(_ a: [String]) throws {
        guard let i = a.firstIndex(of: "--video-check-camera"), i + 2 < a.count else { print("--video-check-camera <edl.json> <camera_vectors.json>"); ProcessExit.leave(2) }
        let edl = try SVREDL.load(path: a[i + 1])
        guard let rows = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: a[i + 2]))) as? [[String: Any]] else { throw SVRError.edl("vectors") }
        var worst = 0.0, n = 0
        for r in rows {
            guard let id = (r["shot"] as? NSNumber)?.intValue, let si = edl.shots.firstIndex(where: { $0.id == id }), let t = (r["t_ms"] as? NSNumber)?.doubleValue else { continue }
            let c = edl.camera(shot: si, atMs: t)
            func v(_ k: String) -> [Double] { (r[k] as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } ?? [] }
            func d(_ k: String) -> Double { (r[k] as? NSNumber)?.doubleValue ?? .nan }
            let p = v("pos"), l = v("look_at")
            var e = 0.0
            for k in 0..<3 { e = max(e, abs(c.pos[k] - p[k]), abs(c.lookAt[k] - l[k])) }
            e = max(e, abs(c.focal - d("focal_mm")), abs(c.aperture - d("aperture")), abs(c.focus - d("focus_m")), abs(c.roll - d("roll_deg")),
                    abs(edl.showMs(shot: si, atMs: t) - d("show_ms")))
            worst = max(worst, e); n += 1
        }
        let ok = n > 0 && worst < 1e-6
        print(String(format: "camera port: %d reference rows, %d shots, worst error %.3g (limit 1e-6): %@", n, edl.shots.count, worst, ok ? "PASS" : "FAIL"))
        if !ok { ProcessExit.leave(1) }
    }

    static func meanLuma(_ pb: CVPixelBuffer) -> Double {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb), stride = CVPixelBufferGetBytesPerRow(pb)
        guard let base = CVPixelBufferGetBaseAddress(pb)?.assumingMemoryBound(to: UInt8.self) else { return 0 }
        var sum = 0.0
        for y in Swift.stride(from: 0, to: h, by: 2) {
            let row = base + y * stride
            for x in Swift.stride(from: 0, to: w, by: 2) {
                // relative luminance of the displayed (sRGB) pixel
                func lin(_ v: UInt8) -> Double { let c = Double(v) / 255; return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
                sum += 0.0722 * lin(row[x * 4]) + 0.7152 * lin(row[x * 4 + 1]) + 0.2126 * lin(row[x * 4 + 2])
            }
        }
        return sum / Double((w / 2) * (h / 2))
    }

    /// Flashes per second in a luminance series (WCAG's general flash: a pair of opposing changes of ≥ 10 % of the
    /// maximum relative luminance, where the darker image is below 0.8), worst one-second window.
    static func flashRate(_ luma: [Double], fps: Int) -> Double {
        var transitions = [Int]()
        var ext = luma.first ?? 0, dir = 0
        for (k, v) in luma.enumerated() {
            if dir >= 0 {
                if v > ext { ext = v } else if ext - v >= 0.1, v < 0.8 { transitions.append(k); dir = -1; ext = v }
            }
            if dir <= 0 {
                if v < ext { ext = v } else if v - ext >= 0.1, ext < 0.8 { transitions.append(k); dir = 1; ext = v }
            }
        }
        var worst = 0
        var lo = 0
        for hi in transitions.indices {
            while transitions[hi] - transitions[lo] >= fps { lo += 1 }
            worst = max(worst, hi - lo + 1)
        }
        return Double(worst) / 2
    }

    static func check(_ a: [String]) throws {
        guard let i = a.firstIndex(of: "--video-check"), i + 1 < a.count else { print("--video-check <show.json|demo>"); ProcessExit.leave(2) }
        let src = try source(a, a[i + 1])
        var s = settings(a, default: .preset(.p720, fps: 120))
        if value(a, "--size") == nil { (s.width, s.height) = (640, 360) }
        let start = value(a, "--start").flatMap(Double.init) ?? 0
        let secondsArg = value(a, "--seconds").flatMap(Double.init) ?? 8
        let edl = try value(a, "--edl").map { try SVREDL.load(path: $0) } ?? SVREDL.testReel(duration: secondsArg, bpm: src.bpm, start: start)
        let seconds = min(secondsArg, edl.duration)
        var ok = true
        // 1. determinism, every output format
        let f0 = 0
        let picks = [0, 1, 7, s.fps / 2, s.fps, s.fps * 2 + 3, Int(seconds * Double(s.fps)) - 1].map { f0 + $0 }
        for fmt in SVRSettings.PixelFormat.allCases {
            var sf = s
            sf.pixelFormat = fmt
            let r1 = try SVRRenderer(source: src, edl: edl, settings: sf)
            let h1 = try picks.map { SVRRenderer.frameHash(try r1.renderFrame(index: $0)) }
            r1.releaseResources()
            let r2 = try SVRRenderer(source: src, edl: edl, settings: sf)
            let h2 = try picks.reversed().map { SVRRenderer.frameHash(try r2.renderFrame(index: $0)) }.reversed()
            let same = h1 == Array(h2)
            let distinct = Set(h1).count
            ok = ok && same
            print("determinism \(fmt.rawValue): \(same ? "PASS" : "FAIL") (\(picks.count) frames, two renderers, forward vs reverse order; \(distinct) distinct hashes; first \(h1[0].prefix(16)))")
        }
        // 2. flash rate of the output
        for safe in [false, true] {
            var sf = s
            sf.pixelFormat = .bgra8
            sf.photosensitiveSafe = safe
            sf.grain = 0
            let r = try SVRRenderer(source: src, edl: edl, settings: sf)
            var luma: [Double] = []
            for f in r.frames(in: f0..<(f0 + Int(seconds * Double(s.fps)))) { luma.append(meanLuma(f.pixelBuffer)) }
            let rate = flashRate(luma, fps: s.fps)
            if let f = value(a, "--luma-out") { try? luma.map { String(format: "%.4f", $0) }.joined(separator: "\n").write(toFile: f + (safe ? ".safe" : ".normal"), atomically: true, encoding: .utf8) }
            let limit = safe ? 3.0 : sf.strobeCapHz
            let pass = rate <= limit + 0.5
            ok = ok && pass
            print(String(format: "flash rate %@: %.1f per second worst window (limit %.1f; show itself peaks at %.1f): %@",
                         safe ? "photosensitive-safe" : "normal", rate, limit, r.strobeGuard.peakRateHz, pass ? "PASS" : "FAIL"))
        }
        print(ok ? "ALL PASS" : "FAILED")
        if !ok { ProcessExit.leave(1) }
    }
}
