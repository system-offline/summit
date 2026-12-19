import Foundation

/// A synthetic track for UI tests: 16-bit stereo WAV, a 120 BPM kick (decaying 60 Hz thump) over a quiet tone, so the
/// engine decodes it, draws a waveform with beats, and nothing from the user's music library is touched.
enum TestAudio {
    static func wav(seconds: Double = 90, bpm: Double = 120) -> String {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-uiqa", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("kick-\(Int(bpm))-\(Int(seconds)).wav")
        if FileManager.default.fileExists(atPath: url.path) { return url.path }
        let sr = 44100, n = Int(seconds * Double(sr)), beat = 60 / bpm
        var pcm = Data(capacity: n * 4)
        for i in 0..<n {
            let t = Double(i) / Double(sr)
            let ph = t.truncatingRemainder(dividingBy: beat)
            let kick = sin(2 * .pi * 60 * ph) * exp(-ph * 18) * 0.8
            let tone = sin(2 * .pi * 440 * t) * 0.05
            let v = Int16(max(-1, min(1, kick + tone)) * 32000)
            withUnsafeBytes(of: v.littleEndian) { pcm.append(contentsOf: $0); pcm.append(contentsOf: $0) }
        }
        var h = Data()
        func u32(_ x: UInt32) { withUnsafeBytes(of: x.littleEndian) { h.append(contentsOf: $0) } }
        func u16(_ x: UInt16) { withUnsafeBytes(of: x.littleEndian) { h.append(contentsOf: $0) } }
        h.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + pcm.count)); h.append(contentsOf: Array("WAVE".utf8))
        h.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(2); u32(UInt32(sr)); u32(UInt32(sr * 4)); u16(4); u16(16)
        h.append(contentsOf: Array("data".utf8)); u32(UInt32(pcm.count))
        try? (h + pcm).write(to: url)
        return url.path
    }
}
