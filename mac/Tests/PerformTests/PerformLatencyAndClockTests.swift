import AppKit
import Foundation
import PerformEngine
import Testing
@testable import Summit

/// Wave 4.1 verification tests for WaveClock release/wake lifecycle, XDJ-AZ telemetry filtering,
/// and idle controller event wake semantics.
@MainActor @Suite(.serialized) struct PerformLatencyAndClockTests {
    @Test func waveClockReleaseClearsActiveState() {
        let clock = PerformWaveClock.shared
        clock.release()
        #expect(!clock.isActiveForTesting, "release() must immediately mark WaveClock inactive")
    }

    @Test func xdjAzStateTelemetryFilterIsDeterministicWhenClosed() throws {
        guard PerformModel.nullOutput else { return }
        let engine = try Engine(Engine.Config(output: .null, sampleRate: 48_000, bufferFrames: 256, midiAutoconnect: false))
        let a = engine.xdjAzState(includeTelemetry: false)
        let b = engine.xdjAzState(includeTelemetry: false)
        #expect(a == b, "filtered XDJ-AZ state must be identical across idle ticks")
        #expect(a?.stateHz == 0, "stateHz must be zeroed when telemetry is hidden")
        #expect(a?.stateJitterMs == 0, "stateJitterMs must be zeroed when telemetry is hidden")
        #expect(a?.recent.isEmpty == true, "recent log must be empty when telemetry is hidden")
    }

    @Test func controllerEventsPendingIsFalseWhenIdle() throws {
        guard PerformModel.nullOutput else { return }
        let engine = try Engine(Engine.Config(output: .null, sampleRate: 48_000, bufferFrames: 256, midiAutoconnect: false))
        #expect(!engine.controllerEventsPending(), "idle engine should report zero pending controller events")
    }
}
