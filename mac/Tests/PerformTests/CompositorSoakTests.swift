import AppKit
import Darwin
import Foundation
import Testing
@testable import Summit

/// Opt-in multi-display visible-window compositor soak harness (ADR-0013).
/// Normal `swift test` runs only the fast unit tests on `SoakBounds`.
/// Run visibly with: `SUMMIT_COMPOSITOR_SOAK=1 swift test --filter CompositorSoakTests`
@MainActor
struct CompositorSoakTests {
    struct SoakBounds {
        var maxDrawablePixels: Int = MetalDrawableBudget.maxLivePixels
        var maxFootprintMB: UInt64 = 3072
        var maxWindowServerCPUPct: Double = 90.0

        func validate(drawableSize: CGSize, peakFootprintMB: UInt64, watchdogStalls: Int, windowServerCPU: Double?) -> [String] {
            var issues: [String] = []
            let px = Int((drawableSize.width * drawableSize.height).rounded(.up))
            if px <= 0 {
                issues.append("drawable pixels missing or zero")
            } else if px > maxDrawablePixels {
                issues.append("drawable pixels \(px) exceeded \(maxDrawablePixels)")
            }
            if peakFootprintMB > maxFootprintMB {
                issues.append("peak footprint \(peakFootprintMB) MB exceeded \(maxFootprintMB) MB")
            }
            if watchdogStalls > 0 {
                issues.append("observed \(watchdogStalls) watchdog stall event(s)")
            }
            if let cpu = windowServerCPU {
                if cpu > maxWindowServerCPUPct {
                    issues.append("WindowServer CPU \(cpu)% exceeded \(maxWindowServerCPUPct)%")
                }
            } else {
                issues.append("WindowServer CPU sample unavailable")
            }
            return issues
        }
    }

    @Test func soakBoundsRejectViolationsAndPassCleanMetrics() {
        let b = SoakBounds()
        #expect(b.validate(drawableSize: CGSize(width: 1920, height: 1080), peakFootprintMB: 1200, watchdogStalls: 0, windowServerCPU: 22.0).isEmpty)
        let bad = b.validate(drawableSize: CGSize(width: 3840, height: 2160), peakFootprintMB: 4096, watchdogStalls: 2, windowServerCPU: 110.0)
        #expect(bad.count == 4)
        let missing = b.validate(drawableSize: .zero, peakFootprintMB: 1200, watchdogStalls: 0, windowServerCPU: nil)
        #expect(missing.count == 2)
    }

    @Test func optInVisibleCompositorSoak() async throws {
        guard ProcessInfo.processInfo.environment["SUMMIT_COMPOSITOR_SOAK"] == "1" else { return }
        let seconds = Double(ProcessInfo.processInfo.environment["SUMMIT_SOAK_SECONDS"] ?? "15") ?? 15
        let tempLog = FileManager.default.temporaryDirectory.appendingPathComponent("summit-soak-\(UUID().uuidString).log")
        defer { try? FileManager.default.removeItem(at: tempLog) }

        let wd = RuntimeWatchdog(logURL: tempLog, stallThresholdMs: 500, pollIntervalMs: 250, displayLinkStallSec: 2.0, memoryPollIntervalSec: 2.0)
        wd.start()
        defer { wd.stop() }

        let screens = NSScreen.screens
        let primary = screens.first?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let secondary = (screens.count > 1 ? screens[1] : screens.first)?.frame ?? primary

        let mainWin = SummitWindow(contentRect: primary, styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        let vizWin = SummitWindow(contentRect: secondary, styleMask: [.borderless], backing: .buffered, defer: false)
        let viz = VizStageView(source: VizDemoSource(), offscreen: false)
        vizWin.contentView = viz
        mainWin.makeKeyAndOrderFront(nil)
        vizWin.orderFront(nil)
        defer { vizWin.close(); mainWin.close() }

        let deadline = Date().addingTimeInterval(max(2, seconds))
        var maxWSCPU: Double?
        while Date() < deadline {
            try await Task.sleep(for: .milliseconds(500))
            if let cpu = Self.sampleWindowServerCPU() {
                maxWSCPU = max(maxWSCPU ?? 0.0, cpu)
            }
        }
        wd.flushForTests()

        let logText = (try? String(contentsOf: tempLog, encoding: .utf8)) ?? ""
        let stalls = logText.components(separatedBy: .newlines).filter {
            $0.contains("main-thread stall") || $0.contains("display-link stalled") || $0.contains("drawable stuck")
        }.count
        var info = rusage_info_v4()
        _ = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { ri in
                proc_pid_rusage(getpid(), RUSAGE_INFO_V4, ri)
            }
        }
        let peakMB = info.ri_lifetime_max_phys_footprint / (1024 * 1024)
        let drawable = (viz.layer as? CAMetalLayer)?.drawableSize ?? .zero
        let issues = SoakBounds().validate(drawableSize: drawable, peakFootprintMB: peakMB, watchdogStalls: stalls, windowServerCPU: maxWSCPU)
        #expect(issues.isEmpty, "Compositor soak issues: \(issues.joined(separator: "; "))")
    }

    private static func sampleWindowServerCPU() -> Double? {
        // BSD ps on macOS has no `-C` flag; scan `-ax -o %cpu=,comm=` and match WindowServer.
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/ps")
        p.arguments = ["-ax", "-o", "%cpu=,comm="]
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = Pipe()
        do {
            try p.run()
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            guard p.terminationStatus == 0 else { return nil }
            let out = String(data: data, encoding: .utf8) ?? ""
            for line in out.components(separatedBy: .newlines) {
                let trimmed = line.trimmingCharacters(in: .whitespaces)
                if trimmed.hasSuffix("/WindowServer") || trimmed.hasSuffix(" WindowServer") {
                    if let first = trimmed.split(whereSeparator: \.isWhitespace).first {
                        return Double(first)
                    }
                }
            }
            return nil
        } catch {
            return nil
        }
    }
}
