import Foundation
import Observation

/// Single source of truth for live performance activity that background jobs must yield to (ADR-0013).
/// Combines explicit Live Mode with active deck playback hold (including its resume cooldown).
@MainActor @Observable
public final class LiveActivityGate {
    public static let shared = LiveActivityGate()

    public private(set) var liveModeOn = false
    public private(set) var playbackHeld = false

    public var isActive: Bool { liveModeOn || playbackHeld }

    public var activeReason: String? {
        if liveModeOn { return "live" }
        if playbackHeld { return "playing" }
        return nil
    }

    @ObservationIgnored private var observers: [UUID: @MainActor (Bool) -> Void] = [:]

    public init() {}

    @discardableResult
    public func addObserver(_ handler: @escaping @MainActor (Bool) -> Void) -> UUID {
        let id = UUID()
        observers[id] = handler
        return id
    }

    public func removeObserver(_ id: UUID) {
        observers.removeValue(forKey: id)
    }

    public func setLiveMode(_ on: Bool) {
        let was = isActive
        guard liveModeOn != on else { return }
        liveModeOn = on
        notifyIfChanged(from: was)
    }

    public func setPlaybackHeld(_ on: Bool) {
        let was = isActive
        guard playbackHeld != on else { return }
        playbackHeld = on
        notifyIfChanged(from: was)
    }

    public func resetForTests() {
        liveModeOn = false
        playbackHeld = false
        observers.removeAll()
    }

    private func notifyIfChanged(from was: Bool) {
        let now = isActive
        guard now != was else { return }
        let handlers = Array(observers.values)
        for h in handlers { h(now) }
    }
}
