import SummitUI
import SwiftUI

/// [perfui] Screens kept alive across route switches: built once, then hidden (KeptScreensHost: their own hosting
/// view, isHidden; anchors off) instead of torn down, so coming back costs no rebuild and no full re-measure (Perform:
/// 409–884 ms per revisit before). A kept screen reads `@Environment(\.screenActive)` and must stop its own work while
/// false: display-link sinks (`PerformModel.setSink(_:suspended:)`), timers, keyboard shortcuts (a hidden button's
/// shortcut still fires: build shortcut buttons only while active), appear-time setup (run it on becoming active too).
enum KeepAlive {
    /// The screens ScreenHost keeps alive once visited. Add a screen here only after it honours `screenActive`.
    /// [fixedlayout] Their roots use onScreenShown / onScreenHidden / screenTask / screenShortcut. Not yet: Map, Tree,
    /// Discover, Search, Loudness: kept alive together behind Settings they cause 120 whole-window layouts/s (one of
    /// them animates while hidden; ScreenRevisitTests `REVISIT_KEEP=…` bisects). Converted, but off until found.
    nonisolated(unsafe) static var screens: Set<Screen> = ProcessInfo.processInfo.environment["SUMMIT_NO_KEEPALIVE"] != nil ? [] : defaultScreens
    /// [aksearch] + Map and Tree: idle hidden (0 layouts/s behind Settings, Map's Metal link suspended), revisit 7-11 ms
    /// instead of a 16-22 ms rebuild. + Discover: its loading sweep / spinner exist only while shown (was 60 layouts/s hidden).
    static let defaultScreens: Set<Screen> = [.perform, .lighting, .library, .liked, .playlists, .controllers, .sync, .settings, .map, .tree, .discover]

    /// The kept view a screen is shown in: Library and Liked are one view (LibraryScreen, its tab from the route).
    static func slot(_ s: Screen) -> Screen { s == .liked ? .library : s }
}

extension EnvironmentValues {
    /// [perfui] false while a kept-alive screen is hidden (KeepAlive). Every other view sees true.
    var screenActive: Bool {
        get { self[ScreenActiveKey.self] }
        set { self[ScreenActiveKey.self] = newValue }
    }
}

private struct ScreenActiveKey: EnvironmentKey { static let defaultValue = true }

// [aksearch] Kept SwiftUI screens get their shown / hidden state as ONE constant object, injected once by the screen
// host (`\.keptScreen`), instead of a `screenActive` / `uiAnchorsOff` environment flip on every switch: a flip at the
// root made SwiftUI re-check the environment values of every Text in the screen (Map: a 5 ms stall on show). Readers
// use `@ScreenActive` (it reads the object in their body, so only they update). Rollback: `SUMMIT_KEPT_ENV_FLIP=1`.
extension EnvironmentValues {
    var keptScreen: KeptScreenState? {
        get { self[KeptScreenKey.self] }
        set { self[KeptScreenKey.self] = newValue }
    }
}
private struct KeptScreenKey: EnvironmentKey { static let defaultValue: KeptScreenState? = nil }

/// `screenActive`, live: false while a kept screen is hidden, or inside a subtree that set `screenActive` false.
@MainActor @propertyWrapper struct ScreenActive: DynamicProperty {
    @Environment(\.screenActive) private var stored
    @Environment(\.keptScreen) private var kept
    init() {}
    var wrappedValue: Bool { stored && (kept?.active ?? true) }
    /// The kept screen's name (probes / tests).
    var screenName: String? { kept?.screen }
}

/// [r34] For a leaf that reads `context.environment.screenActive` (an AppKit view in SwiftUI): the live value, set just
/// around it. Only the leaf updates on a switch.
struct ScreenActiveLeaf: ViewModifier {
    @ScreenActive private var active
    func body(content: Content) -> some View { content.environment(\.screenActive, active) }
}

/// [aksearch] Test probe: counts the lifecycle hooks' calls per kept screen (`on` only while a test reads it).
@MainActor enum KeepAliveProbe {
    static var on = false
    static var counts: [String: Int] = [:]
    static func hit(_ screen: String?, _ what: String) {
        guard on else { return }
        counts["\(screen ?? "?").\(what)", default: 0] += 1
    }
    static func count(_ screen: String, _ what: String) -> Int { counts["\(screen).\(what)"] ?? 0 }
}

/// [perfui] A zero-size leaf that reports `screenActive` (on appear, on change, and `false` on disappear). Use it
/// instead of reading `screenActive` in a big view's body: an environment read there re-evaluates the whole view (and
/// re-measures its subtree) on every switch.
struct ScreenActiveHook: View {
    let onChange: (Bool) -> Void
    @ScreenActive private var active
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Color.clear.frame(width: 0, height: 0)
            .onAppear { onChange(active) }
            .onDisappear { onChange(false) }
            .onChange(of: active) { _, on in KeepAliveProbe.hit(_active.screenName, on ? "hook.on" : "hook.off"); onChange(on) }
    }
}

/// [aksearch] ScreenActiveHook that also passes the kept screen's name (probe counts in `onScreenShown` / `onScreenHidden`).
struct ScreenActiveHookNamed: View {
    let onChange: (String?, Bool) -> Void
    @ScreenActive private var active
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let name = _active.screenName
        Color.clear.frame(width: 0, height: 0)
            .onAppear { onChange(name, active) }
            .onDisappear { onChange(name, false) }
            .onChange(of: active) { _, on in onChange(name, on) }
    }
}

/// [perfui] Shows `content` only while the screen is active (keyboard shortcuts of a hidden kept-alive screen).
struct WhenScreenActive<Content: View>: View {
    @ViewBuilder let content: () -> Content
    @ScreenActive private var active
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if active {
            content()
                .onAppear { KeepAliveProbe.hit(_active.screenName, "when.on") }
                .onDisappear { KeepAliveProbe.hit(_active.screenName, "when.off") }
        }
    }
}

// MARK: [fixedlayout] lifecycle of kept-alive screens

extension View {
    /// `onAppear` for a screen root that may be kept alive: runs when the screen is shown (its first appear and every
    /// revisit). A kept screen gets no onAppear / onDisappear on a route switch, only `screenActive` changes.
    func onScreenShown(_ action: @escaping () -> Void) -> some View {
        background(ScreenActiveHookNamed { name, on in if on { KeepAliveProbe.hit(name, "shown"); action() } })
    }
    /// `onDisappear` for a screen root that may be kept alive: runs when the screen is hidden or torn down.
    func onScreenHidden(_ action: @escaping () -> Void) -> some View {
        background(ScreenActiveHookNamed { name, on in if !on { KeepAliveProbe.hit(name, "hidden"); action() } })
    }
    /// `.task` that runs only while the screen is shown (cancelled when it is hidden, started again on a revisit):
    /// polling loops must not run behind another screen.
    func screenTask(_ action: @escaping @MainActor @Sendable () async -> Void) -> some View {
        background(ScreenActiveTask(action: action))
    }
    /// `.keyboardShortcut` that is installed only while the screen is shown: a hidden kept-alive screen's buttons
    /// still answer their shortcuts otherwise.
    func screenShortcut(_ key: KeyEquivalent, modifiers: EventModifiers = .command) -> some View {
        modifier(ScreenShortcut(shortcut: KeyboardShortcut(key, modifiers: modifiers)))
    }
    func screenShortcut(_ shortcut: KeyboardShortcut) -> some View {
        modifier(ScreenShortcut(shortcut: shortcut))
    }
}

private struct ScreenActiveTask: View {
    let action: @MainActor @Sendable () async -> Void
    @ScreenActive private var active
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Color.clear.frame(width: 0, height: 0)
            .task(id: active) { if active { await action() } }
    }
}

private struct ScreenShortcut: ViewModifier {
    let shortcut: KeyboardShortcut
    @ScreenActive private var active
    func body(content: Content) -> some View {
        let _ = BodyProbe.hit(#fileID, #line)
        return content.keyboardShortcut(active ? shortcut : nil)
    }
}
