import AppKit
import CoreGraphics
import Darwin
import Foundation
import QuartzCore

/// Always-on lightweight diagnostic watchdog that writes main-thread stalls, display-link wedges,
/// Metal drawable starvation, GPU latency spikes, memory watermarks, and display/window topology
/// events to a dedicated low-volume log (`~/Library/Logs/Summit-watchdog.log`, 4 MB rotation) so
/// Rust XDJ-AZ MIDI bursts in `Summit-diag.log` cannot race rotation or evict watchdog entries.
final class RuntimeWatchdog: @unchecked Sendable {
    static let shared = RuntimeWatchdog(logURL: RuntimeWatchdog.defaultLogURL)
    static let defaultLogURL: URL = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Logs/Summit-watchdog.log")
    static let logMaxBytes: UInt64 = 4 << 20
    static let memoryBaselineMB: UInt64 = 1536
    static let memoryBucketMB: UInt64 = 512
    static let memoryHysteresisMB: UInt64 = 128
    static let runningInTests: Bool = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
        || NSClassFromString("XCTestCase") != nil
        || ProcessInfo.processInfo.environment["SUMMIT_TESTING"] != nil
        || ProcessInfo.processInfo.processName.lowercased().contains("testing")
        || ProcessInfo.processInfo.arguments.contains { $0.contains("SummitPackageTests") || $0.contains("swift-testing") }

    private struct VizState {
        var lastFrameAt: Double
        var stalled: Bool = false
        var lastLogAt: Double = 0
    }

    private struct GenericLinkKey: Hashable {
        let name: String
        let id: UInt
    }

    private struct State {
        var started = false
        var stopped = false
        var generation: UInt64 = 0

        var pingSeq: UInt64 = 0
        var ackSeq: UInt64 = 0
        var pingSentAt: Double = 0
        var stallReported = false
        var lastStallLogAt: Double = 0
        var stallStage = 0

        var performVisiblePlaying = false
        var lastPerformFrameAt: Double = 0
        var performLinkStalled = false
        var lastPerformLinkLogAt: Double = 0

        var activeViz: [UInt: VizState] = [:]
        var genericLinks: [GenericLinkKey: VizState] = [:]

        var waveNilStreak = 0
        var waveInflightSkipStreak = 0
        var waveDrawablePendingAt: Double = 0
        var waveDrawableStuckReported = false
        var lastWaveDrawableStuckLogAt: Double = 0
        var lastWaveWaitLogAt: Double = 0
        var lastWaveNilLogAt: Double = 0
        var lastWaveSkipLogAt: Double = 0
        var lastVizEncodeLogAt: Double = 0
        var lastVizGPULogAt: Double = 0

        var lastMemoryPollAt: Double = 0
        var lastMemoryBucket: Int = -1
        var lastMemoryLoggedMB: UInt64 = 0
        var lastDisplaySignature: String?
    }

    private let logURL: URL
    private let stallThresholdMs: Double
    private let pollIntervalMs: Int
    private let displayLinkStallSec: Double
    private let memoryPollIntervalSec: Double
    private let lock = NSLock()
    private let ioQueue = DispatchQueue(label: "summit.watchdog.io", qos: .utility)
    /// Separate queue for CoreGraphics/WindowServer display queries so a WindowServer hang never stalls disk logging.
    let cgQueue = DispatchQueue(label: "summit.watchdog.cg", qos: .utility)
    private var state = State()
    private var thread: Thread?
    private var screenObserver: NSObjectProtocol?
    private static let dateLock = NSLock()
    private static let timestampFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd HH:mm:ss"
        f.locale = Locale(identifier: "en_US_POSIX")
        return f
    }()

    init(
        logURL: URL,
        stallThresholdMs: Double = 500,
        pollIntervalMs: Int = 500,
        displayLinkStallSec: Double = 2.0,
        memoryPollIntervalSec: Double = 30.0
    ) {
        self.logURL = logURL
        self.stallThresholdMs = max(10, stallThresholdMs)
        self.pollIntervalMs = max(10, pollIntervalMs)
        self.displayLinkStallSec = max(0.05, displayLinkStallSec)
        self.memoryPollIntervalSec = max(0.5, memoryPollIntervalSec)
    }

    func start() {
        var gen: UInt64 = 0
        var shouldStart = false
        lock.lock()
        if !state.started {
            state.started = true
            state.stopped = false
            state.generation &+= 1
            gen = state.generation
            // Poll immediately on the first tick instead of waiting 30 s through startup spikes.
            state.lastMemoryPollAt = 0
            shouldStart = true
        }
        lock.unlock()
        guard shouldStart else { return }

        logEvent("watchdog started threshold=\(Int(stallThresholdMs))ms poll=\(pollIntervalMs)ms")
        cgQueue.async { [weak self] in
            self?.logDisplayTopology(reason: "start")
        }
        let nc = NotificationCenter.default
        let obs = nc.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            guard let self else { return }
            self.cgQueue.async { [weak self] in
                self?.logDisplayTopology(reason: "screen-params")
            }
        }
        var aborted = false
        let t = Thread { [weak self] in self?.loop(generation: gen) }
        t.name = "summit.watchdog"
        t.qualityOfService = .utility
        lock.lock()
        if state.stopped || state.generation != gen {
            aborted = true
        } else {
            screenObserver = obs
            thread = t
        }
        lock.unlock()
        if aborted {
            nc.removeObserver(obs)
            return
        }
        t.start()
    }

    func stop() {
        var obs: NSObjectProtocol?
        lock.lock()
        state.stopped = true
        state.started = false
        state.generation &+= 1
        obs = screenObserver
        screenObserver = nil
        thread = nil
        lock.unlock()
        if let obs { NotificationCenter.default.removeObserver(obs) }
    }

    /// Synchronously drain queued log writes (tests only).
    func flushForTests() {
        ioQueue.sync {}
    }

    // MARK: - Hot-path probes (constant-time lock, zero disk I/O on caller threads)

    func notePerformFrame(playing: Bool, visible: Bool, now: Double = CACurrentMediaTime()) {
        var recoveredAfterMs: Double?
        let active = playing && visible
        lock.lock()
        let prevFrameAt = state.lastPerformFrameAt
        state.lastPerformFrameAt = now
        state.performVisiblePlaying = active
        if state.performLinkStalled {
            state.performLinkStalled = false
            if active && prevFrameAt > 0 {
                recoveredAfterMs = max(0, (now - prevFrameAt) * 1000)
            }
        }
        lock.unlock()
        if let ms = recoveredAfterMs {
            writeLine("watchdog perform display-link recovered after \(Int(ms.rounded()))ms")
        }
    }

    func noteVizActive(_ active: Bool, id: UInt = 0, now: Double = CACurrentMediaTime()) {
        lock.lock()
        if active {
            // Idempotent: repeated occlusion callbacks must not reset lastFrameAt and hide a wedged link.
            if state.activeViz[id] == nil {
                state.activeViz[id] = VizState(lastFrameAt: now)
            }
        } else {
            state.activeViz.removeValue(forKey: id)
        }
        lock.unlock()
    }

    func noteVizFrame(encodeMs: Double, id: UInt = 0, now: Double = CACurrentMediaTime()) {
        var logEncode = false
        var recoveredAfterMs: Double?
        lock.lock()
        if var v = state.activeViz[id] {
            let prev = v.lastFrameAt
            v.lastFrameAt = now
            if v.stalled {
                v.stalled = false
                if prev > 0 { recoveredAfterMs = max(0, (now - prev) * 1000) }
            }
            state.activeViz[id] = v
        }
        if encodeMs > 50, now - state.lastVizEncodeLogAt >= 2.0 {
            state.lastVizEncodeLogAt = now
            logEncode = true
        }
        lock.unlock()
        if let ms = recoveredAfterMs {
            writeLine("watchdog viz display-link recovered after \(Int(ms.rounded()))ms")
        }
        if logEncode { writeLine("watchdog viz slow encode=\(Int(encodeMs.rounded()))ms") }
    }

    func noteVizGPU(ms: Double, id: UInt = 0, now: Double = CACurrentMediaTime()) {
        var logGPU = false
        lock.lock()
        if ms > 50, now - state.lastVizGPULogAt >= 2.0 {
            state.lastVizGPULogAt = now
            logGPU = true
        }
        lock.unlock()
        if logGPU { writeLine("watchdog viz slow gpu=\(Int(ms.rounded()))ms id=\(id)") }
    }

    func noteDisplayLinkActive(_ name: String, active: Bool, id: UInt = 0, now: Double = CACurrentMediaTime()) {
        let key = GenericLinkKey(name: name, id: id)
        lock.lock()
        if active {
            if state.genericLinks[key] == nil {
                state.genericLinks[key] = VizState(lastFrameAt: now)
            }
        } else {
            state.genericLinks.removeValue(forKey: key)
        }
        lock.unlock()
    }

    func noteDisplayLinkFrame(_ name: String, id: UInt = 0, now: Double = CACurrentMediaTime()) {
        let key = GenericLinkKey(name: name, id: id)
        var recoveredAfterMs: Double?
        lock.lock()
        if var v = state.genericLinks[key] {
            let prev = v.lastFrameAt
            v.lastFrameAt = now
            if v.stalled {
                v.stalled = false
                if prev > 0 { recoveredAfterMs = max(0, (now - prev) * 1000) }
            }
            state.genericLinks[key] = v
        }
        lock.unlock()
        if let ms = recoveredAfterMs {
            writeLine("watchdog link(\(name)) display-link recovered after \(Int(ms.rounded()))ms")
        }
    }

    func noteWaveDrawablePending(startedAt: Double = CACurrentMediaTime()) {
        lock.lock()
        state.waveDrawablePendingAt = startedAt
        state.waveDrawableStuckReported = false
        lock.unlock()
    }

    func clearWaveDrawablePending() {
        lock.lock()
        state.waveDrawablePendingAt = 0
        state.waveDrawableStuckReported = false
        lock.unlock()
    }

    func noteWaveDrawable(waitMs: Double, now: Double = CACurrentMediaTime()) {
        var logWait = false
        lock.lock()
        state.waveNilStreak = 0
        state.waveInflightSkipStreak = 0
        if waitMs > 50, now - state.lastWaveWaitLogAt >= 2.0 {
            state.lastWaveWaitLogAt = now
            logWait = true
        }
        lock.unlock()
        if logWait { writeLine("watchdog wave drawable wait=\(Int(waitMs.rounded()))ms") }
    }

    func noteWaveDrawableNil(now: Double = CACurrentMediaTime()) {
        var streak = 0
        var logNil = false
        lock.lock()
        state.waveNilStreak += 1
        streak = state.waveNilStreak
        if streak >= 5, now - state.lastWaveNilLogAt >= 2.0 {
            state.lastWaveNilLogAt = now
            logNil = true
        }
        lock.unlock()
        if logNil { writeLine("watchdog wave drawable nil streak=\(streak)") }
    }

    func noteWaveInflightSkip(now: Double = CACurrentMediaTime()) {
        var streak = 0
        var logSkip = false
        lock.lock()
        state.waveInflightSkipStreak += 1
        streak = state.waveInflightSkipStreak
        if streak >= 10, now - state.lastWaveSkipLogAt >= 2.0 {
            state.lastWaveSkipLogAt = now
            logSkip = true
        }
        lock.unlock()
        if logSkip { writeLine("watchdog wave inflight skip streak=\(streak)") }
    }

    func logEvent(_ message: String) {
        writeLine("watchdog \(message)")
    }

    func logWindowEvent(_ message: String) {
        writeLine("watchdog window \(message)")
    }

    // MARK: - Testable evaluation helpers

    /// Check main-thread, display-link, drawable-stuck, and memory watermark conditions at `now`.
    /// Called from the watchdog thread in production and directly in unit tests.
    func pollOnce(now: Double = CACurrentMediaTime(), dispatchPing: Bool = true) {
        var sendSeq: UInt64?
        var messages: [String] = []
        var checkMemory = false

        lock.lock()
        if state.pingSeq == state.ackSeq {
            if dispatchPing {
                state.pingSeq &+= 1
                state.pingSentAt = now
                state.stallReported = false
                state.stallStage = 0
                sendSeq = state.pingSeq
            }
        } else {
            let elapsedMs = max(0, (now - state.pingSentAt) * 1000)
            if elapsedMs >= stallThresholdMs {
                let stage: Int
                if elapsedMs >= 5000 { stage = 3 }
                else if elapsedMs >= 2000 { stage = 2 }
                else { stage = 1 }
                let duePeriodic = stage == 3 && (now - state.lastStallLogAt) >= 5.0
                if !state.stallReported || stage > state.stallStage || duePeriodic {
                    state.stallReported = true
                    state.stallStage = max(state.stallStage, stage)
                    state.lastStallLogAt = now
                    messages.append("watchdog main-thread stall elapsed=\(Int(elapsedMs.rounded()))ms")
                }
            }
        }

        if state.performVisiblePlaying, state.lastPerformFrameAt > 0 {
            let elapsed = now - state.lastPerformFrameAt
            if elapsed > displayLinkStallSec,
               !state.performLinkStalled || now - state.lastPerformLinkLogAt >= 5.0 {
                state.performLinkStalled = true
                state.lastPerformLinkLogAt = now
                messages.append("watchdog perform display-link stalled elapsed=\(Int((elapsed * 1000).rounded()))ms while visible and playing")
            }
        }

        for (id, var v) in state.activeViz where v.lastFrameAt > 0 {
            let elapsed = now - v.lastFrameAt
            if elapsed > displayLinkStallSec,
               !v.stalled || now - v.lastLogAt >= 5.0 {
                v.stalled = true
                v.lastLogAt = now
                state.activeViz[id] = v
                messages.append("watchdog viz display-link stalled elapsed=\(Int((elapsed * 1000).rounded()))ms while active")
            }
        }

        for (key, var v) in state.genericLinks where v.lastFrameAt > 0 {
            let elapsed = now - v.lastFrameAt
            if elapsed > displayLinkStallSec,
               !v.stalled || now - v.lastLogAt >= 5.0 {
                v.stalled = true
                v.lastLogAt = now
                state.genericLinks[key] = v
                messages.append("watchdog link(\(key.name)) display-link stalled elapsed=\(Int((elapsed * 1000).rounded()))ms while active")
            }
        }

        if state.waveDrawablePendingAt > 0 {
            let elapsed = now - state.waveDrawablePendingAt
            if elapsed > displayLinkStallSec,
               !state.waveDrawableStuckReported || now - state.lastWaveDrawableStuckLogAt >= 5.0 {
                state.waveDrawableStuckReported = true
                state.lastWaveDrawableStuckLogAt = now
                messages.append("watchdog wave drawable stuck elapsed=\(Int((elapsed * 1000).rounded()))ms")
            }
        }

        if state.lastMemoryPollAt == 0 || now - state.lastMemoryPollAt >= memoryPollIntervalSec {
            state.lastMemoryPollAt = now
            checkMemory = true
        }
        lock.unlock()

        if let seq = sendSeq {
            let sentAt = now
            DispatchQueue.main.async { [weak self] in
                self?.ackPing(seq: seq, sentAt: sentAt)
            }
        }
        for msg in messages { writeLine(msg) }
        if checkMemory { recordMemorySample() }
    }

    func recordMemorySample(physMB: UInt64? = nil, peakMB: UInt64? = nil, internalMB: UInt64? = nil, compressedMB: UInt64? = nil) {
        let phys: UInt64
        let peak: UInt64
        var intMB: UInt64 = internalMB ?? 0
        var compMB: UInt64 = compressedMB ?? 0
        if let physMB, let peakMB {
            phys = physMB
            peak = peakMB
        } else {
            var info = rusage_info_v4()
            let rc = withUnsafeMutablePointer(to: &info) { ptr in
                ptr.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { ri in
                    proc_pid_rusage(getpid(), RUSAGE_INFO_V4, ri)
                }
            }
            guard rc == 0 else { return }
            phys = info.ri_phys_footprint / (1024 * 1024)
            peak = info.ri_lifetime_max_phys_footprint / (1024 * 1024)
            var vm = task_vm_info_data_t()
            var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.stride / MemoryLayout<integer_t>.stride)
            let vmRc = withUnsafeMutablePointer(to: &vm) {
                $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                    task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
                }
            }
            if vmRc == KERN_SUCCESS {
                intMB = vm.internal / (1024 * 1024)
                compMB = vm.compressed / (1024 * 1024)
            }
        }
        let bucket = Self.memoryBucket(forMB: phys)
        var shouldLog = false
        lock.lock()
        let delta = phys > state.lastMemoryLoggedMB ? phys - state.lastMemoryLoggedMB : state.lastMemoryLoggedMB - phys
        if bucket != state.lastMemoryBucket && (bucket > 0 || state.lastMemoryBucket > 0)
            && (state.lastMemoryBucket == -1 || delta >= Self.memoryHysteresisMB) {
            state.lastMemoryBucket = bucket
            state.lastMemoryLoggedMB = phys
            shouldLog = true
        }
        lock.unlock()
        if shouldLog {
            writeLine("watchdog memory phys_mb=\(phys) peak_mb=\(peak) internal_mb=\(intMB) compressed_mb=\(compMB)")
        }
    }

    static func memoryBucket(forMB mb: UInt64) -> Int {
        guard mb > memoryBaselineMB else { return 0 }
        return 1 + Int((mb - memoryBaselineMB) / memoryBucketMB)
    }

    func ackPing(seq: UInt64, sentAt: Double, now: Double = CACurrentMediaTime()) {
        var recoveredMs: Double?
        lock.lock()
        if seq == state.pingSeq {
            state.ackSeq = seq
            if state.stallReported {
                recoveredMs = max(0, (now - sentAt) * 1000)
                state.stallReported = false
                state.stallStage = 0
            }
        }
        lock.unlock()
        if let ms = recoveredMs {
            writeLine("watchdog main-thread recovered after \(Int(ms.rounded()))ms")
        }
    }

    /// Directly seed an unacked ping for deterministic unit tests (avoids waiting on main runloop).
    func beginSyntheticPingForTests(sentAt: Double) -> UInt64 {
        lock.lock()
        defer { lock.unlock() }
        state.pingSeq &+= 1
        state.pingSentAt = sentAt
        state.stallReported = false
        state.stallStage = 0
        return state.pingSeq
    }

    /// Active thread generation for lifecycle tests.
    var activeGenerationForTests: UInt64 {
        lock.lock(); defer { lock.unlock() }
        return state.generation
    }

    /// Query active display topology off the main thread via CoreGraphics (safe even during a main-thread wedge).
    /// Deduplicates identical display signatures so spurious screen-params notifications never flood the log (ADR-0014).
    func logDisplayTopology(reason: String) {
        var displayCount: UInt32 = 0
        let line: String
        if CGGetActiveDisplayList(0, nil, &displayCount) != .success || displayCount == 0 {
            line = "count=0 []"
        } else {
            var ids = [CGDirectDisplayID](repeating: 0, count: Int(displayCount))
            if CGGetActiveDisplayList(displayCount, &ids, &displayCount) != .success {
                line = "count=0 []"
            } else {
                let parts = ids.prefix(Int(displayCount)).map { id in
                    let b = CGDisplayBounds(id)
                    if let mode = CGDisplayCopyDisplayMode(id) {
                        let scale = b.width > 0 ? Double(mode.pixelWidth) / Double(b.width) : 1.0
                        return "id=\(id) \(Int(b.width))x\(Int(b.height))@\(String(format: "%.1f", scale))x px=\(mode.pixelWidth)x\(mode.pixelHeight)"
                    }
                    return "id=\(id) \(Int(b.width))x\(Int(b.height))"
                }
                line = "count=\(displayCount) [\(parts.joined(separator: ", "))]"
            }
        }
        var shouldLog = true
        lock.lock()
        if reason != "start", state.lastDisplaySignature == line {
            shouldLog = false
        } else {
            state.lastDisplaySignature = line
        }
        lock.unlock()
        if shouldLog {
            logEvent("displays(\(reason)) \(line)")
        }
    }

    private func loop(generation: UInt64) {
        while true {
            lock.lock()
            let done = state.stopped || state.generation != generation
            lock.unlock()
            if done { return }
            autoreleasepool {
                pollOnce()
            }
            usleep(useconds_t(pollIntervalMs * 1000))
        }
    }

    private func writeLine(_ message: String) {
        if Self.runningInTests && logURL == Self.defaultLogURL { return }
        let ts: String = {
            Self.dateLock.lock()
            defer { Self.dateLock.unlock() }
            return Self.timestampFormatter.string(from: Date())
        }()
        let line = "\(ts) diag: \(message)\n"
        guard let data = line.data(using: .utf8) else { return }
        let url = logURL
        ioQueue.async {
            let dir = url.deletingLastPathComponent()
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            if let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
               let size = attrs[.size] as? UInt64,
               size > Self.logMaxBytes {
                let oldURL = URL(fileURLWithPath: url.path + ".old")
                try? FileManager.default.removeItem(at: oldURL)
                try? FileManager.default.moveItem(at: url, to: oldURL)
            }
            let fd = open(url.path, O_WRONLY | O_CREAT | O_APPEND, 0o644)
            guard fd >= 0 else { return }
            defer { close(fd) }
            data.withUnsafeBytes { raw in
                guard let base = raw.baseAddress else { return }
                _ = write(fd, base, raw.count)
            }
        }
    }
}
