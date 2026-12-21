import AppKit
import Foundation
import SummitObjC
import SummitUI
import Testing
@testable import Summit

/// [int] A UI QA run makes no sound on the user's Mac. Each sound path is checked to be covered: the app's beep
/// (`Beep.play`), AppKit's unhandled-key beep (`noResponderFor:`), `-[NSSound play]`, and the normal player (muted).
/// Perform's engine runs on the null output (UIQAEnv).
extension UIQA {
@MainActor @Suite(.serialized) struct SilentRunTests {
    @Test func everySoundPathIsSilenced() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            #expect(Beep.silent, "Beep.play would beep")
            let b0 = Beep.count
            Beep.play("silent-run check")
            #expect(Beep.count == b0 + 1, "Beep.play not counted")
            let r0 = Beep.count
            NSView().noResponder(for: #selector(NSResponder.keyDown(with:)))
            #expect(Beep.count == r0 + 1, "noResponder(for:) still goes to AppKit (it beeps)")
            let s0 = SummitSilencedSoundCount()
            let played = NSSound(named: "Tink")?.play()
            #expect(played != true && SummitSilencedSoundCount() == s0 + (played == nil ? 0 : 1), "NSSound.play is not silenced")
            let app = AppModel(route: Route(.library), snapshot: true)
            #expect(app.player.outputMuted, "the normal player is not muted under SUMMIT_UIQA")
            #expect(ProcessInfo.processInfo.environment["SUMMIT_PERFORM_OUTPUT"] == "null", "Perform's engine is not on the null output")
            #expect(ProcessInfo.processInfo.environment["SUMMIT_PERFORM_VOLUME"] == "0", "Perform's volume is not 0")
            // [int] The audio hardware: Perform's engine started and stopped, then 300 ms for the 100 ms sampler.
            PerformModel.shared.startAudio()
            PerformModel.shared.stopAudio()
            try? await Task.sleep(for: .milliseconds(300))
            #expect(!UIQAEnv.AudioWatch.isRunningOutput(), "this test process is running the audio hardware now")
            #expect(!UIQAEnv.AudioWatch.used, "this test process started the audio hardware (at \(UIQAEnv.AudioWatch.firstAt)): a pop on the user's speakers")
        }
    }
}
}
