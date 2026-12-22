import AppKit
import Testing
@testable import Summit

/// A stop of the main run loop while a test awaits must not end the test process (`exit(0)` mid-run, which cut the
/// knob-reader test short whenever the screen was unlocked). See `UIQAEvents.holdOuterLoop`.
extension UIQA {
@MainActor @Suite(.serialized) struct OuterLoopHoldTests {
    @Test func aRunLoopStopWhileAwaitingDoesNotEndTheProcess() async throws {
        UIQAEnv.setUp()
        try await Task.sleep(for: .milliseconds(30))   // the hold starts at the first await
        let before = UIQAEvents.outerStops
        for _ in 0..<5 {
            CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.defaultMode.rawValue) { CFRunLoopStop(CFRunLoopGetMain()) }
            CFRunLoopWakeUp(CFRunLoopGetMain())
            try await Task.sleep(for: .milliseconds(20))
        }
        #expect(UIQAEvents.outerStops > before, "the stops never reached the held loop")
    }
}
}
