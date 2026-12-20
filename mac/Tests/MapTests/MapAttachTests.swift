import AppKit
import QuartzCore
import Testing
@testable import Summit

/// Switching to Map a second time (or entering full screen) moves the canvas into a window again, so
/// `attach(layer:)` runs again on a layer that already has a CAMetalDisplayLink. Changing that layer's drawable
/// settings throws an Objective-C exception, which crashed the app (release 20). Re-attaching must be harmless.
@Suite @MainActor struct MapAttachTests {
    @Test func attachingTheSameLayerTwiceDoesNotThrow() throws {
        guard let engine = MapEngine() else { return }   // no Metal device: nothing to test
        let layer = CAMetalLayer()
        engine.attach(layer: layer)
        engine.detach()
        engine.attach(layer: layer)                       // threw NSInvalidArgumentException before the fix
        engine.attach(layer: layer)
        engine.detach()
    }

    @Test func attachingANewLayerMovesTheEngineOver() throws {
        guard let engine = MapEngine() else { return }
        let first = CAMetalLayer(), second = CAMetalLayer()
        engine.attach(layer: first)
        engine.detach()
        engine.attach(layer: second)
        engine.attach(layer: second)
        engine.detach()
    }
}
