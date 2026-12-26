import AVFoundation
import Foundation

/// Plays the track (read-only) with a metronome click on the edited grid, sample-locked to it: the click is
/// rendered into a buffer from the grid's beats and started at the same audio time as the music, so what you
/// hear is exactly where the lines are. A grid edit while playing re-renders the click from the current spot.
/// Its own small AVAudioEngine, alive only while auditioning (nothing runs when the editor is closed).
@MainActor
final class GridEditorAudition {
    private(set) var engine: AVAudioEngine?
    /// [crashaudit] Tests: render offline (no audio device) instead of to the default output.
    /// [int] Offline (manual rendering: no audio hardware) in unit tests, and always under UI QA (SUMMIT_UIQA).
    nonisolated(unsafe) static var offlineForTests = false
    /// [swperf] Under UI QA nothing can turn it off: a unit test that set the flag back to false after itself let the next
    /// test in the same process open the real output.
    nonisolated static var offline: Bool { offlineForTests || uiqa }
    /// [r31] Only the app itself may open the output: unit tests run in parallel, so one restoring the flag above could
    /// have let another play aloud.
    nonisolated private static let uiqa = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil || Bundle.main.bundleURL.pathExtension != "app"
    private var music: AVAudioPlayerNode?
    private var click: AVAudioPlayerNode?
    private var file: AVAudioFile?
    private var path: String?
    private var startedAt: Double = 0
    private var beats: [GEBeat] = []
    private var metronome = true
    private(set) var playing = false
    private static let all = NSHashTable<GridEditorAudition>.weakObjects()

    /// This plays on the Mac's own output: never over a mix.
    static var blocked: Bool { PerformModel.shared.deckPlaying }
    /// A deck started: whatever is being listened to here stops.
    static func deckStarted() { for a in all.allObjects where a.playing { a.stop() } }

    init() { Self.all.add(self) }

    /// Track time now (seconds).
    var position: Double {
        guard playing, let music, let rt = music.lastRenderTime, let pt = music.playerTime(forNodeTime: rt), pt.sampleRate > 0 else { return startedAt }
        return startedAt + Double(pt.sampleTime) / pt.sampleRate
    }

    func play(path: String, from t: Double, beats: [GEBeat], metronome: Bool) {
        stop()
        guard !Self.blocked else { return }
        self.beats = beats
        self.metronome = metronome
        do {
            let f = try AVAudioFile(forReading: URL(fileURLWithPath: path))
            let e = AVAudioEngine()
            let m = AVAudioPlayerNode()
            let c = AVAudioPlayerNode()
            e.attach(m)
            e.attach(c)
            e.connect(m, to: e.mainMixerNode, format: f.processingFormat)
            let cf = AVAudioFormat(standardFormatWithSampleRate: f.processingFormat.sampleRate, channels: 2)!
            e.connect(c, to: e.mainMixerNode, format: cf)
            if Self.offline { try e.enableManualRenderingMode(.offline, format: cf, maximumFrameCount: 4096) }
            try e.start()
            engine = e; music = m; click = c; file = f; self.path = path
            start(at: t)
        } catch {
            stop()
        }
    }

    private func start(at t: Double) {
        guard let f = file, let m = music, let c = click, let e = engine else { return }
        // [crashaudit] AVAudioEngine stops itself when the output device changes (headphones, a controller, AirPods
        // plugged / unplugged); playing nodes on a stopped engine stays silent (older AVFoundation raised "player
        // started when engine not running"). Restart it, or stop auditioning.
        if !e.isRunning {
            do { try e.start() } catch { stop(); return }
        }
        let sr = f.processingFormat.sampleRate
        guard t.isFinite, sr > 0 else { return }
        let startFrame = AVAudioFramePosition(max(0, t) * sr)
        guard startFrame < f.length else { return }
        m.stop(); c.stop()
        m.scheduleSegment(f, startingFrame: startFrame, frameCount: AVAudioFrameCount(f.length - startFrame), at: nil)
        clicksTo = t; run += 1
        if metronome { scheduleClicks(sr); scheduleClicks(sr) }
        startedAt = t
        // start both on the same render cycle, a few ms ahead
        let when = AVAudioTime(hostTime: mach_absolute_time() + AVAudioTime.hostTime(forSeconds: 0.05))
        m.play(at: when)
        c.play(at: when)
        _ = e
        playing = true
    }

    /// [swperf] 30 s of clicks at a time, two ahead: one 90 s buffer was all there was, and the metronome went quiet there.
    static let clickSeconds = 30.0
    private(set) var clicksTo = 0.0
    private var run = 0
    private func scheduleClicks(_ sr: Double) {
        guard let c = click, let f = file, clicksTo < Double(f.length) / sr,
              let buf = clickBuffer(from: clicksTo, seconds: Self.clickSeconds, sampleRate: sr) else { return }
        clicksTo += Self.clickSeconds
        let r = run
        c.scheduleBuffer(buf, completionCallbackType: .dataConsumed) { _ in
            Task { @MainActor [weak self] in
                guard let self, self.run == r, self.playing else { return }   // stopped or moved since
                self.scheduleClicks(sr)
            }
        }
    }

    /// New grid / metronome while playing: restart from where we are (inaudible jump).
    func updateBeats(_ beats: [GEBeat], metronome: Bool) {
        self.beats = beats
        self.metronome = metronome
        if playing { start(at: position) }
    }

    /// [onebar] Jump while playing without rebuilding the engine (the Beat 1 checks loop four bars).
    func jump(to t: Double) { if playing { start(at: t) } }

    func stop() {
        music?.stop(); click?.stop(); engine?.stop()
        engine = nil; music = nil; click = nil; file = nil
        run += 1
        playing = false
    }

    /// Clicks for the beats in [t, t + seconds): 1.6 kHz on downbeats, 1 kHz on other beats, 25 ms each.
    private func clickBuffer(from t: Double, seconds: Double, sampleRate sr: Double) -> AVAudioPCMBuffer? {
        let n = AVAudioFrameCount(seconds * sr)
        guard let fmt = AVAudioFormat(standardFormatWithSampleRate: sr, channels: 2),
              let buf = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: n), let ch = buf.floatChannelData else { return nil }
        buf.frameLength = n
        for k in 0..<2 { memset(ch[k], 0, Int(n) * MemoryLayout<Float>.size) }
        let len = Int(0.025 * sr)
        for b in beats where b.t >= t - 0.0005 && b.t < t + seconds {
            let at = Int(((b.t - t) * sr).rounded())
            let f = b.b == 1 ? 1600.0 : 1000.0
            let amp: Float = b.b == 1 ? 0.5 : 0.3
            for i in 0..<len where at + i >= 0 && at + i < Int(n) {
                let env = Float(exp(-Double(i) / (0.006 * sr)))
                let v = amp * env * Float(sin(2 * .pi * f * Double(i) / sr))
                ch[0][at + i] += v
                ch[1][at + i] += v
            }
        }
        return buf
    }
}
