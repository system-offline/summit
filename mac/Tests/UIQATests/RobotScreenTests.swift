import AppKit
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// The robot DJ at the Perform screen: random clicks on the keys, pads and faders that are really on screen (mouse
/// events through the window, so a key under something else counts as broken), then what the screen says is compared
/// with the engine's own frame, past `PerformModel`. The engine's own robots are in perform/engine/tests/robot_*.rs.
///   ROBOT_SEED=7 ROBOT_RUNS=6 ROBOT_PRESSES=60 scripts/uiqa.sh --filter RobotScreenTests
extension UIQA {
@MainActor @Suite(.serialized) struct RobotScreenTests {
    struct Rng { var s: UInt64
        mutating func next() -> UInt64 { s &+= 0x9E37_79B9_7F4A_7C15; var z = s; z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9; z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB; return z ^ (z >> 31) }
        mutating func below(_ n: Int) -> Int { Int(next() % UInt64(n)) }
        mutating func unit() -> Double { Double(next() % 100_000) / 100_000 }
    }

    /// Tracks of different tempos, and the cues saved for each.
    final class Tracks: LocalRoutes, @unchecked Sendable {
        static let bpms = [120.0, 124, 128, 96]
        let wavs = Tracks.bpms.map { TestAudio.wav(seconds: 90, bpm: $0) }
        private let lock = NSLock()
        private var cues: [String: PerformCues] = [:]
        func respond(_ method: String, _ path: String, query: [String: String], body: Data?) async throws -> Data? {
            let id = String(path.split(separator: "/").last ?? "")
            guard let i = Int(id.dropFirst()), i < wavs.count else { throw SummitError.http(status: 404, detail: nil) }
            if path.contains("/perform/track/") {
                let c = lock.withLock { cues[id] } ?? PerformCues(cuePoint: nil, hotcues: Array(repeating: nil, count: 8), memory: [])
                let hot = String(decoding: try JSONEncoder().encode(c.hotcues), as: UTF8.self)
                return Data(#"{"id":"\#(id)","path":"\#(wavs[i])","exists":true,"bpm":\#(Self.bpms[i]),"key":"8A","cue_point":\#(c.cuePoint.map { "\($0)" } ?? "null"),"hotcues":\#(hot),"memory":\#(c.memory ?? [])}"#.utf8)
            }
            if path.contains("/perform/cues/"), let body {
                let c = try JSONDecoder().decode(PerformCues.self, from: body)
                lock.withLock { cues[id] = c }
                return try JSONEncoder().encode(c)
            }
            throw SummitError.http(status: 404, detail: nil)
        }
    }

    /// A view's private part, by name.
    static func part<T>(_ o: Any, _ name: String, _ t: T.Type = T.self) -> T? {
        Mirror(reflecting: o).children.first { $0.label == name }?.value as? T
    }

    @MainActor final class Robot {
        let h: UIHost, m: PerformModel
        var rng: Rng
        var trail: [String] = [], found: [String: String] = [:], asked: [String: Int] = [:]
        /// The pads each track had when it was last seen on a deck.
        var pads: [String: [Double?]] = [:]
        var last: (Int, String)?
        /// A fader or knob was moved: the screen keeps it where the hand left it for 0.45 s.
        var moved = false
        init(_ h: UIHost, _ m: PerformModel, seed: UInt64) { self.h = h; self.m = m; rng = Rng(s: seed) }

        var decks: [PKDeckView] { PerformSetTests.find(h.window.contentView, PKDeckView.self).filter { Self.shown($0) }.sorted { $0.d < $1.d } }
        var truth: EngineFrame { m.engine!.snapshot() }
        func volume(_ d: Int) -> PerformLiveFaderView? {
            PerformSetTests.find(h.window.contentView, PKChannelFader.self).first { $0.d == d && Self.shown($0) }.flatMap { PerformSetTests.find($0, PerformLiveFaderView.self).first }
        }
        static func shown(_ v: NSView) -> Bool {
            v.window != nil && !v.isHiddenOrVeiled && v.bounds.width > 1 && v.bounds.height > 1
        }
        func check(_ rule: String, _ ok: Bool, _ detail: @autoclosure () -> String) {
            asked[rule, default: 0] += 1
            if !ok, found[rule] == nil { found[rule] = detail() + "\n      " + trail.suffix(8).joined(separator: "\n      ") }
        }

        // MARK: the mouse

        func mouse(_ t: NSEvent.EventType, _ p: CGPoint, _ mods: NSEvent.ModifierFlags = []) {
            guard let e = NSEvent.mouseEvent(with: t, location: p, modifierFlags: mods, timestamp: ProcessInfo.processInfo.systemUptime,
                                             windowNumber: h.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return }
            h.window.sendEvent(e)
        }
        /// The middle of `v`, if a click there reaches it.
        func reach(_ v: NSView, _ what: String) -> CGPoint? {
            let p = v.convert(CGPoint(x: v.bounds.midX, y: v.bounds.midY), to: nil)
            guard let c = h.window.contentView else { return nil }
            let hit = c.hitTest(c.superview?.convert(p, from: nil) ?? p)
            let ok = hit.map { $0 === v || $0.isDescendant(of: v) } ?? false
            check("a key on screen can be clicked", ok, "\(what) at \(p): the click goes to \(hit.map { "\(type(of: $0))" } ?? "nothing")")
            return ok ? p : nil
        }
        func click(_ v: NSView, _ what: String, _ mods: NSEvent.ModifierFlags = [], hold: Double = 0.02) -> Bool {
            guard let p = reach(v, what) else { return false }
            trail.append("\(what)\(mods.contains(.shift) ? " + Shift" : "")")
            mouse(.leftMouseDown, p, mods); h.pump(hold); mouse(.leftMouseUp, p, mods)
            return true
        }

        // MARK: presses, and what each has to do

        static let keys = ["playKey", "syncKey", "tMaster", "fMaster", "tQKey", "qKey", "slipKey", "pflKey", "lockIcon", "lockWord", "exitKey", "jumpBack", "jumpFwd", "jumpSize", "cueKey", "tResetKey",
                           "slimSlipKey", "slimQKey", "slimMTKey", "slimRstKey", "slimLoopKey"]

        /// Lets the app run: its display, and what waits for the main queue (loads, saves), which a pump alone holds up.
        func run(_ seconds: Double) async {
            let end = Date().addingTimeInterval(seconds)
            repeat { h.pump(0.02); await Task.yield(); try? await Task.sleep(for: .milliseconds(3)) } while Date() < end
        }

        /// Presses faster than the app answers: only where it all ends up is judged.
        func burst() async {
            let ds = decks, n = 2 + rng.below(5)
            trail.append("quickly:")
            moved = true
            for _ in 0..<n where !ds.isEmpty {
                let v = ds[rng.below(min(ds.count, 2))], L = performDeckLetter(v.d), i = rng.below(8)
                var k: NSView?, name = ""
                switch rng.below(10) {
                case 0..<6: name = Self.keys[rng.below(Self.keys.count)]; k = part(v, name) as PKKey?
                case 6, 7: name = "loop \(1 << (i % 4))"; k = (part(v, "loopKeys") as [PKKey]?)?[i % 4]
                default: name = "pad \(performPadLetter(i))"; k = (part(v, "pads") as [PKPad]?)?[i]
                }
                guard let k, Self.shown(k) else { continue }
                _ = click(k, "\(L) \(name)", hold: rng.below(3) == 0 ? 0.03 : 0)
                if rng.below(2) == 0 { await run(0.01 + rng.unit() * 0.06) }
            }
        }

        /// A drag of the tempo fader by its cap, or of an EQ / filter / gain knob.
        func turn(_ d: Int) async {
            let L = performDeckLetter(d), H = h.host.bounds.height, x = truth.deck(d)
            let hand = PerformDragTests.Hand(h: h)
            moved = true
            if rng.below(2) == 0, let v = decks.first(where: { $0.d == d }), let f: PerformLiveFaderView = part(v, "fader"), Self.shown(f), let cap: CALayer = part(f, "cap") {
                let p = f.convert(CGPoint(x: f.bounds.midX, y: cap.frame.midY), to: nil), to = -0.9 + 1.8 * rng.unit()
                let q = f.convert(CGPoint(x: f.bounds.midX, y: (1 + to) / 2 * f.bounds.height), to: nil)
                let led = m.syncLeader(of: d) != nil, waits = m.decks.knobs(d).peekPitchPickup()
                trail.append(String(format: "%@ tempo fader to %.2f%@", L, to, led ? " (synced)" : waits ? " (waiting to take over)" : ""))
                hand.hold(PerformDragTests.line(CGPoint(x: p.x, y: H - p.y), CGVector(dx: 0, dy: p.y - q.y), 10))
                await run(0.15)
                let y = truth.deck(d)
                if led { check("a synced deck's tempo fader does nothing", abs(y.pitch - x.pitch) < 0.05, "deck \(L) went from \(x.pitch) to \(y.pitch)") }
                else if !waits { check("the tempo fader does what it says", abs(y.pitch - to) < 0.05, "deck \(L) tempo at \(y.pitch), dragged to \(to)") }
                return
            }
            let ks = PerformSetTests.find(h.window.contentView, PKMixerView.self).filter { Self.shown($0) }.flatMap { v in ((part(v, "knobs") as [[PKKnobCell]]?) ?? []).enumerated().map { (v.pair * 2 + $0.offset, $0.element) } }
            guard let cells = ks.first(where: { $0.0 == d })?.1, let c = Optional(cells[rng.below(3)]), Self.shown(c), let p = reach(c.knob, "\(L) knob") else { return }
            trail.append("\(L) an EQ knob")
            hand.hold(PerformDragTests.line(CGPoint(x: p.x, y: H - p.y), CGVector(dx: 0, dy: (rng.unit() - 0.5) * 160), 8))
            await run(0.05)
        }
        func load(_ id: String, _ d: Int) async {
            let L = performDeckLetter(d), gen = truth.deck(d).loadGen
            for e in 0..<PerformModel.maxDecks { if let t = m.trackIDs[e], truth.deck(e).isLoaded { pads[t] = truth.deck(e).hotcues } }
            trail.append("\(L) load \(id)")
            m.load(id, deck: d, announce: false)
            let end = Date().addingTimeInterval(4)
            while !(m.trackIDs[d] == id && m.loadingIDs[d] == nil && m.decks[d].loaded && truth.deck(d).loadGen != gen), Date() < end { await run(0.03) }
            await run(0.2)
            let b = truth.deck(d), now: [Double?] = b.hotcues
            check("a load puts the track on the deck", b.isLoaded && m.trackIDs[d] == id, "deck \(L) has \(m.trackIDs[d] ?? "nothing")")
            guard let was = pads[id] else { return }
            let same = (0..<8).allSatisfy { (k: Int) -> Bool in
                guard let p = was[k], let q = now[k] else { return was[k] == nil && now[k] == nil }
                return abs(p - q) < 0.002
            }
            check("a track comes back with its pads", same, "\(id) had \(was), has \(now)")
        }
        func part<T>(_ o: Any, _ name: String) -> T? { RobotScreenTests.part(o, name, T.self) }

        func press() async {
            switch rng.below(10) { case 0..<3: await burst(); return; case 3: await turn(rng.below(2)); return; default: break }
            let ds = decks
            guard !ds.isEmpty else { return check("the decks are on screen", false, "none") }
            let v = ds[rng.below(ds.count)], d = v.d, L = performDeckLetter(d)
            let a = truth, x = a.deck(d)
            var expect: ((EngineFrame) -> (Bool, String)?)?
            var did = false, name = ""
            let r = rng.below(100)
            if r < 52 {
                // A key that is there and mostly one that works; often the last one again (off after on); a deck that
                // stands is mostly started: little can go wrong on one.
                let there = Self.keys.filter { n in (part(v, n) as PKKey?).map { Self.shown($0) && ($0.face.enabled || rng.below(8) == 0) } ?? false }
                guard !there.isEmpty else { return }
                name = there[rng.below(there.count)]
                if let l = last, l.0 == d, there.contains(l.1), rng.below(3) == 0 { name = l.1 }
                if x.isLoaded, !x.isPlaying, rng.below(3) > 0 { name = "playKey" }
                last = (d, name)
                moved = moved || name.hasSuffix("esetKey") || name == "slimRstKey"
                guard let k: PKKey = part(v, name), Self.shown(k) else { return }
                let on = k.face.enabled
                did = click(k, "\(L) \(name)\(on ? "" : " (off)")", hold: name == "cueKey" ? 0.02 + rng.unit() * 0.3 : 0.02)
                if !on { expect = { b in let y = b.deck(d); let same: Bool = y.isPlaying == x.isPlaying && y.synced == x.synced; return (same || x.isPlaying, "a greyed key did something") } }
                else {
                    switch name {
                    case "playKey": expect = { ($0.deck(d).isPlaying != x.isPlaying, "playing stayed \(x.isPlaying)") }
                    case "syncKey": expect = { ($0.deck(d).synced != x.synced, "synced stayed \(x.synced)") }
                    case "tMaster", "fMaster": expect = { ($0.deck(d).isMaster, "isn't master") }
                    case "tQKey", "qKey", "slimQKey": expect = { ($0.deck(d).quantize != x.quantize, "Q stayed \(x.quantize)") }
                    case "slipKey", "slimSlipKey": expect = { ($0.deck(d).slip != x.slip, "slip stayed \(x.slip)") }
                    case "pflKey": expect = { ($0.deck(d).pfl != x.pfl, "headphones stayed \(x.pfl)") }
                    case "lockIcon", "lockWord", "slimMTKey": expect = { ($0.deck(d).keylock != x.keylock, "keylock stayed \(x.keylock)") }
                    case "exitKey", "slimLoopKey": expect = { ($0.deck(d).loop == nil, "still loops") }
                    case "tResetKey", "slimRstKey": expect = { (abs($0.deck(d).pitch) < 1e-6, "tempo at \($0.deck(d).pitch)") }
                    case "cueKey": expect = x.isPlaying ? { (!$0.deck(d).isPlaying, "still plays") } : nil
                    default: break
                    }
                }
            } else if r < 64 {
                guard let ks: [PKKey] = part(v, "loopKeys") else { return }
                let i = rng.below(4), b = [1.0, 2, 4, 8][i], k = ks[i]
                guard Self.shown(k) else { return }
                let on = k.face.enabled, lit = k.face.lit
                name = "loop"
                did = click(k, "\(L) loop \(Int(b))\(lit ? " (lit)" : "")")
                if on {
                    expect = { (f: EngineFrame) -> (Bool, String)? in
                        let l = f.deck(d).loop, asked: Double? = f.deck(d).loopAsked
                        if lit { return (l == nil, "a lit loop key left the loop on") }
                        return (l?.beats == b || asked == b, "loops \(l?.beats ?? 0) beats")
                    }
                }
            } else if r < 78 {
                guard let ps: [PKPad] = part(v, "pads") else { return }
                let i = rng.below(8), p = ps[i], clear = rng.below(4) == 0
                guard Self.shown(p) else { return }
                name = "pad"
                did = click(p, "\(L) pad \(performPadLetter(i))", clear ? .shift : [])
                if x.isLoaded {
                    let was = x.hotcue(i)
                    expect = { (f: EngineFrame) -> (Bool, String)? in
                        let n: Double? = f.deck(d).hotcue(i)
                        guard let was else { return (n != nil, "an empty pad stayed empty") }
                        if clear { return (n == nil, "Shift left the pad set") }
                        return (n == was, "a pad moved from \(was) to \(n ?? -1)")
                    }
                }
            } else if r < 87 {
                name = "fader"
                moved = true
                guard let f = volume(d), let p = reach(f, "\(L) volume") else { return }
                // (A press beside the cap puts it there; the drag goes on from it.)
                let to = 0.05 + 0.9 * rng.unit(), H = h.host.bounds.height
                let q = f.convert(CGPoint(x: f.bounds.midX, y: (1 - to) * f.bounds.height), to: nil)
                trail.append("\(L) volume to \(Int(to * 100))%")
                PerformDragTests.Hand(h: h).hold(PerformDragTests.line(CGPoint(x: p.x, y: H - p.y), CGVector(dx: 0, dy: p.y - q.y), 8))
                h.pump(0.05)
                did = true
                expect = { (abs($0.deck(d).volume - to) < 0.1, "volume \($0.deck(d).volume), dragged to \(to)") }
            } else {
                name = "load"
                if x.isPlaying, rng.below(2) == 0, let k: PKKey = part(v, "playKey"), Self.shown(k) { _ = click(k, "\(L) stop"); await run(0.2) }
                let free = (0..<Tracks.bpms.count).map { "t\($0)" }.filter { !m.trackIDs.contains($0) }
                guard !truth.deck(d).isPlaying, !free.isEmpty else { return }
                // Often straight back to the track before: the pads just set on it must have been kept.
                let back = m.trackIDs[d].flatMap { rng.below(2) == 0 ? $0 : nil }
                for id in [free[rng.below(free.count)], back].compactMap({ $0 }) { await load(id, d) }
            }
            await run(0.12 + rng.unit() * 0.15)
            guard did || name == "load" else { return }
            let b = truth
            if let (ok, why) = expect?(b) { check("\(name) does what it says", ok, "deck \(L): \(why)") }
            // A press on one deck leaves the others' own settings alone.
            for e in ds.map(\.d) where e != d {
                let p = a.deck(e), q = b.deck(e)
                var same: Bool = p.isPlaying == q.isPlaying && p.slip == q.slip && p.keylock == q.keylock && p.synced == q.synced
                if p.volume != q.volume || p.loadGen != q.loadGen || p.hotcues != q.hotcues { same = false }
                if (p.loop == nil) != (q.loop == nil) { same = false }
                check("other decks are left alone", same,
                      "\(name) on \(L) changed deck \(performDeckLetter(e))")
            }
        }

        // MARK: what the screen says

        func look() async {
            await run(moved ? 0.47 : 0.1)   // (a moved control is shown where the hand left it for 0.45 s)
            moved = false
            for v in decks { look(v) }
            let f = truth
            for v in PerformSetTests.find(h.window.contentView, PKMixerView.self) where Self.shown(v) {
                for (side, cells) in ((part(v, "knobs") as [[PKKnobCell]]?) ?? []).enumerated() {
                    let d = v.pair * 2 + side, x = f.deck(d)
                    for (c, want) in zip(cells, [x.eqHigh, x.eqMid, x.eqLow]) where Self.shown(c) {
                        let says = c.knob.accessibilityValue() as? String ?? "", w = PerfS.eqDB(want, isolator: AudioOutputModel.shared.eqIsolator)
                        check("the EQ knobs' numbers", w.hasPrefix(says) && !says.isEmpty, "deck \(performDeckLetter(d)) shows \(says), engine \(w)")
                    }
                }
            }
            for d in 0..<PerformModel.maxDecks { if let id = m.trackIDs[d], truth.deck(d).isLoaded { pads[id] = truth.deck(d).hotcues } }
        }
        func look(_ v: PKDeckView) {
            let x = truth.deck(v.d), L = performDeckLetter(v.d)
            func lit(_ names: [String], _ want: Bool, _ what: String) {
                for n in names { if let k: PKKey = part(v, n), Self.shown(k) { check("\(what) is lit as the engine has it", k.face.lit == want, "deck \(L) \(n) lit \(k.face.lit), engine \(want)") } }
            }
            lit(["playKey"], x.isPlaying, "PLAY"); lit(["syncKey"], x.synced, "SYNC"); lit(["tMaster", "fMaster"], x.isMaster, "MASTER")
            lit(["tQKey", "qKey", "slimQKey"], x.quantize, "Q"); lit(["slipKey", "slimSlipKey"], x.slip, "SLIP"); lit(["pflKey"], x.pfl, "headphones"); lit(["lockIcon", "lockWord", "slimMTKey"], x.keylock, "keylock")
            lit(["tResetKey"], abs(x.pitch) > 1e-4, "RESET"); lit(["slimLoopKey"], x.loop != nil, "the loop key of a folded deck")
            if !x.isPlaying { lit(["cueKey"], x.isLoaded && abs(x.position - x.cuePoint) < 0.02, "CUE") }
            if let k: PKKey = part(v, "playKey"), Self.shown(k) { check("PLAY's picture", k.face.icon == (x.isPlaying ? "pause.fill" : "play.fill"), "deck \(L) shows \(k.face.icon ?? "")") }
            if let ks: [PKKey] = part(v, "loopKeys") {
                for (k, b) in zip(ks, [1.0, 2, 4, 8]) where Self.shown(k) {
                    let want = x.loop.map { $0.beats == b || x.loopAsked == b } ?? false
                    check("loop keys are lit as the engine has it", k.face.lit == want, "deck \(L) loop \(b) lit \(k.face.lit), engine loop \(String(describing: x.loop)), asked \(String(describing: x.loopAsked))")
                }
            }
            if let ps: [PKPad] = part(v, "pads") {
                for (i, p) in ps.enumerated() where Self.shown(p) { check("pads show the engine's cues", p.at == x.hotcue(i), "deck \(L) pad \(i) shows \(String(describing: p.at)), engine \(String(describing: x.hotcue(i)))") }
            }
            if let l: PerformLiveLabel = part(v, "bpm"), Self.shown(l), x.isLoaded {
                check("the BPM shown", abs((Double(l.stringValue) ?? -1) - (x.effectiveBPM ?? -1)) < 0.11, "deck \(L) shows \(l.stringValue), engine \(String(describing: x.effectiveBPM))")
            }
            if let l: PerformLiveLabel = part(v, "rate"), Self.shown(l), x.isLoaded {
                let s = Double(l.stringValue.replacingOccurrences(of: "%", with: "")) ?? .nan
                check("the tempo % shown", abs(s - (x.rate - 1) * 100) < 0.06, "deck \(L) shows \(l.stringValue), engine rate \(x.rate)")
            }
            func secs(_ s: String) -> Double { let p = s.replacingOccurrences(of: "-", with: "").split(separator: ":"); return p.count == 2 ? (Double(p[0]) ?? .nan) * 60 + (Double(p[1]) ?? .nan) : .nan }
            if x.isLoaded, x.loop == nil {
                let pos = truth.deck(v.d).position
                if let l: PerformLiveLabel = part(v, "elapsed"), Self.shown(l) { check("the time shown", abs(secs(l.stringValue) - pos) < 0.35, "deck \(L) shows \(l.stringValue), engine \(pos)") }
                if let l: PerformLiveLabel = part(v, "remaining"), Self.shown(l) { check("the time left shown", abs(secs(l.stringValue) - (x.duration - pos) / x.rate) < 0.45, "deck \(L) shows \(l.stringValue), engine \((x.duration - pos) / x.rate)") }
            }
            if let r: PKRangeButton = part(v, "rangeButton"), Self.shown(r) { check("the tempo range shown", r.text == "±\(Int(x.pitchRange))", "deck \(L) shows \(r.text), engine \(x.pitchRange)") }
            if let f: PerformLiveFaderView = part(v, "fader"), Self.shown(f), !m.decks.knobs(v.d).peekPitchPickup(), let cap: CALayer = part(f, "cap") {
                check("the tempo fader's place", abs(cap.frame.midY / f.bounds.height - (1 + min(max(x.pitch, -1), 1)) / 2) < 0.03, "deck \(L) cap at \(cap.frame.midY / f.bounds.height), engine pitch \(x.pitch)")
            }
            if let f = volume(v.d), let cap: CALayer = part(f, "cap") {
                check("the volume fader's place", abs(1 - cap.frame.midY / f.bounds.height - x.volume) < 0.03, "deck \(L) cap at \(1 - cap.frame.midY / f.bounds.height), engine \(x.volume)")
            }
        }
    }

    @Test func theScreenSaysWhatTheEngineDoes() async throws {
        let env = ProcessInfo.processInfo.environment
        let seed = UInt64(env["ROBOT_SEED"] ?? "") ?? 2, runs = Int(env["ROBOT_RUNS"] ?? "") ?? 1, presses = Int(env["ROBOT_PRESSES"] ?? "") ?? 40
        try await PerformSetTests.onScreen { h, app, m in
            app.api.install(local: Tracks())
            defer { app.api.install(local: nil); PerformFocus.shared.hideOverride = nil; PerformFocus.shared.mixOverride = nil }
            var asked: [String: Int] = [:], found: [String: String] = [:]
            for s in seed..<(seed + UInt64(runs)) {
                for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
                await PerformBugsTests.wait(h, 0.2) { false }
                for d in 0..<PerformModel.maxDecks where m.decks[d].loaded { m.eject(d) }
                await PerformBugsTests.wait(h, 0.5) { false }
                m.deckCount = s % 3 == 0 ? 4 : 2
                PerformFocus.shared.hideOverride = s % 4 == 1; PerformFocus.shared.mixOverride = s % 4 == 1   // the external-mixer look
                app.toasts.dismiss()
                let r = Robot(h, m, seed: s)
                await r.run(0.1)
                for d in 0..<2 { m.load("t\(d)", deck: d, announce: false) }
                let end = Date().addingTimeInterval(5)
                while !(0..<2).allSatisfy({ m.decks[$0].loaded && m.loadingIDs[$0] == nil }), Date() < end { await r.run(0.03) }
                await r.run(0.5)
                for d in 0..<2 where s % 5 != 0 { m.togglePlay(d) }
                await r.run(0.3)
                for _ in 0..<presses { await r.press(); await r.look() }
                for (k, n) in r.asked { asked[k, default: 0] += n }
                for (k, t) in r.found where found[k] == nil { found[k] = "[seed \(s)] \(t)" }
            }
            print("[screen] \(runs) sets of \(presses) presses, \(found.count) kinds\nasked: " + asked.sorted { $0.key < $1.key }.map { "\($0.key) \($0.value)" }.joined(separator: ", "))
            for (k, t) in found.sorted(by: { $0.key < $1.key }) { print("FOUND \(k)\n    \(t)") }
            #expect(found.isEmpty, "\(found)")
            #expect(asked.count > 25 || presses < 30 || (seed % 4 == 1 && runs == 1), "some rules were never put to the test: \(asked.keys.sorted())")
        }
    }
}
}
