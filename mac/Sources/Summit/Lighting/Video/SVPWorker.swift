import AVFoundation
import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers
import VideoToolbox

/// Why a running job stops early.
enum SVPStop: Sendable, Equatable { case cancel, pause, interrupt }

/// Shared between the queue (main) and the worker thread: the stop request and the latest progress.
final class SVPControl: @unchecked Sendable {
    private let lock = NSLock()
    private var _stop: SVPStop?
    var stop: SVPStop? {
        get { lock.lock(); defer { lock.unlock() }; return _stop }
        set { lock.lock(); _stop = newValue; lock.unlock() }
    }
}

enum SVPError: Error, CustomStringConvertible {
    case stopped(SVPStop)
    case failed(String)
    case badChunk(String)   // [fixlight] an encoded chunk failed its check (encoded once more, then .failed)
    var description: String {
        switch self {
        case .stopped(let s): "stopped (\(s))"
        case .failed(let m): m
        case .badChunk(let m): "chunk \(m)"
        }
    }
}

/// The pipeline's steps, each synchronous and run on the job's own low-priority thread. Nothing here touches the
/// lighting system, the engine's decks or any output: the show is sampled in memory, music files are only read.
enum SVPWorker {
    /// Seconds of film per checkpoint. A pause or quit loses at most one chunk of rendering.
    static let chunkSeconds = 4

    // MARK: 1. direct

    /// Ask the Director for the EDL (or read the given one), compose the overlays, fill the record's frame plan,
    /// write `edl.json` into the job folder.
    static func direct(_ r: inout SVPJobRecord) throws {
        let spec = r.spec
        let data: Data
        if let p = spec.edlPath { data = try Data(contentsOf: URL(fileURLWithPath: p)) }
        else {
            do {
                data = try SVRShow.direct(showPath: spec.showPath, style: spec.style.directorStyle,
                                          highlightSeconds: spec.length.highlightSeconds, overlays: spec.titles)
            } catch { throw SVPError.failed("Director: \(error)") }
        }
        let edl: SVREDL
        do { edl = try SVREDL.decode(data) } catch { throw SVPError.failed("EDL: \(error)") }
        try data.write(to: SVPStorage.jobDir(r.id).appendingPathComponent("edl.json"), options: .atomic)
        let doc = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        let venue = (doc["venue"] as? [String: Any])?["name"] as? String ?? "MAIN"
        let bpm = ((doc["track"] as? [String: Any])?["bpm"] as? NSNumber)?.doubleValue ?? 120
        var rig: [String: Int] = [:]
        if let show = try? SVRShow(path: spec.showPath) { for f in show.venue.fixtures { rig[f.kind, default: 0] += 1 } }
        let raw = spec.titles ? (doc["overlays"] as? [[String: Any]] ?? []) : []
        r.overlays = SVPOverlayText.compose(raw: raw, spec: spec, venue: venue, rig: rig, bpm: bpm, shots: edl.shots.count)
        let fps = spec.quality.fps
        var seconds = edl.duration
        if let l = spec.limitSeconds { seconds = min(seconds, l) }
        r.programSeconds = seconds
        r.totalFrames = Int((seconds * Double(fps)).rounded(.down))
        r.chunkFrames = chunkSeconds * fps
        r.shots = edl.shots.count
        r.doneChunks = []
    }

    static func loadEDL(_ r: SVPJobRecord) throws -> (SVREDL, Data) {
        let d = try Data(contentsOf: SVPStorage.jobDir(r.id).appendingPathComponent("edl.json"))
        // EDL v1, format revision 2 (Director revision 2 and 3): the show always runs in real time, in an empty room.
        return (try SVREDL.decode(d), d)
    }

    static func renderSettings(_ q: SVPQuality) -> SVRSettings {
        var s = SVRSettings.preset(q == .p2160_60 ? .p2160 : .p1080, fps: q.fps)
        s.pixelFormat = .yuv420_10
        return s
    }

    // MARK: 2. render

    /// Render and encode every chunk not yet done, checkpointing after each. `progress(framesDone, fpsThisRun)`.
    static func render(_ r: inout SVPJobRecord, control: SVPControl, checkpoint: (SVPJobRecord) -> Void,
                       progress: (Int, Double) -> Void) throws {
        let (edl, _) = try loadEDL(r)
        let show: SVRLightSource
        do { show = try SVRShow(path: r.spec.showPath) } catch { throw SVPError.failed("Show: \(error)") }
        let s = renderSettings(r.spec.quality)
        let renderer: SVRRenderer
        do { renderer = try SVRRenderer(source: show, edl: edl, settings: s) } catch { throw SVPError.failed("Renderer: \(error)") }
        defer { renderer.releaseResources() }
        let overlays = SVPOverlayDrawer(overlays: r.overlays, width: s.width, height: s.height)
        // [fixlight] Trust the files, not the checkpoint: a chunk marked done whose file is empty, unreadable or short
        // (a crash before the data reached the disk; QA: "Mux: chunk 40 unreadable") is rendered again, so Try again
        // heals a failed job instead of failing the same way.
        if !revalidate(&r).isEmpty { checkpoint(r) }
        let t0 = CACurrentMediaTime()
        var framesThisRun = 0
        while let k = r.nextChunk {
            if let stop = control.stop { throw SVPError.stopped(stop) }
            let range = r.frames(ofChunk: k)
            let c0 = CACurrentMediaTime()
            // A chunk that comes out unusable is encoded once more before the job fails.
            for attempt in 0..<2 {
                do {
                    try encodeChunk(r, k, range: range, renderer: renderer, overlays: overlays, settings: s, control: control) { n in
                        progress(r.framesDone + n, Double(framesThisRun + n) / max(CACurrentMediaTime() - t0, 0.001))
                    }
                    break
                } catch SVPError.badChunk(let why) {
                    if attempt == 1 { throw SVPError.failed("Encoder: chunk \(k) \(why) twice") }
                }
            }
            framesThisRun += range.count
            r.doneChunks.append(k)
            r.renderSeconds += CACurrentMediaTime() - c0
            r.renderedFrames += range.count
            checkpoint(r)
        }
    }

    static func videoSettings(_ s: SVRSettings, bitrate: Int) -> [String: Any] {
        [
            AVVideoCodecKey: AVVideoCodecType.hevc, AVVideoWidthKey: s.width, AVVideoHeightKey: s.height,
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: bitrate,
                AVVideoExpectedSourceFrameRateKey: s.fps,
                AVVideoProfileLevelKey: kVTProfileLevel_HEVC_Main10_AutoLevel as String,
                AVVideoMaxKeyFrameIntervalKey: s.fps,          // a keyframe every second: seeking and scrubbing stay quick
                AVVideoMaxKeyFrameIntervalDurationKey: 1.0,
            ] as [String: Any],
            AVVideoColorPropertiesKey: [AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
                                        AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                                        AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2],
        ]
    }

    private static func encodeChunk(_ r: SVPJobRecord, _ k: Int, range: Range<Int>, renderer: SVRRenderer, overlays: SVPOverlayDrawer,
                                    settings s: SVRSettings, control: SVPControl, progress: (Int) -> Void) throws {
        let part = SVPStorage.chunkURL(r.id, k, part: true), done = SVPStorage.chunkURL(r.id, k)
        try? FileManager.default.removeItem(at: part)
        let writer = try AVAssetWriter(outputURL: part, fileType: .mov)
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: videoSettings(s, bitrate: r.spec.quality.videoBitrate))
        input.expectsMediaDataInRealTime = false
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: nil)
        writer.add(input)
        guard writer.startWriting() else { throw SVPError.failed("Encoder: \(writer.error?.localizedDescription ?? "can't start")") }
        writer.startSession(atSourceTime: .zero)
        let scale = Int32(s.fps) * 100
        var n = 0
        func abandon() {
            writer.cancelWriting()
            try? FileManager.default.removeItem(at: part)
        }
        var frames = renderer.frames(in: range).makeIterator()
        var more = true
        while more {
            // One pool per frame: this thread runs for the whole film and has no run loop to empty its own.
            try autoreleasepool {
                guard let f = frames.next() else { more = false; return }
                if let stop = control.stop { abandon(); throw SVPError.stopped(stop) }
                overlays.draw(into: f.pixelBuffer, atMs: Double(f.index) * 1000 / Double(s.fps))
                while !input.isReadyForMoreMediaData {
                    if writer.status == .failed { break }
                    usleep(500)
                }
                if writer.status == .failed { more = false; return }
                adaptor.append(f.pixelBuffer, withPresentationTime: CMTime(value: CMTimeValue(f.index - range.lowerBound) * 100, timescale: scale))
                n += 1
                if n % 12 == 0 { progress(n) }
            }
        }
        if let e = renderer.lastError { abandon(); throw SVPError.failed("Renderer: \(e)") }
        if writer.status == .failed || n != range.count {
            let m = writer.error?.localizedDescription ?? "\(n) of \(range.count) frames"
            abandon(); throw SVPError.failed("Encoder: \(m)")
        }
        input.markAsFinished()
        let sem = DispatchSemaphore(value: 0)
        writer.finishWriting { sem.signal() }
        sem.wait()
        guard writer.status == .completed else { abandon(); throw SVPError.failed("Encoder: \(writer.error?.localizedDescription ?? "didn't finish")") }
        // [fixlight] On disk before it counts: flush the data (a rename alone can leave a 0-byte file after a crash or
        // power loss while job.json already says done), then check the chunk really holds its frames.
        flushToDisk(part)
        if let why = chunkProblem(part, frames: range.count) {
            try? FileManager.default.removeItem(at: part)
            throw SVPError.badChunk(why)
        }
        try? FileManager.default.removeItem(at: done)
        try FileManager.default.moveItem(at: part, to: done)
        progress(n)
    }

    // MARK: chunk checks

    /// Why a finished chunk file can't be used (nil = fine): missing or empty, no video track, unreadable, or not
    /// exactly `frames` frames. Reads the sample table only (no decoding).
    static func chunkProblem(_ url: URL, frames: Int) -> String? {
        let size = ((try? FileManager.default.attributesOfItem(atPath: url.path)[.size]) as? NSNumber)?.int64Value ?? 0
        guard size > 0 else { return "came out empty" }
        let asset = AVURLAsset(url: url)
        guard let t = asset.tracks(withMediaType: .video).first, let rd = try? AVAssetReader(asset: asset) else { return "has no readable video" }
        let o = AVAssetReaderTrackOutput(track: t, outputSettings: nil)
        o.alwaysCopiesSampleData = false
        rd.add(o)
        guard rd.startReading() else { return "has no readable video" }
        var n = 0
        while let sb = o.copyNextSampleBuffer() { n += CMSampleBufferGetNumSamples(sb) }
        guard rd.status == .completed else { return "has no readable video" }
        return n == frames ? nil : "has \(n) of \(frames) frames"
    }

    /// Drop chunks marked done whose files can't be used; returns them (they are rendered again).
    @discardableResult
    static func revalidate(_ r: inout SVPJobRecord) -> [Int] {
        let bad = r.doneChunks.filter { chunkProblem(SVPStorage.chunkURL(r.id, $0), frames: r.frames(ofChunk: $0).count) != nil }
        guard !bad.isEmpty else { return [] }
        for k in bad { try? FileManager.default.removeItem(at: SVPStorage.chunkURL(r.id, k)) }
        r.doneChunks.removeAll { bad.contains($0) }
        return bad
    }

    /// Flush a file's data to the disk itself (F_FULLFSYNC), so a later rename never points at missing data.
    static func flushToDisk(_ url: URL) {
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { return }
        if fcntl(fd, F_FULLFSYNC) != 0 { fsync(fd) }
        close(fd)
    }

    // MARK: 3. finish

    /// Mux the chunks (passthrough, re-timed) with the track's audio (AAC 256k, laid out by `program.audio`) into
    /// the final .mp4, then the poster and the sidecar. Returns the sidecar.
    static func finish(_ r: SVPJobRecord, control: SVPControl) throws -> SVPSidecar {
        let fps = r.spec.quality.fps
        let (edl, edlData) = try loadEDL(r)
        try SVPStorage.ensure()
        let name = SVPStorage.baseName(artist: r.spec.artist, title: r.spec.title, style: styleName(r.spec.style),
                                       length: r.spec.length, quality: r.spec.quality)
        let final = SVPStorage.root.appendingPathComponent(name + ".mp4")
        let tmp = SVPStorage.jobDir(r.id).appendingPathComponent("film.partial.mp4")
        try? FileManager.default.removeItem(at: tmp)
        let program = Double(r.totalFrames ?? 0) / Double(fps)
        // [fixlight] Backstop: render() already re-checked every chunk; anything bad here fails with the chunk named,
        // and the next Try again re-renders it (render() drops it from the checkpoint).
        for k in 0..<r.chunkCount {
            if let why = chunkProblem(SVPStorage.chunkURL(r.id, k), frames: r.frames(ofChunk: k).count) {
                throw SVPError.failed("Mux: chunk \(k) \(why)")
            }
        }
        try mux(r, edl: edl, to: tmp, programSeconds: program, control: control)
        try FileManager.default.moveItem(at: tmp, to: final)

        makePoster(film: final, edl: edl, programSeconds: program, to: SVPStorage.posterURL(r.id))
        let bytes = ((try? FileManager.default.attributesOfItem(atPath: final.path)[.size]) as? NSNumber)?.int64Value ?? 0
        let q = r.spec.quality
        let side = SVPSidecar(id: r.id, file: final.lastPathComponent,
                              track: .init(id: r.spec.trackID, title: r.spec.title, artist: r.spec.artist, show: r.spec.showPath),
                              style: r.spec.style, length: r.spec.length, titles: r.spec.titles,
                              settings: .init(quality: q, width: q.width, height: q.height, fps: fps, videoBitrate: q.videoBitrate),
                              durationSeconds: program, bytes: bytes, created: Date(), renderSeconds: r.renderSeconds,
                              edl: SVPJSON.parse(edlData))
        try SVPSidecar.encoder().encode(side).write(to: SVPStorage.root.appendingPathComponent(name + ".json"), options: .atomic)
        return side
    }

    /// English names used in file names (files outlive the UI language).
    static func styleName(_ s: SVPStyle) -> String { s == .showcase ? "Showcase" : "Minimal" }

    private static func mux(_ r: SVPJobRecord, edl: SVREDL, to url: URL, programSeconds: Double, control: SVPControl) throws {
        let fps = r.spec.quality.fps
        let chunks = (0..<r.chunkCount).map { SVPStorage.chunkURL(r.id, $0) }
        guard let first = chunks.first, let fmt = AVURLAsset(url: first).tracks(withMediaType: .video).first?.formatDescriptions.first
        else { throw SVPError.failed("No rendered video") }
        let writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        writer.shouldOptimizeForNetworkUse = true   // moov first: starts playing in Mail / Messages / browsers before it has all arrived
        let vIn = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: (fmt as! CMFormatDescription))
        vIn.expectsMediaDataInRealTime = false
        vIn.mediaTimeScale = CMTimeScale(fps * 100)
        writer.add(vIn)

        // Audio: the track's pieces as program.audio lays them out, with their fades.
        var audioReader: AVAssetReader?, audioOut: AVAssetReaderAudioMixOutput?, aIn: AVAssetWriterInput?
        if let path = r.spec.audioPath {
            let (comp, mix) = try audioProgram(path: path, edl: edl, programSeconds: programSeconds)
            let reader = try AVAssetReader(asset: comp)
            reader.timeRange = CMTimeRange(start: .zero, duration: CMTime(seconds: programSeconds, preferredTimescale: 48000))
            let out = AVAssetReaderAudioMixOutput(audioTracks: comp.tracks(withMediaType: .audio), audioSettings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 2,
                AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false, AVLinearPCMIsBigEndianKey: false,
            ])
            out.audioMix = mix
            reader.add(out)
            let a = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 2,
                AVEncoderBitRateKey: SVPQuality.audioBitrate,
            ])
            a.expectsMediaDataInRealTime = false
            writer.add(a)
            audioReader = reader; audioOut = out; aIn = a
        }

        guard writer.startWriting() else { throw SVPError.failed("Mux: \(writer.error?.localizedDescription ?? "can't start")") }
        writer.startSession(atSourceTime: .zero)
        if let audioReader, !audioReader.startReading() { throw SVPError.failed("Audio: \(audioReader.error?.localizedDescription ?? "can't read")") }

        let group = DispatchGroup()
        var failure: String?
        let failLock = NSLock()
        func fail(_ m: String) { failLock.lock(); if failure == nil { failure = m }; failLock.unlock() }

        // Video: chunk after chunk, each re-timed to its place in the film.
        group.enter()
        var ci = 0
        var reader: AVAssetReader?, out: AVAssetReaderTrackOutput?
        func openChunk() -> Bool {
            guard ci < chunks.count else { return false }
            let asset = AVURLAsset(url: chunks[ci])
            guard let t = asset.tracks(withMediaType: .video).first, let rd = try? AVAssetReader(asset: asset) else { fail("chunk \(ci) unreadable"); return false }
            let o = AVAssetReaderTrackOutput(track: t, outputSettings: nil)
            o.alwaysCopiesSampleData = false
            rd.add(o)
            guard rd.startReading() else { fail("chunk \(ci): \(rd.error?.localizedDescription ?? "?")"); return false }
            reader = rd; out = o
            return true
        }
        var videoDone = false
        let vq = DispatchQueue(label: "summit.video.mux.v", qos: .utility)
        if !openChunk() { videoDone = true; vIn.markAsFinished(); group.leave() }
        if !videoDone {
            vIn.requestMediaDataWhenReady(on: vq) {
                while vIn.isReadyForMoreMediaData && !videoDone {
                    if control.stop == .cancel { fail("cancelled"); videoDone = true; vIn.markAsFinished(); group.leave(); return }
                    if let sb = out?.copyNextSampleBuffer() {
                        guard CMSampleBufferGetNumSamples(sb) > 0 else { continue }
                        let offset = CMTime(value: CMTimeValue(r.frames(ofChunk: ci).lowerBound) * 100, timescale: CMTimeScale(fps * 100))
                        if let moved = retimed(sb, by: offset), !vIn.append(moved) {
                            // A failed append fails the writer: no more callbacks will come, so end this stream now.
                            fail("video append: \(writer.error?.localizedDescription ?? "?")"); videoDone = true; group.leave(); return
                        }
                    } else {
                        if reader?.status == .failed { fail("chunk \(ci): \(reader?.error?.localizedDescription ?? "?")") }
                        ci += 1
                        if !openChunk() { videoDone = true; vIn.markAsFinished(); group.leave(); return }
                    }
                }
            }
        }
        if let aIn, let audioOut {
            group.enter()
            var audioDone = false
            let aq = DispatchQueue(label: "summit.video.mux.a", qos: .utility)
            aIn.requestMediaDataWhenReady(on: aq) {
                while aIn.isReadyForMoreMediaData && !audioDone {
                    if let sb = audioOut.copyNextSampleBuffer() {
                        if !aIn.append(sb) { fail("audio append: \(writer.error?.localizedDescription ?? "?")"); audioDone = true; group.leave(); return }
                    } else {
                        if audioReader?.status == .failed { fail("audio: \(audioReader?.error?.localizedDescription ?? "?")") }
                        audioDone = true; aIn.markAsFinished(); group.leave(); return
                    }
                }
            }
        }
        // Never wait forever: once a stream fails (or the writer does, or the job is cancelled), the other
        // stream's callback may never run again, so stop waiting and fail the job instead of sitting in "finishing".
        while group.wait(timeout: .now() + 0.5) == .timedOut {
            failLock.lock(); let failed = failure != nil; failLock.unlock()
            if failed { break }
            if writer.status == .failed { fail("writer: \(writer.error?.localizedDescription ?? "?")"); break }
            if control.stop == .cancel { fail("cancelled"); break }
        }
        failLock.lock(); let failedNow = failure; failLock.unlock()
        if let f = failedNow {
            writer.cancelWriting(); try? FileManager.default.removeItem(at: url)
            throw muxError(f, stop: control.stop)
        }
        let sem = DispatchSemaphore(value: 0)
        writer.finishWriting { sem.signal() }
        sem.wait()
        guard writer.status == .completed else { throw SVPError.failed("Mux: \(writer.error?.localizedDescription ?? "didn't finish")") }
    }

    /// Cancelled while finishing is a cancel, not a failed job.
    static func muxError(_ why: String, stop: SVPStop?) -> SVPError {
        stop == .cancel ? .stopped(.cancel) : .failed("Mux: \(why)")
    }

    private static func retimed(_ sb: CMSampleBuffer, by offset: CMTime) -> CMSampleBuffer? {
        var count: CMItemCount = 0
        CMSampleBufferGetSampleTimingInfoArray(sb, entryCount: 0, arrayToFill: nil, entriesNeededOut: &count)
        var timing = [CMSampleTimingInfo](repeating: CMSampleTimingInfo(), count: count)
        CMSampleBufferGetSampleTimingInfoArray(sb, entryCount: count, arrayToFill: &timing, entriesNeededOut: &count)
        for i in timing.indices {
            if timing[i].presentationTimeStamp.isValid { timing[i].presentationTimeStamp = timing[i].presentationTimeStamp + offset }
            if timing[i].decodeTimeStamp.isValid { timing[i].decodeTimeStamp = timing[i].decodeTimeStamp + offset }
        }
        var out: CMSampleBuffer?
        CMSampleBufferCreateCopyWithNewTiming(allocator: nil, sampleBuffer: sb, sampleTimingEntryCount: count, sampleTimingArray: &timing, sampleBufferOut: &out)
        return out
    }

    /// The program's audio: the track's segments placed at their program times, gain ramps for the fades.
    static func audioProgram(path: String, edl: SVREDL, programSeconds: Double) throws -> (AVMutableComposition, AVMutableAudioMix) {
        let src = AVURLAsset(url: URL(fileURLWithPath: path))
        guard let srcTrack = src.tracks(withMediaType: .audio).first else { throw SVPError.failed("No audio in \(URL(fileURLWithPath: path).lastPathComponent)") }
        let comp = AVMutableComposition()
        guard let t = comp.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else { throw SVPError.failed("Audio composition") }
        let params = AVMutableAudioMixInputParameters(track: t)
        func ms(_ v: Double) -> CMTime { CMTime(value: CMTimeValue((v * 48).rounded()), timescale: 48000) }
        let segs = edl.audio.isEmpty ? [SVREDL.AudioSegment(outStart: 0, srcStart: 0, srcEnd: edl.durationMs, fadeIn: 0, fadeOut: 0)] : edl.audio
        let end = programSeconds * 1000
        for s in segs where s.outStart < end {
            let len = min(s.srcEnd - s.srcStart, end - s.outStart)
            guard len > 0 else { continue }
            try t.insertTimeRange(CMTimeRange(start: ms(s.srcStart), duration: ms(len)), of: srcTrack, at: ms(s.outStart))
            if s.fadeIn > 0 { params.setVolumeRamp(fromStartVolume: 0, toEndVolume: 1, timeRange: CMTimeRange(start: ms(s.outStart), duration: ms(s.fadeIn))) }
            else { params.setVolume(1, at: ms(s.outStart)) }
            let segEnd = s.outStart + (s.srcEnd - s.srcStart)
            if s.fadeOut > 0, segEnd <= end {
                params.setVolumeRamp(fromStartVolume: 1, toEndVolume: 0, timeRange: CMTimeRange(start: ms(segEnd - s.fadeOut), duration: ms(s.fadeOut)))
            }
        }
        let mix = AVMutableAudioMix()
        mix.inputParameters = [params]
        return (comp, mix)
    }

    /// A 640-px JPEG thumbnail from the film itself: half a second into the first drop, else at 40 %.
    static func makePoster(film: URL, edl: SVREDL, programSeconds: Double, to url: URL) {
        var t = programSeconds * 0.4
        if let d = edl.shots.first(where: { $0.section.lowercased().contains("drop") }) {
            t = min(d.outStart / 1000 + 0.5, programSeconds - 0.1)
        }
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: film))
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: 640, height: 640)
        gen.requestedTimeToleranceBefore = CMTime(value: 1, timescale: 10)
        gen.requestedTimeToleranceAfter = CMTime(value: 1, timescale: 10)
        guard let cg = try? gen.copyCGImage(at: CMTime(seconds: max(0, t), preferredTimescale: 600), actualTime: nil),
              let dst = CGImageDestinationCreateWithURL(url as CFURL, UTType.jpeg.identifier as CFString, 1, nil) else { return }
        CGImageDestinationAddImage(dst, cg, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        CGImageDestinationFinalize(dst)
    }
}
