import Foundation
import simd

/// The Director's edit decision list, EDL v1 (perform/video/EDL.md; reference: perform/video/director/src/edl.rs).
/// The evaluators here are a port of `Shot::camera_at` and `Shot::show_ms_at` and match the reference vectors
/// (`Summit --video-check-camera`). Times are milliseconds, as in the file: **program time** (position in the
/// film) for cameras and transitions, **track time** for the lights.
struct SVREDL: Sendable {
    struct Look: Sendable, Equatable {
        /// Stops added to the exposure.
        var exposure: Float?
        /// Multipliers on the renderer's defaults.
        var haze: Float?
        var crowd: Float?
        var wetFloor: Float?
    }

    struct Transition: Sendable, Equatable {
        enum Kind: String, Sendable { case cut, match_cut, dissolve, flash_white, dip_black, whip, fade_in, fade_out }
        var kind = Kind.cut
        var durationMs: Double = 0
    }

    struct Key: Sendable {
        var u: Double
        var pos: SIMD3<Double>
        var lookAt: SIMD3<Double>
        var focal: Double
        var aperture: Double
        var focus: Double
        var roll: Double
    }

    struct TimingKey: Sendable { var t: Double; var u: Double; var rest: Bool }
    struct WarpKey: Sendable { var t: Double; var show: Double }

    struct Shake: Sendable {
        var posAmp: Double
        var rotAmpDeg: Double
        var freq: Double
        var phases: [Double]
    }

    /// The camera in the file's precision (the reference vectors are checked against this).
    struct Camera: Sendable {
        var pos: SIMD3<Double>, lookAt: SIMD3<Double>
        var focal: Double, aperture: Double, focus: Double, roll: Double

        var state: SVRCameraState {
            SVRCameraState(pos: SIMD3<Float>(pos), target: SIMD3<Float>(lookAt), focal: Float(focal), fstop: Float(aperture),
                           focus: Float(focus), roll: Float(roll))
        }
    }

    struct Shot: Sendable {
        var id: Int
        var name: String
        var outStart: Double, outEnd: Double
        var srcStart: Double, srcEnd: Double
        var section: String
        var rig: String
        var fixture: UInt32?
        var foregroundCrowd = false
        var shake: Shake?
        var spline = false
        var keys: [Key]
        var timing: [TimingKey]
        var showTime: [WarpKey] = []
        var transitionIn = Transition()
        var transitionOut = Transition()
        var look: Look?
        var why: String
        var duration: Double { outEnd - outStart }
    }

    struct AudioSegment: Sendable { var outStart: Double; var srcStart: Double; var srcEnd: Double; var fadeIn: Double; var fadeOut: Double }

    var version = 1
    /// Program length, ms.
    var durationMs: Double
    var aspect: Double = 16.0 / 9.0
    var look = Look()
    var shots: [Shot]
    var audio: [AudioSegment] = []
    var title: String?
    var style: String?

    /// Seconds of film.
    var duration: Double { durationMs / 1000 }

    /// Track-time range (ms) the film's lights come from.
    var sourceRange: ClosedRange<Double> {
        var lo = Double.infinity, hi = -Double.infinity
        for s in shots {
            lo = min(lo, s.srcStart, s.showTime.map(\.show).min() ?? s.srcStart)
            hi = max(hi, s.srcEnd, s.showTime.map(\.show).max() ?? s.srcEnd)
        }
        return lo.isFinite && hi >= lo ? lo...hi : 0...max(durationMs, 1)
    }

    // MARK: - evaluation (EDL.md section 4)

    /// Monotone cubic (Fritsch–Carlson) through the timing keys, clamped outside.
    static func timingU(_ keys: [TimingKey], _ t: Double) -> Double {
        let n = keys.count
        if n == 0 { return 0 }
        if n == 1 || t <= keys[0].t { return keys[0].u }
        if t >= keys[n - 1].t { return keys[n - 1].u }
        var i = 0
        while i + 2 < n && t >= keys[i + 1].t { i += 1 }
        func slope(_ j: Int) -> Double { (keys[j + 1].u - keys[j].u) / (keys[j + 1].t - keys[j].t) }
        func tangent(_ j: Int) -> Double {
            if keys[j].rest { return 0 }
            if j == 0 { return slope(0) }
            if j == n - 1 { return slope(n - 2) }
            let d0 = slope(j - 1), d1 = slope(j)
            if d0 * d1 <= 0 { return 0 }
            let h0 = keys[j].t - keys[j - 1].t, h1 = keys[j + 1].t - keys[j].t
            let w1 = 2 * h1 + h0, w2 = h1 + 2 * h0
            return (w1 + w2) / (w1 / d0 + w2 / d1)
        }
        let h = keys[i + 1].t - keys[i].t
        let x = (t - keys[i].t) / h
        let m0 = tangent(i), m1 = tangent(i + 1)
        let x2 = x * x, x3 = x * x * x
        let u = (2 * x3 - 3 * x2 + 1) * keys[i].u + (x3 - 2 * x2 + x) * h * m0 + (-2 * x3 + 3 * x2) * keys[i + 1].u + (x3 - x2) * h * m1
        return min(max(u, min(keys[i].u, keys[i + 1].u)), max(keys[i].u, keys[i + 1].u))
    }

    private static func catmull(_ p0: Double, _ p1: Double, _ p2: Double, _ p3: Double, _ s: Double) -> Double {
        0.5 * (2 * p1 + (-p0 + p2) * s + (2 * p0 - 5 * p1 + 4 * p2 - p3) * s * s + (-p0 + 3 * p1 - 3 * p2 + p3) * s * s * s)
    }

    /// The camera path at progress `u` (no shake).
    static func pathAt(_ keys: [Key], spline: Bool, _ u: Double) -> Camera {
        func cam(_ k: Key) -> Camera { Camera(pos: k.pos, lookAt: k.lookAt, focal: k.focal, aperture: k.aperture, focus: k.focus, roll: k.roll) }
        let n = keys.count
        if n == 1 || u <= keys[0].u { return cam(keys[0]) }
        if u >= keys[n - 1].u { return cam(keys[n - 1]) }
        var k = 0
        while k + 2 < n && u >= keys[k + 1].u { k += 1 }
        let a = keys[k], b = keys[k + 1]
        let s = min(max((u - a.u) / (b.u - a.u), 0), 1)
        var pos = a.pos + (b.pos - a.pos) * s, look = a.lookAt + (b.lookAt - a.lookAt) * s
        if spline {
            let p = keys[max(k - 1, 0)], q = keys[min(k + 2, n - 1)]
            for i in 0..<3 {
                pos[i] = catmull(p.pos[i], a.pos[i], b.pos[i], q.pos[i], s)
                look[i] = catmull(p.lookAt[i], a.lookAt[i], b.lookAt[i], q.lookAt[i], s)
            }
        }
        func l(_ x: Double, _ y: Double) -> Double { x + (y - x) * s }
        return Camera(pos: pos, lookAt: look, focal: l(a.focal, b.focal), aperture: l(a.aperture, b.aperture), focus: l(a.focus, b.focus), roll: l(a.roll, b.roll))
    }

    private static func shakeWave(_ freq: Double, _ phase: Double, _ tau: Double) -> Double {
        let w = 2 * Double.pi * freq * tau
        return (sin(w + phase) + 0.5 * sin(2.17 * w + 1.3 * phase + 1)) / 1.5
    }

    /// The camera of shot `i` at program time `tMs` (may lie outside the shot during a dissolve: the timing clamps,
    /// the shake goes on).
    func camera(shot i: Int, atMs t: Double) -> Camera {
        let s = shots[i]
        var c = Self.pathAt(s.keys, spline: s.spline, Self.timingU(s.timing, t))
        if let sh = s.shake, sh.phases.count >= 6 {
            let tau = t / 1000
            let reach = simd_length(c.lookAt - c.pos) * tan(sh.rotAmpDeg * .pi / 180)
            for k in 0..<3 {
                c.pos[k] += sh.posAmp * Self.shakeWave(sh.freq, sh.phases[k], tau)
                c.lookAt[k] += reach * Self.shakeWave(sh.freq, sh.phases[k + 3], tau)
            }
        }
        return c
    }

    /// Track time (ms) the light show is evaluated at, at program time `tMs` in shot `i` (speed ramps: the hang, the
    /// hyperlapse). Runs on at speed 1 outside the shot.
    func showMs(shot i: Int, atMs t: Double) -> Double {
        let s = shots[i], k = s.showTime
        if k.isEmpty { return s.srcStart + (t - s.outStart) }
        if t <= k[0].t { return k[0].show + (t - k[0].t) }
        let n = k.count
        if t >= k[n - 1].t { return k[n - 1].show + (t - k[n - 1].t) }
        var j = 0
        while j + 2 < n && t >= k[j + 1].t { j += 1 }
        let x = (t - k[j].t) / (k[j + 1].t - k[j].t)
        return k[j].show + (k[j + 1].show - k[j].show) * x
    }

    /// Index of the shot on screen at program time `tMs`.
    func shotIndex(atMs t: Double) -> Int {
        var lo = 0, hi = shots.count - 1
        while lo < hi {
            let m = (lo + hi + 1) / 2
            if shots[m].outStart <= t + 0.011 { lo = m } else { hi = m - 1 }
        }
        return lo
    }

    /// What one instant of the film is made of.
    struct Plan: Sendable {
        var shot: Int
        /// A second shot blended over the first (dissolve), with its weight 0…1.
        var over: (shot: Int, mix: Float)?
        /// Whip: blur length and image slide in frame widths (signed, along `whipDir`).
        var whipBlur: Float = 0
        var whipSlide: Float = 0
        var whipDir = SIMD2<Float>(1, 0)
        /// Flash-to-white 0…1.
        var flash: Float = 0
        /// Fade: 1 = picture, 0 = black.
        var fade: Float = 1
    }

    func plan(atMs t: Double, safe: Bool = false) -> Plan {
        let i = shotIndex(atMs: t)
        var p = Plan(shot: i)
        func sm(_ x: Double) -> Float { let c = Float(min(max(x, 0), 1)); return c * c * (3 - 2 * c) }
        // the cut into this shot (behind us) and the cut into the next (ahead)
        for (j, incoming) in [(i, true), (i + 1, false)] where j < shots.count {
            let tr = shots[j].transitionIn, T = shots[j].outStart
            let d = max(tr.durationMs, 0)
            switch tr.kind {
            case .cut, .match_cut, .fade_out: break
            case .dissolve:
                guard j > 0, d > 0, abs(t - T) < d / 2 else { break }
                let m = sm((t - (T - d / 2)) / d)
                p.over = incoming ? (j - 1, 1 - m) : (j, m)
            case .whip:
                guard j > 0 else { break }
                let dd = d > 0 ? d : 300
                guard abs(t - T) < dd / 2 else { break }
                let e = sm(1 - abs(t - T) / (dd / 2))
                p.whipBlur = 0.35 * e
                p.whipSlide = (incoming ? -1 : 1) * 0.6 * e * e
                // towards the incoming camera
                let a = camera(shot: j - 1, atMs: T).pos, b = camera(shot: j, atMs: T).pos
                p.whipDir = SIMD2(b.x >= a.x ? 1 : -1, 0)
            case .flash_white:
                let dd = d > 0 ? d : 400
                let before = dd * 0.25, after = dd * 0.75
                if !incoming, T - t < before {
                    let x = Float(1 - (T - t) / before); p.flash = max(p.flash, x * x)
                } else if incoming, t - T < after {
                    let x = Float(1 - (t - T) / after); p.flash = max(p.flash, x * x * x)
                }
            case .dip_black:
                let h = (d > 0 ? d : 400) / 2
                if abs(t - T) < h { p.fade = min(p.fade, sm(abs(t - T) / h)) }
            case .fade_in:
                if incoming, d > 0, t - T < d { p.fade = min(p.fade, sm((t - T) / d)) }
            }
        }
        if let last = shots.last, last.transitionOut.kind == .fade_out, last.transitionOut.durationMs > 0 {
            let d = last.transitionOut.durationMs
            if last.outEnd - t < d { p.fade = min(p.fade, sm((last.outEnd - t) / d)) }
        }
        if safe { p.flash *= 0.4 }
        return p
    }

    func look(shot i: Int) -> Look { shots[i].look ?? look }
}

// MARK: - decoding

extension SVREDL {
    static func load(path: String) throws -> SVREDL {
        let d: Data
        do { d = try Data(contentsOf: URL(fileURLWithPath: path)) } catch { throw SVRError.edl("\(path): \(error.localizedDescription)") }
        return try decode(d)
    }

    static func decode(_ data: Data) throws -> SVREDL {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw SVRError.edl("not a JSON object") }
        let version = (root["edl_version"] as? NSNumber)?.intValue ?? 0
        guard version == 1 else { throw SVRError.edl("edl_version \(version) is not supported (this renderer reads version 1)") }
        guard let rawShots = root["shots"] as? [[String: Any]], !rawShots.isEmpty else { throw SVRError.edl("no shots") }
        func num(_ v: Any?) -> Double? { (v as? NSNumber)?.doubleValue }
        func vec3(_ v: Any?) -> SIMD3<Double>? {
            guard let a = v as? [Any], a.count == 3 else { return nil }
            let f = a.compactMap { ($0 as? NSNumber)?.doubleValue }
            return f.count == 3 ? SIMD3(f[0], f[1], f[2]) : nil
        }
        func look(_ v: Any?) -> Look? {
            guard let o = v as? [String: Any] else { return nil }
            return Look(exposure: num(o["exposure"]).map(Float.init), haze: num(o["haze"]).map(Float.init),
                        crowd: num(o["crowd"]).map(Float.init), wetFloor: num(o["wet_floor"]).map(Float.init))
        }
        func transition(_ v: Any?) -> Transition {
            guard let o = v as? [String: Any], let k = (o["kind"] as? String).flatMap(Transition.Kind.init(rawValue:)) else { return Transition() }
            return Transition(kind: k, durationMs: num(o["duration_ms"]) ?? 0)
        }
        var shots: [Shot] = []
        for (n, o) in rawShots.enumerated() {
            func need(_ k: String) throws -> Double {
                guard let x = num(o[k]) else { throw SVRError.edl("shot \(n): \(k) missing") }
                return x
            }
            let os = try need("out_start_ms"), oe = try need("out_end_ms")
            guard oe > os else { throw SVRError.edl("shot \(n): out_end_ms must be after out_start_ms") }
            let ss = num(o["src_start_ms"]) ?? os, se = num(o["src_end_ms"]) ?? (ss + oe - os)
            guard let rawKeys = o["keys"] as? [[String: Any]], !rawKeys.isEmpty else { throw SVRError.edl("shot \(n): no keys") }
            var keys: [Key] = []
            for (ki, k) in rawKeys.enumerated() {
                guard let pos = vec3(k["pos"]), let la = vec3(k["look_at"]) else { throw SVRError.edl("shot \(n) key \(ki): pos and look_at are required") }
                let focal = min(max(num(k["focal_mm"]) ?? 28, 6), 1200)
                keys.append(Key(u: num(k["u"]) ?? (rawKeys.count > 1 ? Double(ki) / Double(rawKeys.count - 1) : 0), pos: pos, lookAt: la, focal: focal,
                                aperture: min(max(num(k["aperture"]) ?? 2.8, 0.7), 64), focus: max(num(k["focus_m"]) ?? simd_length(la - pos), 0.1),
                                roll: num(k["roll_deg"]) ?? 0))
            }
            var timing: [TimingKey] = []
            for k in (o["timing"] as? [[String: Any]]) ?? [] {
                if let t = num(k["t_ms"]), let u = num(k["u"]) { timing.append(TimingKey(t: t, u: u, rest: (k["rest"] as? Bool) ?? false)) }
            }
            if timing.isEmpty { timing = [TimingKey(t: os, u: 0, rest: false), TimingKey(t: oe, u: 1, rest: false)] }
            let rig = o["rig"] as? [String: Any] ?? [:]
            var s = Shot(id: (o["id"] as? NSNumber)?.intValue ?? n + 1, name: o["name"] as? String ?? "", outStart: os, outEnd: oe, srcStart: ss, srcEnd: se,
                         section: o["section"] as? String ?? "", rig: rig["kind"] as? String ?? "static", keys: keys, timing: timing, why: o["why"] as? String ?? "")
            s.fixture = (rig["fixture"] as? NSNumber)?.uint32Value
            s.foregroundCrowd = (rig["foreground"] as? String) == "crowd"
            if let sh = rig["shake"] as? [String: Any] {
                let ph = (sh["phases"] as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } ?? []
                if ph.count >= 6 {
                    s.shake = Shake(posAmp: num(sh["pos_amp_m"]) ?? 0, rotAmpDeg: num(sh["rot_amp_deg"]) ?? 0, freq: num(sh["freq_hz"]) ?? 1, phases: ph)
                }
            }
            s.spline = (o["path"] as? String) == "spline"
            for k in (o["show_time"] as? [[String: Any]]) ?? [] {
                if let t = num(k["t_ms"]), let m = num(k["show_ms"]) { s.showTime.append(WarpKey(t: t, show: m)) }
            }
            s.transitionIn = transition(o["transition_in"])
            s.transitionOut = transition(o["transition_out"])
            s.look = look(o["look"])
            shots.append(s)
        }
        shots.sort { $0.outStart < $1.outStart }
        let program = root["program"] as? [String: Any] ?? [:]
        var edl = SVREDL(durationMs: num(program["duration_ms"]) ?? shots.last!.outEnd, shots: shots)
        if let a = num(program["aspect"]), a > 0.2 { edl.aspect = a }
        for seg in (program["audio"] as? [[String: Any]]) ?? [] {
            if let o = num(seg["out_start_ms"]), let a = num(seg["src_start_ms"]), let b = num(seg["src_end_ms"]) {
                edl.audio.append(AudioSegment(outStart: o, srcStart: a, srcEnd: b, fadeIn: num(seg["fade_in_ms"]) ?? 0, fadeOut: num(seg["fade_out_ms"]) ?? 0))
            }
        }
        edl.look = look(root["look"]) ?? Look()
        edl.title = (root["track"] as? [String: Any])?["title"] as? String
        edl.style = (root["generator"] as? [String: Any])?["style"] as? String
        return edl
    }

    /// A simple reel for tests and stills without a Director EDL: one shot per two bars, cycling through vantage
    /// points and every transition. `start` = track time of the first frame (seconds). Deterministic.
    static func testReel(duration: Double, bpm: Double, start: Double = 0) -> SVREDL {
        let bar = 240_000 / max(bpm, 40)
        let len = bar * 2
        typealias K = (SIMD3<Double>, SIMD3<Double>, Double, Double)
        let moves: [(String, K, K, Transition.Kind, Bool)] = [
            ("crane-rise", (SIMD3(-0.4, 2.3, 11.5), SIMD3(0, 1.7, 1.0), 24, 2.8), (SIMD3(0.6, 3.7, 13.0), SIMD3(0, 2.0, 1.0), 26, 2.8), .fade_in, false),
            ("low-floor-push", (SIMD3(-3.4, 0.2, 3.3), SIMD3(-0.3, 1.3, 1.2), 18, 2.0), (SIMD3(-1.2, 0.24, 3.2), SIMD3(0.5, 1.6, 1.2), 18, 2.0), .dissolve, false),
            ("crowd-pov", (SIMD3(1.6, 1.72, 8.6), SIMD3(0.2, 2.1, 1.5), 35, 1.8), (SIMD3(1.1, 1.74, 7.9), SIMD3(-0.2, 2.2, 1.5), 35, 1.8), .cut, true),
            ("side-track", (SIMD3(-7.6, 1.5, 4.6), SIMD3(-1.0, 1.9, 1.6), 32, 2.4), (SIMD3(-7.2, 1.7, 1.2), SIMD3(0.5, 2.0, 1.8), 32, 2.4), .whip, false),
            ("dj-reverse", (SIMD3(-1.4, 2.3, -2.6), SIMD3(0.4, 1.2, 6.0), 18, 3.2), (SIMD3(1.4, 2.5, -2.6), SIMD3(-0.4, 1.2, 6.0), 18, 3.2), .flash_white, false),
            ("top-orbit", (SIMD3(-4.5, 4.4, 6.5), SIMD3(0, 0.6, 1.8), 22, 4.0), (SIMD3(4.5, 4.4, 6.5), SIMD3(0, 0.6, 1.8), 22, 4.0), .dissolve, false),
            ("tele-detail", (SIMD3(5.2, 2.5, 9.5), SIMD3(-2.0, 0.6, 1.9), 135, 2.0), (SIMD3(5.6, 2.5, 9.5), SIMD3(2.5, 0.8, 1.9), 135, 2.0), .dip_black, false),
            ("wide-hero", (SIMD3(0, 2.7, 15.2), SIMD3(0, 2.0, 1.0), 21, 4.0), (SIMD3(0, 2.4, 11.5), SIMD3(0, 2.0, 1.0), 21, 4.0), .cut, false),
        ]
        var shots: [Shot] = []
        let total = duration * 1000, src0 = start * 1000
        var t = 0.0, n = 0
        while t < total - 1e-6 {
            let m = moves[n % moves.count]
            let end = min(t + len, total)
            func key(_ u: Double, _ k: K) -> Key { Key(u: u, pos: k.0, lookAt: k.1, focal: k.2, aperture: k.3, focus: simd_length(k.1 - k.0), roll: 0) }
            var s = Shot(id: n + 1, name: m.0, outStart: t, outEnd: end, srcStart: src0 + t, srcEnd: src0 + end, section: "", rig: m.4 ? "handheld" : "dolly",
                         keys: [key(0, m.1), key(1, m.2)],
                         timing: [TimingKey(t: t, u: 0, rest: true), TimingKey(t: (t + end) / 2, u: 0.5, rest: false), TimingKey(t: end, u: 1, rest: true)],
                         why: "test reel: \(m.0)")
            let d: Double = m.3 == .dissolve ? bar / 2 : m.3 == .whip ? 300 : m.3 == .flash_white ? 400 : m.3 == .dip_black ? 500 : m.3 == .fade_in ? 800 : 0
            s.transitionIn = Transition(kind: n == 0 ? .fade_in : (m.3 == .fade_in ? .cut : m.3), durationMs: n == 0 ? 800 : d)
            if m.4 { s.shake = Shake(posAmp: 0.04, rotAmpDeg: 0.6, freq: 2.6, phases: [0.3, 1.9, 4.1, 2.2, 5.0, 0.7]) }
            if let prev = shots.indices.last { shots[prev].transitionOut = s.transitionIn }
            shots.append(s)
            t = end; n += 1
        }
        return SVREDL(durationMs: total, shots: shots, title: "test reel")
    }
}
