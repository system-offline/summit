import AVFoundation
import Foundation
import Metal
import Testing
@testable import Summit

// Show videos (Producer): the queue's state machine, resume from a checkpoint, the sidecar round trip, and one real
// 10 s 1080p60 film through the renderer, VideoToolbox and the AAC mux, checked with AVFoundation.
// Everything is written to a temporary folder (SUMMIT_VIDEOS_DIR). The show and the music file are only read.

private let tmp: URL = {
    let u = FileManager.default.temporaryDirectory.appendingPathComponent("svp-tests-\(getpid())", isDirectory: true)
    try? FileManager.default.removeItem(at: u)
    try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
    setenv("SUMMIT_VIDEOS_DIR", u.path, 1)
    return u
}()

private func spec() -> SVPJobSpec {
    SVPJobSpec(trackID: "t1", title: "Fine Day Anthem", artist: "Artist", showPath: "/nonexistent/show.json", audioPath: nil)
}

/// `#expect` can't call a mutating method; this can.
private func ap(_ r: inout SVPJobRecord, _ e: SVPJobEvent) -> Bool { r.apply(e) }

@Suite(.serialized)
struct ShowVideoTests {
    init() { _ = tmp }

    // MARK: state machine

    @Test func happyPath() {
        var r = SVPJobRecord(id: "a", spec: spec(), created: Date())
        #expect(r.state == .queued)
        #expect(ap(&r, .start(hasEDL: false)) && r.state == .directing)
        #expect(ap(&r, .directed) && r.state == .rendering)
        #expect(ap(&r, .rendered) && r.state == .finishing)
        #expect(ap(&r, .finished) && r.state == .done)
        #expect(!ap(&r, .cancel))   // terminal
        #expect(!ap(&r, .resume))
    }

    @Test func resumedJobSkipsDirecting() {
        var r = SVPJobRecord(id: "a", spec: spec(), created: Date())
        #expect(ap(&r, .start(hasEDL: true)) && r.state == .rendering)
    }

    @Test func pauseInterruptFailCancel() {
        var r = SVPJobRecord(id: "a", spec: spec(), created: Date())
        r.apply(.start(hasEDL: true))
        #expect(ap(&r, .pause) && r.state == .paused)
        #expect(!ap(&r, .rendered))            // nothing finishes while paused
        #expect(!ap(&r, .interrupt))
        #expect(ap(&r, .resume) && r.state == .queued)
        r.apply(.start(hasEDL: true))
        #expect(ap(&r, .interrupt) && r.state == .queued)   // Live mode / deck / quit
        r.apply(.start(hasEDL: true))
        #expect(ap(&r, .fail("boom")) && r.state == .failed && r.error == "boom")
        #expect(ap(&r, .resume) && r.state == .queued && r.error == nil)   // retry
        #expect(ap(&r, .cancel) && r.state == .cancelled)
        #expect(!ap(&r, .start(hasEDL: false)))
    }

    @Test func invalidEventsAreRefused() {
        let all: [SVPJobEvent] = [.start(hasEDL: false), .directed, .rendered, .finished, .pause, .resume, .cancel, .fail("x"), .interrupt]
        // queued accepts only start, pause, cancel
        let ok = all.filter { SVPJobState.queued.next($0) != nil }
        #expect(ok == [.start(hasEDL: false), .pause, .cancel])
        #expect(SVPJobState.done.next(.cancel) == nil)
        #expect(SVPJobState.finishing.next(.pause) == nil)   // the mux is short: finish it
    }

    // MARK: resume

    @Test func chunkPlanAndCheckpoint() throws {
        var r = SVPJobRecord(id: "resume1", spec: spec(), created: Date())
        r.totalFrames = 1000
        r.chunkFrames = 240
        #expect(r.chunkCount == 5)
        #expect(r.frames(ofChunk: 4) == 960..<1000)
        r.state = .rendering
        r.doneChunks = [0, 1, 2]
        try SVPStorage.save(r)
        // Only chunks 0 and 2 actually made it to disk (1 was lost with the crash).
        for k in [0, 2] { try Data([1]).write(to: SVPStorage.chunkURL(r.id, k)) }
        try Data([1]).write(to: SVPStorage.chunkURL(r.id, 3, part: true))   // a half-written chunk doesn't count

        let back = try #require(SVPStorage.loadJobs().first { $0.id == "resume1" })
        #expect(back.state == .queued)                 // a job that was running comes back queued
        #expect(back.doneChunks == [0, 2])
        #expect(back.nextChunk == 1)
        #expect(back.framesDone == 480)
        SVPStorage.removeJob("resume1")
        #expect(SVPStorage.loadJobs().first { $0.id == "resume1" } == nil)
    }

    // MARK: sidecar

    @Test func sidecarRoundTrip() throws {
        let edl = try #require(SVPJSON.parse(Data(#"{"edl_version":2,"shots":[{"id":1,"out_start_ms":0.5,"name":"orbit"}],"notes":["a",null,true]}"#.utf8)))
        let s = SVPSidecar(id: "abc", file: "A – B · Showcase · 1080p120.mp4",
                           track: .init(id: "t1", title: "B", artist: "A", show: "/x/t1.json"),
                           style: .showcase, length: .s60, titles: true,
                           settings: .init(quality: .p1080_120, width: 1920, height: 1080, fps: 120, videoBitrate: 45_000_000),
                           durationSeconds: 60, bytes: 123_456_789, created: Date(timeIntervalSince1970: 1_797_000_000),
                           renderSeconds: 612.5, edl: edl)
        let d = try SVPSidecar.encoder().encode(s)
        let back = try SVPSidecar.decoder().decode(SVPSidecar.self, from: d)
        #expect(back == s)
        // On disk next to its film, listed by the library; a sidecar without its film is ignored.
        try d.write(to: tmp.appendingPathComponent("A – B · Showcase · 1080p120.json"))
        #expect(!SVPStorage.films().contains { $0.id == "abc" })
        try Data([0]).write(to: tmp.appendingPathComponent(s.file))
        #expect(SVPStorage.films().first { $0.id == "abc" }?.sidecar == s)
        try FileManager.default.removeItem(at: tmp.appendingPathComponent(s.file))
        try FileManager.default.removeItem(at: tmp.appendingPathComponent("A – B · Showcase · 1080p120.json"))
    }

    @Test func overlayFades() {
        let o = SVPOverlay(kind: .title, startMs: 1000, endMs: 3000, text: "x", subtext: "y", fadeMs: 400)
        #expect(SVPOverlayDrawer.opacity(o, atMs: 999) == 0)
        #expect(SVPOverlayDrawer.opacity(o, atMs: 1200) == 0.5)
        #expect(SVPOverlayDrawer.opacity(o, atMs: 2000) == 1)
        #expect(SVPOverlayDrawer.opacity(o, atMs: 3000) == 0)
    }

    @Test func estimates() {
        #expect(SVPQuality.p1080_120.videoBitrate >= 40_000_000 && SVPQuality.p1080_120.videoBitrate <= 60_000_000)
        let b = SVPEstimate.bytes(programSeconds: 60, quality: .p1080_120)
        #expect(b > 330_000_000 && b < 360_000_000)
    }

    @Test func sixtyIsTheDefaultAndCutsStayOnTheBeat() {
        #expect(spec().quality == .p1080_60)
        #expect(SVPQuality.allCases.first == .p1080_60 && SVPQuality.allCases.contains(.p1080_120))
        // 138 BPM: bars are not whole frames at 60 fps. A cut shows on the frame nearest to it, never more than
        // half a frame (8.4 ms) away, at 60 and at 120.
        let edl = SVREDL.testReel(duration: 30, bpm: 138)
        for fps in [60.0, 120.0] {
            let frame = 1000 / fps
            for s in edl.shots.dropFirst() {
                let cut = s.outStart
                var first = -1
                for i in Int(cut / frame) - 3...Int(cut / frame) + 3 where edl.plan(atMs: Double(i) * frame, frameMs: frame).shot == edl.shots.firstIndex(where: { $0.id == s.id }) {
                    first = i; break
                }
                #expect(first >= 0)
                #expect(abs(Double(first) * frame - cut) <= frame / 2 + 0.02)
            }
        }
    }

    // MARK: end to end

    static let show = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/lighting/shows/8b6ac8ed59da42b4.json").path
    static let audio = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Music/Music/Media.localized/Music/Skrillex, Boys Noize & Opus III/Unknown Album/Fine Day Anthem (Clean Extended) (Variant 1).mp3").path

    @Test(.enabled(if: FileManager.default.isReadableFile(atPath: show) && FileManager.default.isReadableFile(atPath: audio) && MTLCreateSystemDefaultDevice() != nil))
    func endToEnd10sAt1080p60() throws {
        var sp = SVPJobSpec(trackID: "8b6ac8ed59da42b4", title: "Fine Day Anthem", artist: "Skrillex, Boys Noize & Opus III",
                            showPath: Self.show, audioPath: Self.audio)
        sp.quality = .p1080_60
        sp.length = .s30            // a highlight: program time ≠ track time, so sync is a real check
        sp.limitSeconds = 10
        sp.titles = true
        var r = SVPJobRecord(id: SVPQueue.newID(), spec: sp, created: Date())
        try SVPStorage.save(r)
        r.apply(.start(hasEDL: false))
        try SVPWorker.direct(&r)
        r.apply(.directed)
        #expect(r.totalFrames == 600)
        #expect(r.chunkCount == 3)
        let control = SVPControl()
        try SVPWorker.render(&r, control: control, checkpoint: { try? SVPStorage.save($0) }, progress: { _, _ in })
        r.apply(.rendered)
        let side = try SVPWorker.finish(r, control: control)
        r.apply(.finished)
        #expect(r.state == .done)
        let film = SVPStorage.root.appendingPathComponent(side.file)

        let edlObj = try JSONSerialization.jsonObject(with: Data(contentsOf: SVPStorage.jobDir(r.id).appendingPathComponent("edl.json"))) as? [String: Any]
        let p = try SVPCLI.measure(film: film, source: Self.audio, edl: edlObj)
        print("e2e: \(p.frames) frames, \(p.fps) fps, \(p.codec) profile \(p.profileIDC) \(p.bitDepthLuma)-bit, audio \(p.audioCodec), lags \(p.syncLagsMs) ms, corr \(p.syncCorr), cuts \(p.cuts) worst \(p.worstCutToBeatMs ?? -1) ms, \(side.bytes) bytes")
        #expect(abs(p.videoDuration - 10) < 0.001)
        #expect(p.frames == 600)
        #expect(abs(p.fps - 60) < 0.01)
        #expect(p.codec == "hvc1")
        #expect(p.profileIDC == 2)                 // HEVC Main 10
        #expect(p.bitDepthLuma == 10 && p.bitDepthChroma == 10)
        #expect(p.audioCodec == "aac" && p.audioChannels == 2 && p.audioRate == 48000)
        #expect(abs(p.audioDuration - p.videoDuration) < 0.05)
        #expect(p.syncLagsMs.count == 3)
        #expect(p.syncLagsMs.allSatisfy { abs($0) < 1 })           // within a millisecond of the source
        #expect(p.syncCorr.allSatisfy { $0 > 0.9 })
        // Cuts land on the beat (track time through program.audio).
        if let w = p.worstCutToBeatMs { #expect(w < 1) }
        // sidecar + poster
        let back = try SVPSidecar.decoder().decode(SVPSidecar.self, from: Data(contentsOf: film.deletingPathExtension().appendingPathExtension("json")))
        #expect(back.track.title == "Fine Day Anthem" && back.settings.fps == 60 && back.edl != nil)
        #expect(FileManager.default.fileExists(atPath: SVPStorage.posterURL(r.id).path))
        SVPStorage.removeJob(r.id)
    }

    /// The hold (Live mode, a playing deck) and Pause stop a running job mid-chunk: the half-written chunk is dropped,
    /// the checkpoint stays, and the next run picks up from it and finishes.
    @Test(.enabled(if: FileManager.default.isReadableFile(atPath: show) && FileManager.default.isReadableFile(atPath: audio) && MTLCreateSystemDefaultDevice() != nil))
    func interruptMidChunkThenResume() throws {
        var sp = SVPJobSpec(trackID: "8b6ac8ed59da42b4", title: "Fine Day Anthem", artist: "A", showPath: Self.show, audioPath: Self.audio)
        sp.quality = .p1080_60
        sp.limitSeconds = 4.5        // chunk 0: 240 frames, chunk 1: 30
        var r = SVPJobRecord(id: SVPQueue.newID(), spec: sp, created: Date())
        try SVPStorage.save(r)
        r.apply(.start(hasEDL: false))
        try SVPWorker.direct(&r)
        r.apply(.directed)
        let control = SVPControl()
        var stoppedAt = 0
        do {
            try SVPWorker.render(&r, control: control, checkpoint: { try? SVPStorage.save($0) }, progress: { done, _ in
                if done > 252 && control.stop == nil { control.stop = .interrupt; stoppedAt = done }
            })
            Issue.record("should have stopped")
        } catch SVPError.stopped(let s) {
            #expect(s == .interrupt)
        }
        #expect(stoppedAt > 240)
        #expect(r.doneChunks == [0])
        #expect(!FileManager.default.fileExists(atPath: SVPStorage.chunkURL(r.id, 1, part: true).path))
        #expect(ap(&r, .interrupt) && r.state == .queued)
        try SVPStorage.save(r)
        // as after a relaunch
        var back = try #require(SVPStorage.loadJobs().first { $0.id == r.id })
        #expect(back.doneChunks == [0] && back.nextChunk == 1)
        #expect(ap(&back, .start(hasEDL: true)) && back.state == .rendering)
        try SVPWorker.render(&back, control: SVPControl(), checkpoint: { try? SVPStorage.save($0) }, progress: { _, _ in })
        #expect(back.doneChunks == [0, 1])
        back.apply(.rendered)
        let side = try SVPWorker.finish(back, control: SVPControl())
        let p = try SVPCLI.measure(film: SVPStorage.root.appendingPathComponent(side.file), source: nil, edl: nil)
        #expect(p.frames == 270)
        #expect(abs(p.videoDuration - 4.5) < 0.001)
        SVPStorage.removeJob(r.id)
    }
}
