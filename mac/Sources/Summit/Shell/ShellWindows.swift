import AppKit
import SummitKit
import SummitUI
import SwiftUI

// Detachable screens (Windows agent). Any sidebar screen, and the Lighting visualizer on its own, can live in a window
// of its own: drag a sidebar item out of the window, right-click › Open in New Window, ⇧⌘N on the current screen, or
// the visualizer's pop-out button. Every window shares the one AppModel (engine, stores, Perform state); each detached
// window only has its own Router, pinned to its screen. A screen is shown in one window at a time (screens keep their
// state in shared models): navigating to a detached screen brings its window forward instead. Open windows, their
// frames and displays (and full screen) are restored at launch. Hidden content costs nothing: a closed window drops
// its content, and a miniaturised window (or closed main window) parks it. Occlusion changes never swap `contentView`
// because VizStageView, FrameDriver, and PerformWaveClock pause themselves while occluded.

/// What a detached window shows.
enum ShellWindowKind: Hashable, Codable {
    case screen(Screen)
    /// The Lighting visualizer alone (the 3D stage), e.g. full screen on a projector while programming in the main window.
    case visualizer

    var key: String {
        switch self {
        case .screen(let s): return "screen." + s.windowSlot.rawValue
        case .visualizer: return "visualizer"
        }
    }

    @MainActor var title: String {
        switch self {
        case .screen(let s): return s.windowSlot == .library ? Screen.library.title : s.title
        case .visualizer: return L("shell.win.visualizer", en: "Visualizer")
        }
    }

    var symbol: String {
        switch self {
        case .screen(let s): return s.symbol
        case .visualizer: return "cube.transparent"
        }
    }
}

extension Screen {
    /// Screens that share one view (and its state) share a window: Library and Liked.
    var windowSlot: Screen { self == .liked ? .library : self }
}

/// One detached window.
@MainActor @Observable
final class ShellWindowEntry: Identifiable {
    let id = UUID()
    let kind: ShellWindowKind
    let router: Router
    var isFullScreen = false
    /// Detached `.visualizer` windows use borderless full screen in the normal Space (no native Space trap, ADR-0013).
    var isBorderlessFullScreen = false
    @ObservationIgnored fileprivate var borderlessSavedFrame: NSRect?
    @ObservationIgnored fileprivate var borderlessSavedStyleMask: NSWindow.StyleMask?
    @ObservationIgnored fileprivate var borderlessDisplayID: UInt32?
    @ObservationIgnored var window: SummitWindow!
    @ObservationIgnored var host: NSView!
    /// It was full screen on a display that isn't connected now: saved as it was, so it goes back there next time.
    @ObservationIgnored var waiting: ShellWindowState?
    @ObservationIgnored fileprivate var delegate: ShellWindowDelegate?

    init(kind: ShellWindowKind, param: String?) {
        self.kind = kind
        let screen: Screen = { if case .screen(let s) = kind { return s }; return .lighting }()
        router = Router(initial: Route(screen, param), persist: false)
    }

    var slot: Screen? { if case .screen(let s) = kind { return s.windowSlot }; return nil }
}

/// The saved state of a detached window (UserDefaults `windows.detached`).
struct ShellWindowState: Codable, Equatable {
    var kind: ShellWindowKind
    var param: String?
    /// `NSWindow.frameDescriptor`: the frame and the display it was on (as frame autosave stores it).
    var frame: String?
    /// The display (CGDirectDisplayID) and its name, so the window goes back to the same monitor when it's connected.
    var display: UInt32?
    var displayName: String?
    var fullScreen = false
}

@MainActor @Observable
final class ShellWindows {
    /// The app's window manager (set at launch; nil in tools that have no windows).
    static private(set) var shared: ShellWindows?
    static func setSharedForTests(_ w: ShellWindows?) { shared = w }

    let model: AppModel
    @ObservationIgnored weak var main: NSWindow?
    private(set) var entries: [ShellWindowEntry] = []
    /// The Summit window the user last worked in (nil = the main window): toasts and sheets show there.
    private(set) var activeID: UUID?
    /// Content parked while its window is miniaturised (or the main window is closed): window -> host view.
    @ObservationIgnored private var parked: [ObjectIdentifier: (host: NSView, placeholder: NSView)] = [:]
    @ObservationIgnored nonisolated(unsafe) private var observers: [NSObjectProtocol] = []
    @ObservationIgnored private var watching: [ObjectIdentifier: [NSObjectProtocol]] = [:]
    @ObservationIgnored private var terminating = false
    @ObservationIgnored private var restoring = false
    let store: UserDefaults?
    static let stateKey = "windows.detached"
    /// UI tests: windows are invisible and click-through, nothing is made key.
    let testMode = UITest.isRequested

    init(model: AppModel, main: NSWindow) {
        self.model = model
        self.main = main
        if UITest.isRequested { store = UserDefaults(suiteName: "summit.uitest.windows") }
        else if model.snapshot { store = nil }
        else { store = .standard }
        Self.shared = self
        model.router.redirect = { [weak self] r in self?.redirect(r, from: nil) ?? false }
        watch(main, host: main.contentView)
        let nc = NotificationCenter.default
        observers.append(nc.addObserver(forName: NSWindow.didBecomeKeyNotification, object: nil, queue: .main) { [weak self] n in
            MainActor.assumeIsolated { self?.windowBecameKey(n.object as? NSWindow) }
        })
        observers.append(nc.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.terminating = true; self?.save() }
        })
        observers.append(nc.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.reconcileScreens() }
        })
    }

    deinit {
        let nc = NotificationCenter.default
        for o in observers { nc.removeObserver(o) }
    }

    // MARK: queries

    func entry(slot: Screen) -> ShellWindowEntry? { entries.first { $0.slot == slot.windowSlot } }
    func entry(kind: ShellWindowKind) -> ShellWindowEntry? { entries.first { $0.kind.key == kind.key } }
    func entry(window: NSWindow?) -> ShellWindowEntry? { entries.first { $0.window === window } }
    func isOpen(_ kind: ShellWindowKind) -> Bool { entry(kind: kind) != nil }
    /// Is this one of Summit's windows (main or detached)?
    func owns(_ w: NSWindow?) -> Bool { w != nil && (w === main || entry(window: w) != nil) }
    /// The router of the window that has focus (the main router when it's the main window or none).
    var activeRouter: Router { entries.first { $0.id == activeID }?.router ?? model.router }
    var activeEntry: ShellWindowEntry? { entries.first { $0.id == activeID } }

    /// The key Summit window: the real key window, or in UI tests the window that reports itself as key.
    var keyWindow: NSWindow? {
        if let k = NSApp.keyWindow, owns(k) { return k }
        if testMode { return entries.first { $0.window.uitestKey }?.window ?? main }
        return nil
    }

    // MARK: opening

    /// Open `kind` in its own window (or bring its window forward when it already has one). `at`: where the window's
    /// top-left corner goes (screen coordinates), e.g. where a sidebar item was dropped.
    @discardableResult
    func open(_ kind: ShellWindowKind, param: String? = nil, at: NSPoint? = nil, state: ShellWindowState? = nil) -> ShellWindowEntry {
        if let e = entry(kind: kind) {
            if let param, e.router.route.param != param { e.router.go(Route(e.router.screen, param)) }
            focus(e)
            return e
        }
        let e = ShellWindowEntry(kind: kind, param: param)
        // The main window was showing it: go back to where it was before (its content moves to the new window).
        if case .screen(let s) = kind, model.router.screen.windowSlot == s.windowSlot {
            model.router.leave(to: { $0.screen.windowSlot != s.windowSlot && self.entry(slot: $0.screen) == nil },
                               fallback: Route(Screen.sidebarOrder.first { $0.windowSlot != s.windowSlot && self.entry(slot: $0) == nil } ?? .settings))
        }
        e.router.redirect = { [weak self, weak e] r in
            guard let self, let e else { return false }
            return self.redirect(r, from: e)
        }
        e.router.onChange = { [weak self] _ in self?.save() }
        let w = SummitWindow(contentRect: NSRect(x: 0, y: 0, width: 960, height: 640),
                             styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                             backing: .buffered, defer: false)
        w.title = "Summit — " + kind.title
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.titlebarSeparatorStyle = .none
        w.backgroundColor = NSTokens.bg
        w.appearance = NSAppearance(named: .darkAqua)
        w.minSize = NSSize(width: 480, height: 320)
        w.isReleasedWhenClosed = false
        w.tabbingMode = .disallowed
        // Detached visualizer stays on the normal desktop Space (no native Space trap, ADR-0013).
        w.collectionBehavior = kind == .visualizer ? [.managed] : [.fullScreenPrimary, .managed]
        let d = ShellWindowDelegate(manager: self, entry: e)
        e.delegate = d
        w.delegate = d
        let host = ShellDetachedView(entry: e, model: model)   // [akshell] AppKit host
        w.contentView = host
        e.window = w
        e.host = host
        if let s = state, s.fullScreen, !Self.fullScreenAgain(s, displays: Self.displays) { e.waiting = s }
        entries.append(e)
        place(e, at: at, state: state)
        watch(w, host: host)
        if testMode {
            w.alphaValue = 0
            w.ignoresMouseEvents = true
            w.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
            w.orderBack(nil)
        } else {
            w.makeKeyAndOrderFront(nil)
            // Only on the display it filled: without the projector it would cover the laptop's screen in the middle of a gig.
            if let s = state, Self.fullScreenAgain(s, displays: Self.displays) {
                let targetScreen = s.display.flatMap { id in NSScreen.screens.first(where: { $0.displayID == id }) } ?? w.screen ?? NSScreen.main
                DispatchQueue.main.async { [weak self, weak e] in
                    guard let self, let e else { return }
                    if e.kind == .visualizer, let targetScreen {
                        self.enterBorderlessFullScreen(e, on: targetScreen)
                    } else if let targetScreen {
                        w.setFrame(targetScreen.visibleFrame, display: true)
                    }
                }
            }
        }
        RuntimeWatchdog.shared.logWindowEvent("open kind=\(kind.key) display=\(w.screen?.displayID ?? 0) fs=\(state?.fullScreen == true)")
        activeID = e.id
        save()
        return e
    }

    /// Enter borderless full screen on the normal desktop Space (no SkyLight full-screen Space transition, ADR-0013).
    func enterBorderlessFullScreen(_ e: ShellWindowEntry, on screen: NSScreen? = nil) {
        guard let w = e.window, !e.isBorderlessFullScreen, !w.styleMask.contains(.fullScreen) else { return }
        let target = screen ?? w.screen ?? NSScreen.main
        guard let target else { return }
        let prevResponder = w.firstResponder
        e.waiting = nil
        e.borderlessSavedFrame = w.frame
        e.borderlessSavedStyleMask = w.styleMask
        e.borderlessDisplayID = target.displayID
        e.delegate?.preFullScreenFrame = w.frameDescriptor
        e.isBorderlessFullScreen = true
        e.isFullScreen = true
        w.isBorderlessFullScreen = true
        w.styleMask = [.borderless]
        w.level = .normal
        w.setFrame(target.frame, display: true)
        if let prevResponder, prevResponder !== w { w.makeFirstResponder(prevResponder) }
        RuntimeWatchdog.shared.logWindowEvent("borderless-fs enter kind=\(e.kind.key) display=\(target.displayID ?? 0) \(Int(target.frame.width))x\(Int(target.frame.height))")
        save()
    }

    func exitBorderlessFullScreen(_ e: ShellWindowEntry) {
        guard let w = e.window, e.isBorderlessFullScreen else { return }
        let prevResponder = w.firstResponder
        let restoreStyle = e.borderlessSavedStyleMask ?? [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
        let restoreFrame = e.borderlessSavedFrame
        e.isBorderlessFullScreen = false
        e.isFullScreen = false
        w.isBorderlessFullScreen = false
        w.styleMask = restoreStyle
        w.title = "Summit — " + e.kind.title
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.titlebarSeparatorStyle = .none
        if let restoreFrame { w.setFrame(restoreFrame, display: true) }
        if let prevResponder, prevResponder !== w { w.makeFirstResponder(prevResponder) }
        e.borderlessSavedFrame = nil
        e.borderlessSavedStyleMask = nil
        e.borderlessDisplayID = nil
        e.delegate?.preFullScreenFrame = nil
        RuntimeWatchdog.shared.logWindowEvent("borderless-fs exit kind=\(e.kind.key) display=\(w.screen?.displayID ?? 0)")
        save()
    }

    func toggleFullScreen(_ e: ShellWindowEntry) {
        if e.window.styleMask.contains(.fullScreen) {
            e.window.toggleFullScreen(nil)
            return
        }
        if e.isBorderlessFullScreen {
            exitBorderlessFullScreen(e)
            return
        }
        if e.kind == .visualizer || NSApp.windows.contains(where: { $0 !== e.window && $0.styleMask.contains(.fullScreen) }) {
            enterBorderlessFullScreen(e)
        } else {
            e.window.toggleFullScreen(nil)
        }
    }

    /// Reconcile borderless full-screen windows when monitors are unplugged or resized (ADR-0013).
    func reconcileScreens(_ screens: [NSScreen] = NSScreen.screens) {
        let displays = screens.compactMap { s in s.displayID.map { (id: $0, frame: s.frame) } }
        reconcileDisplays(displays, fallbackVisibleFrame: (NSScreen.main ?? screens.first)?.visibleFrame)
    }

    func reconcileDisplays(_ displays: [(id: UInt32, frame: NSRect)], fallbackVisibleFrame: NSRect?) {
        guard !displays.isEmpty else { return }
        for e in entries where e.isBorderlessFullScreen {
            guard let w = e.window else { continue }
            let matched = displays.first { d in
                if let bid = e.borderlessDisplayID { return bid == d.id }
                return d.frame.intersects(w.frame)
            }
            if let matched {
                if w.frame != matched.frame {
                    w.setFrame(matched.frame, display: true)
                    RuntimeWatchdog.shared.logWindowEvent("borderless-fs-refit kind=\(e.kind.key) display=\(matched.id) \(Int(matched.frame.width))x\(Int(matched.frame.height))")
                }
            } else {
                exitBorderlessFullScreen(e)
                if let fallback = fallbackVisibleFrame {
                    var r = w.frame
                    r.size.width = min(r.width, fallback.width)
                    r.size.height = min(r.height, fallback.height)
                    r.origin.x = min(max(r.origin.x, fallback.minX), max(fallback.minX, fallback.maxX - r.width))
                    r.origin.y = min(max(r.origin.y, fallback.minY), max(fallback.minY, fallback.maxY - r.height))
                    w.setFrame(r, display: true)
                }
                if let main = NSApp.mainWindow, main !== w {
                    w.order(.below, relativeTo: main.windowNumber)
                }
                save()
                RuntimeWatchdog.shared.logWindowEvent("borderless-fs-reconciled display-removed kind=\(e.kind.key)")
            }
        }
    }

    private static var displays: [UInt32] { NSScreen.screens.compactMap(\.displayID) }
    static func fullScreenAgain(_ s: ShellWindowState, displays: [UInt32]) -> Bool {
        s.fullScreen && (s.display.map(displays.contains) ?? true)
    }

    /// Where a new window goes: its saved frame and display, else at the drop point, else cascaded from the main window.
    private func place(_ e: ShellWindowEntry, at: NSPoint?, state: ShellWindowState?) {
        let w = e.window!
        if let s = state, let f = s.frame {
            w.setFrame(from: f)
            // Back on the same monitor when it's connected (setFrame(from:) keeps the frame on *a* screen).
            if let id = s.display, let screen = NSScreen.screens.first(where: { $0.displayID == id }), w.screen != screen {
                let vf = screen.visibleFrame
                var r = w.frame
                r.size.width = min(r.width, vf.width); r.size.height = min(r.height, vf.height)
                r.origin = NSPoint(x: vf.midX - r.width / 2, y: vf.midY - r.height / 2)
                w.setFrame(r, display: false)
            }
            return
        }
        if testMode {
            let o = NSScreen.screens.first?.frame.origin ?? .zero
            w.setFrame(NSRect(x: o.x + 40, y: o.y + 40, width: 1100, height: 720), display: false)
            return
        }
        if let p = at {
            w.setFrameTopLeftPoint(NSPoint(x: p.x - 60, y: p.y + 14))
        } else if let m = main {
            w.setFrameTopLeftPoint(w.cascadeTopLeft(from: NSPoint(x: m.frame.minX + 40, y: m.frame.maxY - 40)))
        } else {
            w.center()
        }
        // Keep it on a screen.
        if let screen = w.screen ?? NSScreen.main {
            let vf = screen.visibleFrame
            var r = w.frame
            r.origin.x = min(max(r.origin.x, vf.minX), vf.maxX - min(r.width, vf.width))
            r.origin.y = min(max(r.origin.y, vf.minY), vf.maxY - min(r.height, vf.height))
            w.setFrame(r, display: false)
        }
    }

    /// ⇧⌘N: the main window's current screen into its own window.
    func detachCurrent() {
        guard activeEntry == nil else { return }
        open(.screen(model.router.screen), param: model.router.route.param)
    }

    /// Bring a window forward (and make it the one toasts go to).
    func focus(_ e: ShellWindowEntry) {
        activeID = e.id
        if testMode { return }
        if e.window.isMiniaturized { e.window.deminiaturize(nil) }
        e.window.makeKeyAndOrderFront(nil)
    }

    func focusMain() {
        activeID = nil
        if testMode { return }
        main?.makeKeyAndOrderFront(nil)
    }

    /// "Back to main window": close this window and show its screen in the main window.
    func returnToMain(_ e: ShellWindowEntry) {
        let r = e.router.route
        close(e)
        if case .screen = e.kind { model.router.go(r) } else { model.router.go(.lighting) }
        focusMain()
    }

    /// Close a window: it's forgotten (not restored next launch) and its content is torn down.
    func close(_ e: ShellWindowEntry) {
        guard entries.contains(where: { $0 === e }) else { return }
        e.window.close()   // → windowWillClose → forget
    }

    fileprivate func forget(_ e: ShellWindowEntry) {
        guard let i = entries.firstIndex(where: { $0 === e }) else { return }
        // Quitting closes windows too: keep them for next launch.
        if !terminating { entries.remove(at: i) }
        let w = e.window!
        RuntimeWatchdog.shared.logWindowEvent("close kind=\(e.kind.key) display=\(w.screen?.displayID ?? 0)")
        unwatch(w)
        // Tear the screen down now (Metal views, display links, timers stop): nothing of it lives on.
        w.contentView = nil
        w.delegate = nil
        e.host = nil   // (it holds the entry, which held it: the whole screen stayed in memory)
        if activeID == e.id { activeID = nil }
        if !terminating { save() }
    }

    // MARK: navigation between windows

    /// A router is asked to show `r`. Returns true when another window handles it (the screen lives there).
    private func redirect(_ r: Route, from: ShellWindowEntry?) -> Bool {
        let src = from?.router ?? model.router
        if let from {
            guard r.screen.windowSlot != from.slot || from.kind == .visualizer else { return false }
            if let other = entry(slot: r.screen) {
                forward(r, from: src, to: other.router)
                focus(other)
            } else {
                forward(r, from: src, to: model.router)
                focusMain()
            }
            return true
        }
        guard let target = entry(slot: r.screen) else { return false }
        forward(r, from: src, to: target.router)
        focus(target)
        return true
    }

    private func forward(_ r: Route, from src: Router, to dst: Router) {
        if src.submittingSearch {   // a search from the top bar: the Search screen elsewhere runs it
            dst.searchQuery = src.searchQuery
            dst.searchSubmitToken += 1
        }
        if dst.route != r { dst.go(r) }
    }

    // MARK: key / active window

    private func windowBecameKey(_ w: NSWindow?) {
        guard let w else { return }
        if w === main { activeID = nil; unpark(w) }
        else if let e = entry(window: w) { activeID = e.id; unpark(w) }
    }

    /// UI tests: pretend `e` (nil = main) is the key window.
    func testActivate(_ e: ShellWindowEntry?) {
        (main as? SummitWindow)?.uitestKey = e == nil
        for x in entries { x.window.uitestKey = x === e }
        activeID = e?.id
    }

    // MARK: parking (zero cost for hidden content)

    private func watch(_ w: NSWindow, host: NSView?) {
        guard !model.snapshot || testMode else { return }
        let nc = NotificationCenter.default
        let id = ObjectIdentifier(w)
        for name in [NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification,
                     NSWindow.didBecomeMainNotification, NSWindow.didExposeNotification,
                     NSWindow.didChangeOcclusionStateNotification, NSWindow.willCloseNotification] {
            watching[id, default: []].append(nc.addObserver(forName: name, object: w, queue: .main) { [weak self, weak w] n in
                MainActor.assumeIsolated {
                    guard let self, let w else { return }
                    self.windowStateChanged(w, n.name)
                }
            })
        }
    }

    private func unwatch(_ w: NSWindow) {
        parked[ObjectIdentifier(w)] = nil
        watching.removeValue(forKey: ObjectIdentifier(w))?.forEach(NotificationCenter.default.removeObserver)
    }

    private func windowStateChanged(_ w: NSWindow, _ name: Notification.Name) {
        switch name {
        case NSWindow.didMiniaturizeNotification: park(w)
        case NSWindow.didDeminiaturizeNotification, NSWindow.didBecomeMainNotification, NSWindow.didExposeNotification:
            unpark(w)
        case NSWindow.willCloseNotification: if w === main { park(w) }
        case NSWindow.didChangeOcclusionStateNotification:
            // Never swap contentView for a blank placeholder on occlusion notifications: macOS can emit
            // transient/stale occlusion flips on multi-window or multi-display setups, and VizStageView /
            // FrameDriver / PerformWaveClock already pause themselves while occluded.
            guard !testMode else { return }
            if w.occlusionState.contains(.visible) { unpark(w) }
        default: break
        }
    }

    /// Take the window's content out of it (the SwiftUI views keep their state; NSViews see `window == nil` and stop
    /// their display links and Metal work). A sheet or a full-screen window stays as it is.
    func park(_ w: NSWindow) {
        let id = ObjectIdentifier(w)
        let isBorderlessFS = entry(window: w)?.isBorderlessFullScreen == true
        guard parked[id] == nil, w.attachedSheet == nil, (!w.styleMask.contains(.fullScreen) && !isBorderlessFS) || w.isMiniaturized,
              let host = w.contentView else { return }
        let ph = NSView(frame: host.frame)
        ph.wantsLayer = true
        ph.layer?.backgroundColor = NSTokens.bg.cgColor
        parked[id] = (host, ph)
        w.contentView = ph
    }

    func unpark(_ w: NSWindow) {
        let id = ObjectIdentifier(w)
        guard let p = parked.removeValue(forKey: id), w.contentView === p.placeholder else { return }
        p.host.frame = p.placeholder.frame
        w.contentView = p.host
    }

    func isParked(_ w: NSWindow) -> Bool { parked[ObjectIdentifier(w)] != nil }

    // MARK: persistence

    func state(of e: ShellWindowEntry) -> ShellWindowState {
        if var s = e.waiting { s.kind = e.kind; s.param = e.router.route.param; return s }
        let screen = e.window.screen
        return ShellWindowState(kind: e.kind, param: e.router.route.param,
                                frame: e.isFullScreen ? e.savedFrame ?? e.window.frameDescriptor : e.window.frameDescriptor,
                                display: screen?.displayID, displayName: screen?.localizedName, fullScreen: e.isFullScreen)
    }

    func save() {
        guard let store, !restoring else { return }
        let list = entries.map(state(of:))
        if let d = try? JSONEncoder().encode(list) { store.set(d, forKey: Self.stateKey) }
    }

    func savedStates() -> [ShellWindowState] {
        guard let d = store?.data(forKey: Self.stateKey), let l = try? JSONDecoder().decode([ShellWindowState].self, from: d) else { return [] }
        return l
    }

    /// At launch: reopen the windows that were open when Summit quit, where they were.
    func restore() {
        let list = savedStates()
        restoring = true
        for s in list where entry(kind: s.kind) == nil { open(s.kind, param: s.param, state: s) }
        restoring = false
        if !testMode { main?.makeKeyAndOrderFront(nil) }
        activeID = nil
        save()
    }

    /// Tests: forget the saved windows.
    func clearSaved() { store?.removeObject(forKey: Self.stateKey) }

    /// Tests: what quitting does (windows close but are remembered).
    func simulateQuit() {
        save()
        terminating = true
        for e in entries { e.window.close() }
        entries.removeAll()
        terminating = false
        activeID = nil
    }
}

extension ShellWindowEntry {
    /// The frame before full screen (saved so the window comes back windowed at its own size).
    var savedFrame: String? {
        get { delegate?.preFullScreenFrame }
    }
}

/// Window delegate of a detached window.
@MainActor
final class ShellWindowDelegate: NSObject, NSWindowDelegate {
    weak var manager: ShellWindows?
    weak var entry: ShellWindowEntry?
    var preFullScreenFrame: String?

    init(manager: ShellWindows, entry: ShellWindowEntry) { self.manager = manager; self.entry = entry }

    func windowWillReturnUndoManager(_ window: NSWindow) -> UndoManager? { entry.flatMap { manager?.model.undoManager(for: $0.router.screen) } }
    /// Perform in its own window: closing it takes the decks off screen mid-set.
    func windowShouldClose(_ w: NSWindow) -> Bool {
        guard let m = manager?.model, entry?.slot == .perform else { return true }
        return MixGuard.mayClose(w, toasts: m.toasts)
    }
    func windowWillClose(_ n: Notification) { if let e = entry { manager?.forget(e) } }
    func windowDidMove(_ n: Notification) { if entry?.isFullScreen == false { manager?.save() } }
    func windowDidEndLiveResize(_ n: Notification) { if entry?.isFullScreen == false { manager?.save() } }
    func windowDidChangeScreen(_ n: Notification) { manager?.save() }
    func windowWillEnterFullScreen(_ n: Notification) {
        preFullScreenFrame = entry?.window.frameDescriptor
        entry?.waiting = nil   // the user's own choice of display now
    }
    func windowDidEnterFullScreen(_ n: Notification) { entry?.isFullScreen = true; manager?.save() }
    func windowDidExitFullScreen(_ n: Notification) { entry?.isFullScreen = false; preFullScreenFrame = nil; manager?.save() }
}

extension NSScreen {
    var displayID: UInt32? { (deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value }
}

extension ShellWindows {
    /// View › screen (⌘1…): its window when it has one, else the main window.
    func show(_ s: Screen) {
        if let e = entry(slot: s) { if s != e.router.screen { e.router.go(s) }; focus(e) }
        else { model.router.go(s); focusMain() }
    }
}

/// Keeps the Window menu's commands named after what they act on ("Open Lighting in New Window").
@MainActor
final class ShellWindowMenu: NSObject, NSMenuDelegate {
    static let shared = ShellWindowMenu()
    private weak var openItem: NSMenuItem?
    private weak var backItem: NSMenuItem?

    func attach(_ menu: NSMenu, open: NSMenuItem, back: NSMenuItem) {
        menu.delegate = self
        openItem = open; backItem = back
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        guard let w = ShellWindows.shared else { return }
        let active = w.activeEntry
        openItem?.title = active == nil
            ? L("shell.win.openNamed", en: "Open {name} in New Window", ["name": w.model.router.screen.windowSlot.title])
            : L("shell.win.open", en: "Open in New Window")
        openItem?.isEnabled = active == nil
        backItem?.title = active.map { L("shell.win.backNamed", en: "Move {name} Back to Main Window", ["name": $0.kind.title]) }
            ?? L("shell.win.back", en: "Back to main window")
        backItem?.isEnabled = active != nil
    }
}
