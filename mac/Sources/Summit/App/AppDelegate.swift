import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    var window: NSWindow!
    var model: AppModel!
    var snapshot: SnapshotOptions?
    var keyMonitor: Any?
    /// Detached screen windows (Windows agent, Shell/ShellWindows.swift).
    var windows: ShellWindows!

    func applicationDidFinishLaunching(_ n: Notification) {
        let t0 = Date()
        SummitFonts.register()
        KeyLoop.install()   // [aklower] text fields skip AppKit's AutoFill key-view walk on focus (SummitUI/FlatSearchBox.swift)
        LayoutTrace.startIfRequested()   // [uifix] SUMMIT_LAYOUT_TRACE=1: who asks for layout
        VizRenderer.prewarmInBackground()   // [aklight] the lighting stage's shaders, off the main thread (first Lighting visit)
        if ProcessInfo.processInfo.environment["SUMMIT_FRAME_TIMER"] != nil { FrameDriver.useTimer = true }   // [uifix] perf runs with the window hidden
        KitText.localize = { key, en, vars in L(key, en: en, vars) }
        snapshot = SnapshotOptions.parse(CommandLine.arguments)
        if UITest.isRequested {
            // Scripted-input tests (mac/UITests): headless like a snapshot, but events are synthesized and sent
            // to this window only. Never the real database (SUMMIT_CORE_DB must be a scratch copy).
            UITest.guardDatabase()
            NSApp.setActivationPolicy(.accessory)
            model = AppModel(route: Route(.library), snapshot: true)
            model.launchedAt = t0
            NSApp.mainMenu = MainMenu.build(model: model, delegate: self)
            makeWindow()
            // The relaunch half of the windows flow restores what the first run left (as a normal launch does).
            if (ProcessInfo.processInfo.environment["SUMMIT_UITEST"] ?? "").contains("windowsRelaunch") { windows.restore() }
            Task { await UITest.run(window: window as! SummitWindow, model: model, delegate: self) }
            return
        }
        if let s = snapshot {
            SnapshotDefaultsGuard.begin()   // [fixperf] a snapshot leaves the defaults as it found them
            NSApp.setActivationPolicy(.accessory)
            model = AppModel(route: Route(s.screen, s.param), snapshot: true)
        } else {
            NSApp.setActivationPolicy(.regular)
            model = AppModel()
        }
        model.launchedAt = t0
        NSApp.mainMenu = MainMenu.build(model: model, delegate: self)
        // [int] Launch warm-ups before the first window (Prewarm: 250 ms cap, the rest at idle).
        Prewarm.atLaunch("playlists table") { PLLaunchWarm.run() }   // [akplaylists] first-table cost paid before the window shows
        Prewarm.atLaunch("lighting") { LightLaunchWarm.run() }   // [aklight] keeps the hidden Lighting build's passes short
        if ProcessInfo.processInfo.environment["SUMMIT_NO_LAUNCH_WARM"] == nil {
            Prewarm.atLaunch("lighting glyphs") { LightPrewarm.atLaunch() }   // [aklight2] glyphs, off the main thread
        }
        Prewarm.runLaunch()
        makeWindow()
        if ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {   // [int] launch → first window (from process start)
            var kp = kinfo_proc(); var size = MemoryLayout<kinfo_proc>.stride; var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
            sysctl(&mib, 4, &kp, &size, nil, 0)
            let st = kp.kp_proc.p_starttime
            let start = Double(st.tv_sec) + Double(st.tv_usec) / 1e6
            FileHandle.standardError.write(String(format: "timing: launch→window %.1f ms (didFinishLaunching→window %.1f ms)\n", (Date().timeIntervalSince1970 - start) * 1000, Date().timeIntervalSince(t0) * 1000).data(using: .utf8)!)
        }
        if ProcessInfo.processInfo.environment["SUMMIT_LAUNCH_LOG"] != nil {   // [aklight2] launch → first frame on screen
            FileHandle.standardError.write(Data(String(format: "[launch] warm-ups %.1f ms: %@\n", Prewarm.launchMs, Prewarm.log.map { String(format: "%@ %.1f", $0.0, $0.1) }.joined(separator: ", ")).utf8))
            CATransaction.begin()
            CATransaction.setCompletionBlock {
                FileHandle.standardError.write(Data(String(format: "[launch] first frame %.1f ms after didFinishLaunching\n", Date().timeIntervalSince(t0) * 1000).utf8))
            }
            CATransaction.commit()
        }
        if let s = snapshot {
            Task { await SnapshotRunner.run(s, window: window, model: model) }
        } else {
            window.makeKeyAndOrderFront(nil)
            window.makeFirstResponder(nil)   // [swshell] AppKit focuses the search box: Space typed into it instead of playing
            Self.enterFullScreenAtLaunch(window)   // [uifix] Summit is used full screen: every launch starts there
            windows.restore()   // detached screen windows open at the last quit, where they were
            NSApp.activate(ignoringOtherApps: true)
            RuntimeWatchdog.shared.start()
            installKeyMonitor()
            SessionGuard.shared.launch(model) // [rec] crash recovery: restore decks/lights after an unexpected quit
            if !UITest.isRequested { SVPQueue.shared.attach(model) }   // [video] resume show-video jobs left by a quit or crash
            LiveSafety.runScripted(app: model) // [rec] SUMMIT_LIVE_TEST=1 measurement runs only
            // [changelog] first launch on a newer release: "Updated to Release N · See what's new" (once per release)
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [model] in CLGWindow.announceIfUpdated(model!.toasts) }
            Task {
                await model.start()
                if ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {
                    let lib = model.libraryLoadedAt.map { String(format: "%.3f", $0.timeIntervalSince(t0)) } ?? "-"
                    FileHandle.standardError.write("timing: launch→library \(lib)s (load \(String(format: "%.3f", model.library.lastLoadSeconds))s, \(model.library.tracks.count) tracks)\n".data(using: .utf8)!)
                }
            }
        }
    }

    /// [uifix] Default launch maximizes to `screen.visibleFrame` on the normal Space so Cmd+Tab, Dock, Menu Bar,
    /// and Force Quit remain reachable even if a display compositor stalls (ADR-0013). Native macOS Full Screen
    /// Spaces remain available via View › Enter Full Screen (⌃⌘F) or `window.launchNativeFullScreen = true`.
    static let launchNativeFullScreenKey = "window.launchNativeFullScreen"
    static func enterFullScreenAtLaunch(_ w: NSWindow) {
        w.collectionBehavior.insert(.fullScreenPrimary)
        guard ProcessInfo.processInfo.environment["SUMMIT_WINDOWED"] == nil, !w.styleMask.contains(.fullScreen) else { return }
        if UserDefaults.standard.bool(forKey: launchNativeFullScreenKey) {
            w.toggleFullScreen(nil)
            return
        }
        if let screen = w.screen ?? NSScreen.main {
            w.setFrame(screen.visibleFrame, display: true)
        }
    }

    func makeWindow() {
        let size = snapshot?.size ?? CGSize(width: 1440, height: 900)
        window = SummitWindow(contentRect: NSRect(origin: .zero, size: size),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                          backing: .buffered, defer: false)
        (window as? SummitWindow)?.exactSize = snapshot != nil
        window.title = "Summit"
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        window.backgroundColor = NSTokens.bg
        window.appearance = NSAppearance(named: .darkAqua)
        window.minSize = NSSize(width: 760, height: 480)
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.tabbingMode = .disallowed
        windows = ShellWindows(model: model, main: window)   // before the content: views observe it from their first render
        // [akshell] The shell is AppKit: no SwiftUI root view (regions and screens have hosting views of their own).
        window.contentView = ShellView(model: model)
        model.window = window
        if snapshot == nil && !UITest.isRequested {
            window.setFrameAutosaveName("SummitMain")
            if !window.setFrameUsingName("SummitMain") { window.center() }
        }
    }

    func windowWillReturnUndoManager(_ window: NSWindow) -> UndoManager? { model.undoManager(for: model.router.screen) }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    /// ⌘Q, the Dock and Apple events: while a deck plays or a recording runs, asked first.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard snapshot == nil, !UITest.isRequested, model != nil else { return .terminateNow }
        return MixGuard.shouldTerminate(over: windows?.keyWindow ?? window)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool { MixGuard.mayClose(sender, toasts: model.toasts) }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        // The main window was closed: it comes back also when another Summit window is open.
        if !flag || (!window.isVisible && !window.isMiniaturized) { window.makeKeyAndOrderFront(nil) }
        return true
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    /// Keys that work anywhere in the window unless you're typing: Space play/pause, ⌥← / ⌥→ back / forward,
    /// ⇧← / ⇧→ previous / next track. Mouse side buttons go back / forward.
    func installKeyMonitor() {
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .otherMouseDown]) { [weak self] e in
            guard let self else { return e }
            guard self.windows.owns(NSApp.keyWindow) else {   // a palette, sheet or tool window: only the text rule
                if let t = NSApp.keyWindow?.firstResponder as? NSText,
                   Self.textKey(e, e.modifierFlags.intersection([.command, .option, .control, .shift]), t) { return nil }
                return e
            }
            return self.handleKey(e)
        }
    }

    /// The window-wide keys (also called directly by the UI-test driver, whose window is never really key).
    /// Returns nil when the key was handled.
    func handleKey(_ e: NSEvent) -> NSEvent? {
        do {
            // The window in use (main or a detached screen window) and its router.
            let win: NSWindow = windows?.keyWindow ?? self.window
            guard win.attachedSheet == nil else { return e }
            let r = windows?.entry(window: win)?.router ?? self.model.router, p = self.model.player
            if e.type == .otherMouseDown {
                if e.buttonNumber == 3 { r.back(); return nil }
                if e.buttonNumber == 4 { r.forward(); return nil }
                return e
            }
            let mods0 = e.modifierFlags.intersection([.command, .option, .control, .shift])
            if e.keyCode == 2, mods0 == [.control, .option, .shift] {   // ⌃⌥⇧D: help layer, works anywhere
                HelpLayer.shared.toggle()
                self.model.toasts.show(HelpLayer.shared.isOn ? L("helpOn") : L("helpOff"))
                return nil
            }
            if let text = win.firstResponder as? NSText {   // typing in a field / text view
                return Self.textKey(e, mods0, text) ? nil : e
            }
            let mods = mods0
            if win.firstResponder is TagPanelList, e.keyCode == 49, mods0.isEmpty { return e }   // Space ticks the tag
            // [swshell] Like Space below: on the mix screens (here, or in their own window) no key starts the player.
            let mixing = r.screen == .perform || r.screen == .lighting || windows?.entry(slot: .perform) != nil || windows?.entry(slot: .lighting) != nil
            switch (e.keyCode, mods) {
            case (53, []) where windows?.entry(window: win)?.isBorderlessFullScreen == true:
                if let entry = windows?.entry(window: win) { windows?.exitBorderlessFullScreen(entry) }
            case (53, []) where self.model.toasts.current != nil: self.model.toasts.dismiss()   // Esc: dismiss the toast
            case (53, []) where r.screen == .perform && PerformFocus.shared.browseOn: PerformFocus.shared.setBrowse(false)
            case (49, []) where r.screen == .lighting && SVPQueue.shared.handleSpace(): break   // [video] Space plays the selected show video
            case (49, []) where r.screen == .perform: PerformFocus.shared.toggleBrowse()   // Space on Perform: rekordbox-style full-height browse toggle
            case (49, []) where r.screen == .lighting: break  // Lighting: Space never starts the player over the mix
            case (49, []) where windows?.entry(slot: .perform) != nil: break   // …nor while Perform is open in its own window
            case (49, []) where windows?.entry(slot: .lighting) != nil: break  // …or Lighting (it plays the decks too)
            case (49, []): p.toggle()                    // Space
            case (123, [.option]): r.back()              // ⌥←
            case (124, [.option]): r.forward()           // ⌥→
            case (123, [.shift]) where mixing, (124, [.shift]) where mixing,
                 (123, [.command]) where mixing, (124, [.command]) where mixing: break
            case (123, [.shift]): p.previous()           // ⇧←
            case (124, [.shift]): p.next()               // ⇧→
            default: return e
            }
            return nil
        }
    }

    /// [swshell] ⌘← ⌘→ ⌘↑ ⌘↓ (with or without ⇧) while typing move the insertion point, as everywhere on the Mac. The
    /// Controls menu has the same keys (previous / next track, volume) and menus are asked before the text: ⌘→ at the end
    /// of a search skipped the playing track. True = the text took it.
    static func textKey(_ e: NSEvent, _ mods: NSEvent.ModifierFlags, _ text: NSText) -> Bool {
        guard e.type == .keyDown, (123...126).contains(e.keyCode), mods == [.command] || mods == [.command, .shift],
              text.isEditable else { return false }
        text.keyDown(with: e)
        return true
    }

    func windowDidBecomeKey(_ n: Notification) {
        guard snapshot == nil, !UITest.isRequested, model != nil else { return }
        Task { await model.pickUpPlaylistEdits() }
    }
}

/// The main window. `uitestKey` makes it report itself as key during UI tests (so SwiftUI focus, key handling and
/// first-mouse behave as in a real key window) without asking the window server for key status: the user's real
/// keyboard and mouse never reach it.
final class SummitWindow: NSWindow {
    var uitestKey = false
    /// True while a detached `.visualizer` window occupies borderless full screen on the normal Space (ADR-0013).
    var isBorderlessFullScreen = false
    override var isKeyWindow: Bool { uitestKey || super.isKeyWindow }
    override var isMainWindow: Bool { uitestKey || super.isMainWindow }
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
    /// [swshell] A snapshot keeps the size it was asked for: AppKit cut a 1512x982 window to the display's visible height
    /// (869 pt below the menu bar and above the Dock), so "full-screen" snapshots showed a layout nobody uses.
    var exactSize = false
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect {
        (exactSize || isBorderlessFullScreen) ? r : super.constrainFrameRect(r, to: screen)
    }
    override func toggleFullScreen(_ sender: Any?) {
        // Always allow exiting native macOS full screen if a window entered it externally.
        if styleMask.contains(.fullScreen) {
            super.toggleFullScreen(sender)
            return
        }
        if let sw = ShellWindows.shared, let entry = sw.entry(window: self) {
            if entry.kind == .visualizer || entry.isBorderlessFullScreen {
                sw.toggleFullScreen(entry)
                return
            }
            if NSApp.windows.contains(where: { $0 !== self && $0.styleMask.contains(.fullScreen) }) {
                RuntimeWatchdog.shared.logWindowEvent("blocked dual native full screen kind=\(entry.kind.key)")
                sw.toggleFullScreen(entry)
                return
            }
        } else if NSApp.windows.contains(where: { $0 !== self && $0.styleMask.contains(.fullScreen) }) {
            RuntimeWatchdog.shared.logWindowEvent("blocked dual native full screen window=main")
            if let screen = self.screen ?? NSScreen.main {
                setFrame(screen.visibleFrame, display: true)
            }
            return
        }
        super.toggleFullScreen(sender)
    }
}
