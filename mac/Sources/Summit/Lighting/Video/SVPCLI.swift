import AVFoundation
import Foundation
import SummitUI

/// Command-line harness for the show-video pipeline (evidence and tests; the app's trigger is Lighting › Videos).
///
///   Summit --video-make <show.json> <videos dir> --audio <file> [--quality p1080_60|p1080_120|p2160_60]
///          [--style showcase|minimal] [--length full|s60|s30] [--seconds 10] [--titles] [--title T] [--artist A]
///          [--stop-after 2]      stop (as a quit would) after this many chunks; run again to resume
///       runs one job through the same worker the app uses, in that folder (SUMMIT_VIDEOS_DIR), and prints the film
///   Summit --video-probe <film.mp4> [--source <audio file>]
///       AVFoundation checks: duration, frames, fps, codec, profile and bit depth, audio, sync against the source
///       (cross-correlation at several points) and cut points against the beat grid (sidecar EDL)
enum SVPCLI {
    static func runIfRequested() {
        let a = CommandLine.arguments
        guard a.contains("--video-make") || a.contains("--video-probe") else { return }
        SummitFonts.register()
        do {
            if a.contains("--video-make") { try make(a) } else { let ok = try probe(a); ProcessExit.leave(ok ? 0 : 1) }
        } catch {
            FileHandle.standardError.write("video: \(error)\n".data(using: .utf8)!)
            ProcessExit.leave(1)
        }
        ProcessExit.leave(0)
    }

    private static func value(_ a: [String], _ f: String) -> String? { a.firstIndex(of: f).flatMap { $0 + 1 < a.count ? a[$0 + 1] : nil } }

    static func make(_ a: [String]) throws {
        guard let i = a.firstIndex(of: "--video-make"), i + 2 < a.count else { print("--video-make <show.json> <dir> --audio <file>"); ProcessExit.leave(2) }
        setenv("SUMMIT_VIDEOS_DIR", a[i + 2], 1)
        try SVPStorage.ensure()
        var spec = SVPJobSpec(trackID: (a[i + 1] as NSString).lastPathComponent.replacingOccurrences(of: ".json", with: ""),
                              title: value(a, "--title") ?? "", artist: value(a, "--artist") ?? "", showPath: a[i + 1],
                              audioPath: value(a, "--audio"))
        if let q = value(a, "--quality").flatMap(SVPQuality.init(rawValue:)) { spec.quality = q }
        if let s = value(a, "--style").flatMap(SVPStyle.init(rawValue:)) { spec.style = s }
        if let l = value(a, "--length").flatMap(SVPLength.init(rawValue:)) { spec.length = l }
        spec.limitSeconds = value(a, "--seconds").flatMap(Double.init)
        spec.titles = a.contains("--titles")
        spec.edlPath = value(a, "--edl")
        let stopAfter = value(a, "--stop-after").flatMap(Int.init)
        // Resume an unfinished job for the same show if there is one (crash / quit recovery), else a new one.
        var r = SVPStorage.loadJobs().first { $0.spec.showPath == spec.showPath && $0.state == .queued }
            ?? SVPJobRecord(id: SVPQueue.newID(), spec: spec, created: Date())
        let resumed = r.totalFrames != nil
        print(resumed ? "resuming \(r.id): \(r.doneChunks.count) of \(r.chunkCount) chunks done" : "new job \(r.id)")
        try SVPStorage.save(r)
        let t0 = CACurrentMediaTime()
        r.apply(.start(hasEDL: resumed))
        if r.state == .directing {
            try SVPWorker.direct(&r)
            r.apply(.directed)
            try SVPStorage.save(r)
            print(String(format: "directed in %.2f s: %d shots, %.2f s, %d frames in %d chunks, %d overlays",
                         CACurrentMediaTime() - t0, r.shots ?? 0, r.programSeconds ?? 0, r.totalFrames ?? 0, r.chunkCount, r.overlays.count))
        }
        let control = SVPControl()
        var chunks = 0
        var lastPrint = 0.0
        let total = r.totalFrames ?? 0
        do {
            try SVPWorker.render(&r, control: control, checkpoint: { rec in
                try? SVPStorage.save(rec)
                chunks += 1
                if let s = stopAfter, chunks >= s { control.stop = .interrupt }
            }, progress: { done, fps in
                let now = CACurrentMediaTime()
                if now - lastPrint > 5 { lastPrint = now; print(String(format: "  %d / %d frames, %.1f frames/s", done, total, fps)) }
            })
        } catch SVPError.stopped(let s) {
            r.apply(.interrupt)
            try SVPStorage.save(r)
            print("stopped (\(s)) with \(r.doneChunks.count) of \(r.chunkCount) chunks done; run again to resume")
            return
        }
        r.apply(.rendered)
        let tr = CACurrentMediaTime()
        let side = try SVPWorker.finish(r, control: control)
        r.apply(.finished)
        SVPStorage.removeJob(r.id)
        print(String(format: "render %.1f s (%.2f frames/s over %d frames), mux + poster %.1f s", r.renderSeconds,
                     Double(r.renderedFrames) / max(r.renderSeconds, 0.001), r.renderedFrames, CACurrentMediaTime() - tr))
        print("film \(SVPStorage.root.appendingPathComponent(side.file).path)")
        print(String(format: "  %.2f s, %.1f MB (%.0f MB per minute)", side.durationSeconds, Double(side.bytes) / 1e6,
                     Double(side.bytes) / 1e6 * 60 / max(side.durationSeconds, 0.001)))
    }

    // MARK: probe

    struct Probe {
        var duration = 0.0, videoDuration = 0.0, audioDuration = 0.0
        var frames = 0
        var fps = 0.0
        var codec = ""
        var profileIDC = 0
        var bitDepthLuma = 0, bitDepthChroma = 0
        var width = 0, height = 0
        var audioCodec = ""
        var audioChannels = 0, audioRate = 0.0
        var videoBitrate = 0.0
        /// Measured audio offset (ms) against the source at several program times: + = output late.
        var syncLagsMs: [Double] = []
        var syncCorr: [Double] = []
        /// Worst distance from a shot cut to the nearest beat, ms (track time).
        var worstCutToBeatMs: Double?
        var cuts = 0
    }

    static func fourCC(_ v: FourCharCode) -> String {
        String(bytes: [UInt8(v >> 24 & 255), UInt8(v >> 16 & 255), UInt8(v >> 8 & 255), UInt8(v & 255)], encoding: .ascii)?.trimmingCharacters(in: .whitespaces) ?? "?"
    }

    static func measure(film url: URL, source: String?, edl: [String: Any]?) throws -> Probe {
        var p = Probe()
        let asset = AVURLAsset(url: url)
        p.duration = asset.duration.seconds
        guard let v = asset.tracks(withMediaType: .video).first, let fd = v.formatDescriptions.first else { throw SVPError.failed("no video track") }
        let desc = fd as! CMFormatDescription
        p.codec = fourCC(CMFormatDescriptionGetMediaSubType(desc))
        let dims = CMVideoFormatDescriptionGetDimensions(desc)
        p.width = Int(dims.width); p.height = Int(dims.height)
        p.videoDuration = v.timeRange.duration.seconds
        p.videoBitrate = Double(v.estimatedDataRate)
        if let atoms = CMFormatDescriptionGetExtension(desc, extensionKey: kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms) as? [String: Any],
           let hvcC = atoms["hvcC"] as? Data, hvcC.count > 18 {
            let b = [UInt8](hvcC)
            p.profileIDC = Int(b[1] & 0x1F)
            p.bitDepthLuma = Int(b[17] & 0x07) + 8
            p.bitDepthChroma = Int(b[18] & 0x07) + 8
        }
        // count the frames
        let rd = try AVAssetReader(asset: asset)
        let o = AVAssetReaderTrackOutput(track: v, outputSettings: nil)
        rd.add(o)
        rd.startReading()
        while let sb = o.copyNextSampleBuffer() { p.frames += CMSampleBufferGetNumSamples(sb) }
        p.fps = p.videoDuration > 0 ? Double(p.frames) / p.videoDuration : 0
        if let at = asset.tracks(withMediaType: .audio).first, let afd = at.formatDescriptions.first {
            let ad = afd as! CMAudioFormatDescription
            p.audioCodec = fourCC(CMFormatDescriptionGetMediaSubType(ad))
            if let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(ad)?.pointee {
                p.audioChannels = Int(asbd.mChannelsPerFrame); p.audioRate = asbd.mSampleRate
            }
            p.audioDuration = at.timeRange.duration.seconds
            if let source { try sync(&p, film: asset, source: source, edl: edl) }
        }
        if let edl { cutsVsBeats(&p, edl) }
        return p
    }

    /// Mono 48 kHz samples of an asset's audio over [t0, t0 + len) seconds.
    static func samples(_ asset: AVAsset, from t0: Double, seconds len: Double) throws -> [Float] {
        guard let t = asset.tracks(withMediaType: .audio).first else { return [] }
        let rd = try AVAssetReader(asset: asset)
        rd.timeRange = CMTimeRange(start: CMTime(seconds: max(0, t0), preferredTimescale: 48000), duration: CMTime(seconds: len, preferredTimescale: 48000))
        let o = AVAssetReaderTrackOutput(track: t, outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 1,
                                                                      AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false])
        rd.add(o)
        rd.startReading()
        var out: [Float] = []
        var first: Double?
        while let sb = o.copyNextSampleBuffer() {
            if first == nil { first = CMSampleBufferGetPresentationTimeStamp(sb).seconds }
            guard let bb = CMSampleBufferGetDataBuffer(sb) else { continue }
            var len = 0
            var ptr: UnsafeMutablePointer<Int8>?
            CMBlockBufferGetDataPointer(bb, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
            if let ptr { ptr.withMemoryRebound(to: Float.self, capacity: len / 4) { out.append(contentsOf: UnsafeBufferPointer(start: $0, count: len / 4)) } }
        }
        // the reader starts at the packet before t0: drop what comes before
        let skip = Int(((t0 - (first ?? t0)) * 48000).rounded())
        if skip > 0 && skip < out.count { out.removeFirst(skip) }
        return Array(out.prefix(Int(len * 48000)))
    }

    /// Cross-correlate the film's audio with the source track at a few program times (±60 ms search).
    static func sync(_ p: inout Probe, film: AVAsset, source: String, edl: [String: Any]?) throws {
        let src = AVURLAsset(url: URL(fileURLWithPath: source))
        var segs: [(out: Double, src: Double, end: Double)] = [(0, 0, 1e12)]
        if let a = (edl?["program"] as? [String: Any])?["audio"] as? [[String: Any]], !a.isEmpty {
            segs = a.map { (($0["out_start_ms"] as? NSNumber)?.doubleValue ?? 0, ($0["src_start_ms"] as? NSNumber)?.doubleValue ?? 0,
                            ($0["src_end_ms"] as? NSNumber)?.doubleValue ?? 0) }
        }
        let dur = p.audioDuration
        let win = 0.5, maxLag = 0.06
        for frac in [0.2, 0.5, 0.8] {
            let t = dur * frac
            guard let s = segs.last(where: { $0.out / 1000 <= t }) else { continue }
            let srcT = s.src / 1000 + (t - s.out / 1000)
            let a = try samples(film, from: t, seconds: win)
            let b = try samples(src, from: srcT - maxLag, seconds: win + 2 * maxLag)
            guard a.count > 1000, b.count >= a.count else { continue }
            var best = -Double.infinity, bestLag = 0
            let na = sqrt(a.reduce(0) { $0 + Double($1 * $1) })
            for lag in 0...(b.count - a.count) {
                var dot = 0.0, nb = 0.0
                for k in Swift.stride(from: 0, to: a.count, by: 2) { dot += Double(a[k] * b[k + lag]); nb += Double(b[k + lag] * b[k + lag]) }
                let c = dot / max(sqrt(nb) * na / sqrt(2), 1e-9)
                if c > best { best = c; bestLag = lag }
            }
            // lag = where in b (which starts maxLag early) the film's window matches: maxLag − lag = how late the film is
            p.syncLagsMs.append((maxLag - Double(bestLag) / 48000) * 1000)
            p.syncCorr.append(best)
        }
    }

    static func cutsVsBeats(_ p: inout Probe, _ edl: [String: Any]) {
        guard let tr = edl["track"] as? [String: Any], let bpm = (tr["bpm"] as? NSNumber)?.doubleValue, bpm > 0,
              let shots = edl["shots"] as? [[String: Any]] else { return }
        let off = (tr["beat_offset_ms"] as? NSNumber)?.doubleValue ?? 0
        let beat = 60000 / bpm
        var worst = 0.0
        for s in shots.dropFirst() {
            guard let src = (s["src_start_ms"] as? NSNumber)?.doubleValue else { continue }
            if let o = (s["out_start_ms"] as? NSNumber)?.doubleValue, o / 1000 > p.videoDuration { break }
            let k = ((src - off) / beat).rounded()
            worst = max(worst, abs(src - (off + k * beat)))
            p.cuts += 1
        }
        p.worstCutToBeatMs = worst
    }

    static func probe(_ a: [String]) throws -> Bool {
        guard let i = a.firstIndex(of: "--video-probe"), i + 1 < a.count else { print("--video-probe <film.mp4>"); ProcessExit.leave(2) }
        let url = URL(fileURLWithPath: a[i + 1])
        let sideURL = url.deletingPathExtension().appendingPathExtension("json")
        var edl: [String: Any]?
        if let d = try? Data(contentsOf: sideURL), let j = try? JSONSerialization.jsonObject(with: d) as? [String: Any] { edl = j["edl"] as? [String: Any] }
        let p = try measure(film: url, source: value(a, "--source"), edl: edl)
        let fps = value(a, "--fps").flatMap(Double.init)
        print(String(format: "duration %.3f s (video %.3f, audio %.3f); %d frames; %.3f fps; %dx%d", p.duration, p.videoDuration, p.audioDuration, p.frames, p.fps, p.width, p.height))
        print(String(format: "video %@ profile_idc %d (2 = Main 10), %d-bit luma / %d-bit chroma, %.1f Mbit/s", p.codec, p.profileIDC, p.bitDepthLuma, p.bitDepthChroma, p.videoBitrate / 1e6))
        print("audio \(p.audioCodec.isEmpty ? "none" : p.audioCodec) \(p.audioChannels) ch \(Int(p.audioRate)) Hz")
        if !p.syncLagsMs.isEmpty {
            print("sync vs source: lag " + p.syncLagsMs.map { String(format: "%+.2f ms", $0) }.joined(separator: ", ")
                  + " (correlation " + p.syncCorr.map { String(format: "%.3f", $0) }.joined(separator: ", ") + ")")
        }
        if let w = p.worstCutToBeatMs { print(String(format: "cuts vs beat grid: %d cuts, worst %.2f ms off a beat", p.cuts, w)) }
        var ok = p.codec == "hvc1" && p.profileIDC == 2 && p.bitDepthLuma == 10 && !p.audioCodec.isEmpty && abs(p.audioDuration - p.videoDuration) < 0.1
        if let fps { ok = ok && abs(p.fps - fps) < 0.05 }
        ok = ok && p.syncLagsMs.allSatisfy { abs($0) < 2 }
        print(ok ? "PASS" : "FAIL")
        return ok
    }
}
