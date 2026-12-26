import Foundation
import Testing
@testable import SummitKit

/// ⌘Z knows where a step was made, and a message's Undo takes back what the message is about.
@Suite @MainActor struct UndoTests {
    final class Box: @unchecked Sendable { var v: [String] = [] }

    private func step(_ um: UndoManager, _ box: Box, _ name: String) {
        um.beginUndoGrouping()
        add(um, box, name)
        um.setActionName(name)
        um.endUndoGrouping()
    }
    private func add(_ um: UndoManager, _ box: Box, _ name: String) {
        box.v.append(name)
        um.registerUndo(withTarget: box) { b in MainActor.assumeIsolated { self.take(um, b, name) } }
    }
    private func take(_ um: UndoManager, _ box: Box, _ name: String) {
        box.v.removeAll { $0 == name }
        um.registerUndo(withTarget: box) { b in MainActor.assumeIsolated { self.add(um, b, name) } }
    }

    @Test func asksWithTheScreenAStepWasMadeOn() {
        let um = SummitUndoManager(), box = Box()
        um.groupsByEvent = false
        var screen = "lighting", asked: [String] = [], did: [String] = []
        um.origin = { screen }
        um.allow = { name, from, redo in asked.append("\(name)@\(from ?? "-")\(redo ? " redo" : "")"); return from == screen }
        um.did = { name, redo in did.append((redo ? "redo " : "undo ") + name) }
        step(um, box, "a")
        screen = "perform"
        step(um, box, "b"); step(um, box, "c")
        um.undo(); um.undo()
        #expect(box.v == ["a"])
        um.undo()
        #expect(box.v == ["a"], "a step from another screen went")
        #expect(asked == ["c@perform", "b@perform", "a@lighting"] && did == ["undo c", "undo b"])
        um.redo()
        #expect(box.v == ["a", "b"] && asked.last == "b@perform redo" && did.last == "redo b")
        um.undo()
        um.undoNow()
        #expect(box.v.isEmpty, "a button that says so goes ahead")
        screen = "lighting"
        um.redo()
        #expect(box.v == ["a"] && asked.last == "a@lighting redo")
    }

    @Test func aMessagesUndoIsItsOwn() {
        let um = SummitUndoManager(), box = Box(), toasts = ToastCenter()
        um.groupsByEvent = false
        step(um, box, "a")
        toasts.show("a done", undoing: um)
        let undoA = toasts.current?.action
        step(um, box, "b")
        undoA?()
        #expect(box.v == ["a", "b"], "Undo beside \"a done\" took back b")
        toasts.show("b done", undoing: um)
        let undoB = toasts.current?.action
        undoB?()
        #expect(box.v == ["a"])
        undoB?()
        #expect(box.v == ["a"], "pressed twice")
    }

    /// How many steps `removeAllActions(withTarget:)` takes isn't known: what is left counts as made elsewhere.
    @Test func forgottenOriginsAreUnknown() {
        let um = SummitUndoManager(), box = Box()
        um.groupsByEvent = false
        um.origin = { "perform" }
        var from: String?? = nil
        um.allow = { _, o, _ in from = o; return true }
        step(um, box, "a")
        um.removeAllActions(withTarget: NSObject())
        um.undo()
        #expect(from == .some(nil) && box.v.isEmpty)
    }
}
