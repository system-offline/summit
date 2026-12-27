import Foundation
import QuartzCore
import Testing
import PerformEngine

/// A 20 s song with this extension, made from the codec fixtures in a temporary folder. With SUMMIT_TEST_LIBRARY=1 (the
/// release train, once macOS has granted access): the first library file with it, read-only. Never the library without
/// that: macOS holds the test until someone answers a permission popup. Override with PERFORM_TEST_MP3 / _M4A.
private func libraryFile(_ ext: String) -> String? {
    if let p = ProcessInfo.processInfo.environment["PERFORM_TEST_\(ext.uppercased())"] { return p }
    if ProcessInfo.processInfo.environment["SUMMIT_TEST_LIBRARY"] != "1" { return madeFile(ext) }
    let root = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Music/Music/Media.localized")
    guard let e = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { return nil }
    for case let u as URL in e where u.pathExtension.lowercased() == ext { return u.path }
    return nil
}

private func madeFile(_ ext: String) -> String? {
    let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appendingPathComponent("../../../perform/codec/tests/fixtures").standardized
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-engine-\(UUID().uuidString)")
    let out = dir.appendingPathComponent("song.\(ext)")
    do {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        if ext == "mp3" {   // MP3 frames stand alone: the untagged 2 s file ten times over is a 20 s song
            let one = try Data(contentsOf: fixtures.appendingPathComponent("notag.mp3"))
            try Data((0..<10).map { _ in one }.joined()).write(to: out)
            return out.path
        }
        // 16-bit stereo WAV: the 44-byte header with new sizes, the samples ten times over; then AAC by macOS
        let wav = try Data(contentsOf: fixtures.appendingPathComponent("src_44k_16.wav"))
        let pcm = Data((0..<10).map { _ in wav.dropFirst(44) }.joined())
        var head = Data(wav.prefix(44))
        head.replaceSubrange(4..<8, with: withUnsafeBytes(of: UInt32(36 + pcm.count).littleEndian) { Data($0) })
        head.replaceSubrange(40..<44, with: withUnsafeBytes(of: UInt32(pcm.count).littleEndian) { Data($0) })
        let long = dir.appendingPathComponent("song.wav")
        try (head + pcm).write(to: long)
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/afconvert")
        p.arguments = ["-f", "m4af", "-d", "aac", long.path, out.path]
        try p.run()
        p.waitUntilExit()
        return p.terminationStatus == 0 ? out.path : nil
    } catch { return nil }
}

@Suite(.serialized) struct PerformEngineTests {
    @Test func typedCommandsReachTheEngine() async throws {
        let e = try Engine(.null)
        #expect(e.sampleRate == 48000)
        try e.send(.crossfader(0.3))
        try e.send(.volume(deck: 1, value: 0.7))
        try e.send(.eq(deck: 0, band: .high, value: 0.2))
        try e.send(.pitchRange(deck: 1, percent: 16))
        try e.send(.keylock(deck: 0, on: true))
        try e.send(.headphoneMode(.split))
        try e.send(json: #"{"type":"cue_mix","value":0.25}"#)
        try await Task.sleep(for: .milliseconds(30))
        let f = e.snapshot()
        #expect(f.crossfader == 0.3)
        #expect(f.b.volume == 0.7)
        #expect(f.a.eqHigh == 0.2)
        #expect(f.b.pitchRange == 16)
        #expect(f.a.keylock)
        #expect(f.headphoneMode == .split)
        #expect(f.cueMix == 0.25)
        #expect(f.a.status == .empty && f.a.hotcue(0) == nil && f.a.loop == nil)
        let s = try e.state()
        #expect(s.crossfader == 0.3)
        #expect(s.decks[1].volume == 0.7)
        #expect(s.output.device == "null")
        // Errors carry the engine's message.
        #expect(throws: EngineError.self) { try e.send(.play(deck: EngineFrame.maxDecks)) }   // one past the engine's last deck
        #expect(throws: EngineError.self) { try e.send(json: "{nope") }
        #expect(!e.trySend(.pitch(deck: 0, value: .nan)))
        // JSON form matches the engine's vocabulary.
        #expect(EngineCommand.hotcue(deck: 1, index: 2, action: .set, seconds: 3.5).json
                == #"{"action":"set","deck":1,"index":2,"seconds":3.5,"type":"hotcue"}"#)
        #expect(EngineCommand.hotcue(deck: 1, index: 2, action: .release).json
                == #"{"action":"release","deck":1,"index":2,"type":"hotcue"}"#)
        // MIDI by hand: crossfader CC → 1.0, and the why-log shows it.
        e.midiIn([0xB0, 0x00, 0x7F])
        try await Task.sleep(for: .milliseconds(30))
        #expect(e.snapshot().crossfader == 1.0)
        let recent = try e.state().midi.recent
        #expect(recent.last?.bytes == "B0 00 7F")
        #expect(recent.last?.command?.contains("crossfader") == true)
    }

    /// A loop too long for the rest of the track is cut short, and still known by what was asked for. A saved cue comes
    /// back exactly, with Quantize on too.
    @Test func aCutLoopAndASavedCueInTheFrame() async throws {
        let sr = 48_000, frames = 12 * sr
        var wav = Data("RIFF".utf8)
        func put<T: FixedWidthInteger>(_ v: T) { withUnsafeBytes(of: v.littleEndian) { wav.append(contentsOf: $0) } }
        put(UInt32(36 + frames * 4)); wav.append(Data("WAVEfmt ".utf8)); put(UInt32(16)); put(UInt16(1)); put(UInt16(2))
        put(UInt32(sr)); put(UInt32(sr * 4)); put(UInt16(4)); put(UInt16(16)); wav.append(Data("data".utf8)); put(UInt32(frames * 4))
        for i in 0..<frames { let v = Int16(i % 200) - 100; put(v); put(v) }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("summit-\(UUID().uuidString).wav")
        try wav.write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let e = try Engine(.null)
        _ = try await e.load(deck: 0, path: file.path, bpm: 120)
        try e.send(.loop(deck: 0, beats: 64))
        try await Task.sleep(for: .milliseconds(50))
        #expect(e.snapshot().a.loop?.beats == 16 && e.snapshot().a.loopAsked == 64)
        try e.send(.loop(deck: 0, beats: 4))
        try await Task.sleep(for: .milliseconds(50))
        #expect(e.snapshot().a.loop?.beats == 4 && e.snapshot().a.loopAsked == nil)
        try e.send(json: #"{"type":"quantize","deck":0,"on":true}"#)
        try e.send(json: #"{"type":"set_cue","deck":0,"seconds":1.13}"#)
        try await Task.sleep(for: .milliseconds(50))
        #expect(abs(e.snapshot().a.cuePoint - 1.13) < 1e-6 && abs(e.snapshot().a.position - 1.13) < 0.01)
    }

    @Test func loadTwoLibraryFilesPlayAndFramesMove() async throws {
        guard let mp3 = libraryFile("mp3"), let m4a = libraryFile("m4a") else {
            Issue.record("no mp3/m4a in the music library"); return
        }
        let e = try Engine(.null)
        try e.send(.masterVolume(0))
        try e.send(.headphoneVolume(0))
        let t0 = Date()
        let la = Task { try await e.load(deck: 0, path: mp3, bpm: 120) }   // [r32] not `async let`: the optimizer can break it ("freed pointer was not the last allocation")
        let lb = Task { try await e.load(deck: 1, path: m4a) }   // [r32] not `async let`: the optimizer can break it ("freed pointer was not the last allocation")
        let (a, b) = try await (la.value, lb.value)
        print("loaded both in \(Int(Date().timeIntervalSince(t0) * 1000)) ms (decode \(a.loadMs ?? -1) / \(b.loadMs ?? -1) ms)")
        #expect(a.status == .ready && b.status == .ready)
        #expect(a.duration > 10 && b.duration > 10)
        #expect(a.bpm == 120 && b.bpm == nil)

        let wa = try #require(e.waveform(deck: 0))
        #expect(wa.binsPerSecond == 150)
        #expect(abs(wa.duration - a.duration) < 0.1)
        #expect(wa.withUnsafeBins { $0.contains { $0 > 0 } })
        #expect(e.waveform(deck: 1) != nil)

        // A superseded load reports it.
        let gen0 = e.snapshot().a.loadGen
        try e.send(.play(deck: 0))
        try e.send(.play(deck: 1))
        try e.send(.pitch(deck: 1, value: 0.5))
        try await Task.sleep(for: .milliseconds(50))

        // Sample like a 120 Hz display: snapshots change frame to frame, positions advance at the
        // rate, extrapolation lands close to the next published position.
        var prev = e.snapshot()
        var moved = 0, newSeq = 0
        var maxPredErr = 0.0
        var smoother = PlayheadSmoother()
        var lastSmooth = -1.0, lastT = 0.0
        var maxStepErr = 0.0, backwards = 0
        for _ in 0..<60 {
            let target = CACurrentMediaTime() + 1.0 / 120
            // The smoothed playhead advances evenly: its step matches rate × elapsed display time.
            let s = smoother.position(prev.a, at: target)
            if lastSmooth >= 0 {
                if s < lastSmooth { backwards += 1 }
                maxStepErr = max(maxStepErr, abs((s - lastSmooth) - (target - lastT)))
            }
            lastSmooth = s; lastT = target
            let predicted = prev.a.position(at: target)
            try await Task.sleep(for: .milliseconds(8))
            let f = e.snapshot()
            if f.seq != prev.seq { newSeq += 1 }
            if f.a.position > prev.a.position && f.b.position > prev.b.position { moved += 1 }
            let actual = f.a.position(at: target)
            maxPredErr = max(maxPredErr, abs(predicted - actual))
            prev = f
        }
        print("frames: \(newSeq)/60 new seq, \(moved)/60 moved, max extrapolation error \(String(format: "%.2f", maxPredErr * 1000)) ms, smoothed step error \(String(format: "%.2f", maxStepErr * 1000)) ms, \(backwards) backwards")
        #expect(backwards == 0)
        #expect(newSeq >= 55)
        #expect(moved >= 55)
        #expect(maxPredErr < 0.006)
        let f = e.snapshot()
        #expect(f.a.isPlaying && f.b.isPlaying)
        #expect(abs(f.b.rate - 1.03) < 1e-9)
        #expect(f.b.effectiveBPM == nil)
        #expect(abs(f.a.effectiveBPM! - 120) < 1e-9)

        // Hot cue and loop show in the fast frame.
        try e.send(.hotcue(deck: 0, index: 0, action: .set, seconds: 1.25))
        try e.send(.loop(deck: 0, beats: 4))
        try await Task.sleep(for: .milliseconds(20))
        let g = e.snapshot().a
        #expect(g.hotcue(0) == 1.25)
        #expect(g.loop?.beats == 4)
        #expect(abs((g.loop!.end - g.loop!.start) - 2.0) < 0.01)

        try e.send(.eject(deck: 0))
        try await Task.sleep(for: .milliseconds(20))
        #expect(e.snapshot().a.status == .empty)
        #expect(e.snapshot().a.loadGen > gen0)
        #expect(e.waveform(deck: 0) == nil)

        // Load failure is reported with the decoder's message.
        await #expect(throws: EngineError.self) { try await e.load(deck: 0, path: "/nonexistent/track.mp3") }
    }

    @Test func coreMIDILinksAndListsPorts() throws {
        let e = try Engine(Engine.Config(output: .null, midiAutoconnect: true))
        let ports = e.midiPorts()
        print("MIDI ports: \(ports)")
        _ = try e.state().midi.connected
    }

    @Test func snapshotCost() throws {
        let e = try Engine(.null)
        var sink = 0.0
        let n = 1_000_000
        let t0 = DispatchTime.now().uptimeNanoseconds
        for _ in 0..<n { sink += e.snapshot().a.position(at: 0) }
        let per = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(n)
        let t1 = DispatchTime.now().uptimeNanoseconds
        for _ in 0..<2000 { sink += try e.state().time }
        let statePer = Double(DispatchTime.now().uptimeNanoseconds - t1) / 2000
        print("snapshot(): \(String(format: "%.0f", per)) ns/call; state(): \(String(format: "%.1f", statePer / 1000)) µs/call (\(sink > -1))")
        #expect(per < 5_000)
    }
}
