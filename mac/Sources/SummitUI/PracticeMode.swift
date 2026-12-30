import Foundation
import Observation

@MainActor @Observable
public final class PracticeMode {
    public static let shared = PracticeMode()
    public static let key = "summit.practiceMode"
    public static let changedNotification = Notification.Name("summit.practiceModeChanged")
    public static let placeholder = "—"
    public static let wheelPlaceholder = "---.--"

    public var enabled: Bool {
        didSet {
            guard enabled != oldValue else { return }
            UserDefaults.standard.set(enabled, forKey: Self.key)
            NotificationCenter.default.post(name: Self.changedNotification, object: nil)
        }
    }

    private init() {
        self.enabled = UserDefaults.standard.bool(forKey: Self.key)
    }

    public func toggle() {
        enabled.toggle()
    }
}
