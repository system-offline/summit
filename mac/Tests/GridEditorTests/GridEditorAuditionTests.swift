import AVFoundation
import Foundation
import Testing
@testable import Summit

/// [crashaudit] The output device changed while auditioning (headphones / a controller / AirPods plugged or
/// unplugged): AVAudioEngine stops itself, and the next grid edit or metronome toggle called AVAudioPlayerNode.play
/// on the stopped engine. On macOS 15 that is silent (audition just goes quiet); older AVFoundation raised "player
/// started when engine not running". Now the engine is restarted first. Offline rendering: no audio device.
@MainActor
@Test func auditionSurvivesTheEngineStoppingUnderIt() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ge-aud-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let wav = dir.appendingPathComponent("t.wav")
    try writeSynthWAV(wav)
    let was = GridEditorAudition.offlineForTests
    GridEditorAudition.offlineForTests = true
    defer { GridEditorAudition.offlineForTests = was }
    let a = GridEditorAudition()
    let beats = (0..<64).map { GEBeat(t: 0.25 + Double($0) * 60 / 128, b: $0 % 4 + 1) }
    a.play(path: wav.path, from: 1, beats: beats, metronome: true)
    #expect(a.playing)
    a.engine?.stop()                                   // what a device change does to the engine
    a.updateBeats(beats, metronome: false)
    #expect(a.engine?.isRunning == true, "audition stayed silent after the engine stopped")   // failed before the fix
    a.engine?.stop()
    a.updateBeats(beats, metronome: true)
    a.stop()
    #expect(!a.playing)
}

/// [r31] No test process may ever play aloud, whatever a parallel test does with the flag.
@MainActor @Test func testsNeverOpenTheRealOutput() {
    let was = GridEditorAudition.offlineForTests
    GridEditorAudition.offlineForTests = false
    defer { GridEditorAudition.offlineForTests = was }
    #expect(GridEditorAudition.offline)
}
