import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit

/// [sw-bugs] A night's use must not grow the app: every screen visited, tracks loaded and ejected, audio and lighting
/// stopped and started, whole windows opened and closed, over and over. The first rounds fill caches; after them the
/// bytes in live malloc blocks must level off (the footprint is printed too, but it moves with the allocator).
extension UIQA {
@MainActor @Suite(.serialized) struct MemoryLevelsOffTests {
    /// Bytes in blocks the app holds, walked zone by zone. Not `size_in_use`: that counts freed blocks malloc parks for
    /// reuse (it said 75 MB for 13 MB held, moving with every engine's 5.9 MB recording buffer).
    static func liveMB() -> Double {
        var zones: UnsafeMutablePointer<vm_address_t>?
        var n: UInt32 = 0
        guard malloc_get_all_zones(mach_task_self_, nil, &zones, &n) == KERN_SUCCESS, let zones else { return 0 }
        var sum = 0
        for i in 0..<Int(n) {
            guard let z = UnsafeMutablePointer<malloc_zone_t>(bitPattern: UInt(zones[i])), let intro = z.pointee.introspect,
                  let walk = intro.pointee.enumerator else { continue }
            withUnsafeMutablePointer(to: &sum) { sp in
                intro.pointee.force_lock?(z)   // nothing here may allocate until the unlock
                _ = walk(mach_task_self_, sp, UInt32(MALLOC_PTR_IN_USE_RANGE_TYPE), zones[i],
                         { _, at, _, out in out?.pointee = UnsafeMutableRawPointer(bitPattern: UInt(at)); return KERN_SUCCESS }) { _, ctx, _, r, count in
                    guard let ctx, let r else { return }
                    let sp = ctx.assumingMemoryBound(to: Int.self)
                    for k in 0..<Int(count) { sp.pointee += Int(r[k].size) }
                }
                intro.pointee.force_unlock?(z)
            }
        }
        return Double(sum) / 1_048_576
    }
    static func footprintMB() -> Double {
        var info = task_vm_info_data_t()
        var n = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let r = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(n)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &n) }
        }
        return r == KERN_SUCCESS ? Double(info.phys_footprint) / 1_048_576 : 0
    }

    static func threads() -> Int {
        var list: thread_act_array_t?
        var n = mach_msg_type_number_t(0)
        guard task_threads(mach_task_self_, &list, &n) == KERN_SUCCESS, let list else { return 0 }
        for i in 0..<Int(n) { mach_port_deallocate(mach_task_self_, list[i]) }
        vm_deallocate(mach_task_self_, vm_address_t(bitPattern: list), vm_size_t(Int(n) * MemoryLayout<thread_t>.stride))
        return Int(n)
    }

    /// `warm` rounds, then `rounds` measured ones: MB kept per round (median of the steps, so one cache filling late
    /// doesn't count, a steady leak does).
    /// SUMMIT_MEM_ROUNDS: a longer soak.
    static let soak = ProcessInfo.processInfo.environment["SUMMIT_MEM_ROUNDS"].flatMap(Int.init)
    static func growth(_ what: String, warm: Int, rounds n: Int, _ body: () async throws -> Void) async throws -> Double {
        let rounds = soak ?? n
        for _ in 0..<warm { try await body() }
        var live: [Double] = [], foot: [Double] = []
        for i in 0...rounds {
            if i > 0 { try await body() }
            try await Task.sleep(for: .milliseconds(60))   // main-queue blocks (deferred frees) run here
            live.append(liveMB()); foot.append(footprintMB())
        }
        let steps = zip(live.dropFirst(), live).map { $0 - $1 }.sorted()
        // A cache that swings up and down by the same amount has a large median step and no growth: the smaller of the
        // middle step and the average one counts.
        let median = min(steps[steps.count / 2], (live.last! - live.first!) / Double(max(steps.count, 1)))
        print(String(format: "[mem] %@: %+.3f MB a round (median of %d), live %.1f → %.1f MB, footprint %.0f → %.0f MB, steps %@", what, median, rounds,
                     live.first!, live.last!, foot.first!, foot.last!, steps.map { String(format: "%.2f", $0) }.joined(separator: " ")))
        return median
    }

    @Test func screensLevelOff() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload(withMap: true))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            let mb = try await Self.growth("every screen", warm: 4, rounds: 8) {
                for s in Screen.allCases { app.router.go(s); h.pump(0.12); await Task.yield() }
            }
            #expect(mb < 0.15, "every screen once keeps \(mb) MB")
        }
    }

    @Test func loadAndEjectLevelsOff() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload(count: 40))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            let m = PerformModel.shared
            m.startAudio()
            let wav = TestAudio.wav()
            var n = 0
            let mb = try await Self.growth("load, play, eject on two decks", warm: 4, rounds: 10) {
                for d in 0..<2 {
                    n += 1
                    try await m.loadFileForTesting(wav, deck: d, id: "mem\(n)")   // a new track every time
                    m.togglePlay(d)
                }
                h.pump(0.25)
                for d in 0..<2 { m.togglePlay(d); m.eject(d) }
                h.pump(0.1)
            }
            #expect(mb < 0.15, "two loads and ejects keep \(mb) MB")
        }
    }

    @Test func audioAndLightingRestartsLevelOff() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.lighting), snapshot: true)
            app.library.apply(try UIQALibrary.payload(count: 40))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            let m = PerformModel.shared, light = LightModel.shared
            defer { light.turnOff(); m.startAudio(); h.close() }
            final class Weak { weak var e: AnyObject?; init(_ e: AnyObject?) { self.e = e } }
            var engines: [Weak] = []
            m.stopAudio()
            try await Task.sleep(for: .milliseconds(1500))
            let threads0 = Self.threads()
            let mb = try await Self.growth("audio and lighting stopped and started", warm: 4, rounds: 8) {
                m.startAudio()
                light.turnOn(); h.pump(0.3)
                #expect(light.isOn, "\(light.lastError ?? "")")
                engines.append(Weak(m.engine))
                light.turnOff(); h.pump(0.05)
                m.stopAudio(); h.pump(0.1)
                try await Task.sleep(for: .milliseconds(120))
            }
            // A read under way may hold a stopped engine a moment longer; then all of them are gone, threads included.
            let now = engines.filter { $0.e != nil }.count, live = Self.liveMB()
            try await Task.sleep(for: .milliseconds(1500))
            let kept = engines.filter { $0.e != nil }.count, threads = Self.threads() - threads0
            print(String(format: "[mem] engines held: %d at once, %d after 1.5 s (of %d); threads %+d; live %.1f → %.1f MB", now, kept, engines.count, threads, live, Self.liveMB()))
            #expect(kept == 0, "\(kept) stopped engines are still held")
            #expect(threads <= 4, "\(threads) threads left by \(engines.count) restarts")
            #expect(mb < 0.15, "a restart keeps \(mb) MB")
        }
    }

    /// A closed window lets go of its app model, its router and its views (observers and blocks used to hold them).
    @Test func closedWindowsAreFreed() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            weak var last: AppModel?
            var kept: [String] = []
            for s in Screen.allCases {
                try autoreleasepool {
                    let app = AppModel(route: Route(.library), snapshot: true)
                    app.library.apply(try UIQALibrary.payload(withMap: true))
                    let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
                    h.pump(0.1); app.router.go(s); h.pump(0.2)
                    h.close()
                    last = app
                }
                let end = Date().addingTimeInterval(3)
                while last != nil, Date() < end { try await Task.sleep(for: .milliseconds(50)) }
                if last != nil { kept.append(s.rawValue) }
                if let l = last, kept.count == 1, let out = ProcessInfo.processInfo.environment["MEM_TRACE"] {   // who holds it
                    let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/bin/leaks")
                    p.arguments = ["--traceTree=\(Unmanaged.passUnretained(l).toOpaque())", "\(getpid())"]
                    FileManager.default.createFile(atPath: out, contents: nil)
                    p.standardOutput = FileHandle(forWritingAtPath: out)
                    try? p.run()
                    while p.isRunning { try await Task.sleep(for: .milliseconds(200)) }
                }
            }
            print("[mem] app models still held after their window closed: \(kept)")
            #expect(kept.isEmpty, "held: \(kept)")
        }
    }
}
}
