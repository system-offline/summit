import AppKit
import SummitKit
import SummitUI

/// The menu bar: standard Mac menus plus Summit's commands with their shortcuts.
@MainActor
enum MainMenu {
    static func build(model: AppModel, delegate: AppDelegate) -> NSMenu {
        let main = NSMenu()
        func menu(_ title: String, _ items: [NSMenuItem]) {
            let top = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let m = NSMenu(title: title)
            items.forEach(m.addItem)
            top.submenu = m
            main.addItem(top)
        }
        func item(_ title: String, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
            let i = ClosureMenuItem(title: title, key: key, action: run)
            i.keyEquivalentModifierMask = mods
            return i
        }
        func std(_ title: String, _ sel: Selector, _ key: String, _ mods: NSEvent.ModifierFlags = .command) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: sel, keyEquivalent: key)
            i.keyEquivalentModifierMask = mods
            return i
        }
        let r = model.router, p = model.player

        menu("Summit", [
            std("About Summit", #selector(NSApplication.orderFrontStandardAboutPanel(_:)), ""),
            .separator(),
            item("Settings…", ",") { MixGuard.openSettings(model) },
            PracticeModeMenuItem(),
            .separator(),
            std("Hide Summit", #selector(NSApplication.hide(_:)), "h"),
            std("Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]),
            std("Show All", #selector(NSApplication.unhideAllApplications(_:)), ""),
            .separator(),
            std("Quit Summit", #selector(NSApplication.terminate(_:)), "q"),
        ])
        menu("File", [
            item("New Playlist", "n") { Task { await model.newPlaylist() } },
            item("New Folder", "n", [.command, .option]) {   // ⇧⌘N opens the screen in a new window (Windows agent)
                Task { if let id = await model.playlists.createFolder(name: "New Folder"), (ShellWindows.shared?.activeRouter ?? r).screen != .perform { r.go(.playlists, "folder:\(id)") } }
            },
            .separator(),
            item("Reload Library", "r") { Task { await model.reload() } },
            .separator(),
            std("Close Window", #selector(NSWindow.performClose(_:)), "w"),
        ])
        menu("Edit", [
            std("Undo", Selector(("undo:")), "z"),
            std("Redo", Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            std("Cut", #selector(NSText.cut(_:)), "x"),
            std("Copy", #selector(NSText.copy(_:)), "c"),
            std("Paste", #selector(NSText.paste(_:)), "v"),
            std("Select All", #selector(NSText.selectAll(_:)), "a"),
            .separator(),
            item("Find…", "f") {
                let active = ShellWindows.shared?.activeRouter ?? r
                if active.screen == .perform {
                    NotificationCenter.default.post(name: Notification.Name("summit.perform.focusBrowserSearch"), object: nil)
                } else {
                    active.focusSearch()
                }
            },
            .separator(),
            item(TagS.tagSelection, "t") { TagsUI.shared.openPalette() },   // [tagui] ⌘T: tag the selected tracks
            item(TagPanelS.menuItem, "t", [.command, .option]) { TagPanelPrefs.toggle() },   // [tagpanel] ⌥⌘T
        ])
        var view: [NSMenuItem] = [
            item(ShellPaletteS.menu, "k") { ShellPalette.shared.toggle(model) },   // [swshell] ⌘K
            .separator(),
            item("Toggle Sidebar", "s", [.command, .control]) {
                ShellPrefs.toggleCollapsed()   // [akshell] FastPrefs suite
            },
            item(FocusS.menuMix, "f", [.command, .option]) { PerformFocus.shared.toggleMix() },   // [mixfocus] ⌥⌘F
            item(FocusS.menuLanes, "l", [.command, .option]) { PerformFocus.shared.toggleLanes() },   // [mixfocus] ⌥⌘L
            item(FocusS.menuControls, "c", [.command, .option]) { PerformFocus.shared.toggleControls() },   // [mixfocus] ⌥⌘C
            .separator(),
            item("Back", "[") { (ShellWindows.shared?.activeRouter ?? r).back() },
            item("Forward", "]") { (ShellWindows.shared?.activeRouter ?? r).forward() },
            .separator(),
        ]
        for (k, s) in Screen.sidebarOrder.enumerated() {
            view.append(item(s.title, k < 9 ? String(k + 1) : "") { if let w = ShellWindows.shared { w.show(s) } else { r.go(s) } })
        }
        view += [.separator(), std("Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control])]
        menu("View", view)
        menu("Controls", [
            item("Play / Pause", "") { p.toggle() }.withTitleHint("Space"),
            item("Next", String(UnicodeScalar(NSRightArrowFunctionKey)!)) { p.next() },
            item("Previous", String(UnicodeScalar(NSLeftArrowFunctionKey)!)) { p.previous() },
            .separator(),
            item("Volume Up", String(UnicodeScalar(NSUpArrowFunctionKey)!)) { p.volume = min(1, p.volume + 0.1) },
            item("Volume Down", String(UnicodeScalar(NSDownArrowFunctionKey)!)) { p.volume = max(0, p.volume - 0.1) },
            .separator(),
            item(GigCheckPanel.menu, "g", [.command, .shift]) { GigCheckPanel.shared.open(model) },   // [swshell]
            item(PerformTelemetryPanel.menu, "d", [.command, .option]) { PerformTelemetryPanel.shared.open(model) },
            item(TonightPanel.menu, "") { TonightPanel.shared.open(model) },
            item(Beat1S.menu) { Beat1Window.shared.open(core: GridEditorWindows.shared.core) },   // [onebar]
            .separator(),
            item("Like Current Track", "l") { if let id = p.currentID { model.library.toggleLike(id) } },
            .separator(),
            {
                // [colorsets] the active colour set's themes by position (⌥⌘1 … ⌥⌘6; ⌘1 … ⌘9 are the screens)
                let title = L("menu.lightingTheme", en: "Lighting Theme")
                let sub = NSMenu(title: title)
                for i in 0..<6 {
                    sub.addItem(item("Colour Theme \(i + 1)", "\(i + 1)", [.command, .option]) { LColorSets.shared.pick(index: i) })
                }
                let parent = NSMenuItem(title: title, action: nil, keyEquivalent: "")
                parent.submenu = sub
                return parent
            }(),
        ])
        let windowMenu = NSMenu(title: "Window")
        windowMenu.addItem(std("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"))
        windowMenu.addItem(std("Zoom", #selector(NSWindow.performZoom(_:)), ""))
        windowMenu.addItem(.separator())
        // Windows agent: detach / return screens; AppKit lists every open window (main + screen windows) below.
        let openItem = item("Open in New Window", "n", [.command, .shift]) { ShellWindows.shared?.detachCurrent() }
        windowMenu.addItem(openItem)
        windowMenu.addItem(item("Pop Out Visualizer") { ShellWindows.shared?.open(.visualizer) })
        let backItem = item("Back to Main Window") { if let w = ShellWindows.shared, let e = w.activeEntry { w.returnToMain(e) } }
        windowMenu.addItem(backItem)
        ShellWindowMenu.shared.attach(windowMenu, open: openItem, back: backItem)
        windowMenu.addItem(.separator())
        windowMenu.addItem(item("Summit", "0") { delegate.window.makeKeyAndOrderFront(nil) })
        let w = NSMenuItem(title: "Window", action: nil, keyEquivalent: ""); w.submenu = windowMenu
        main.addItem(w)
        NSApp.windowsMenu = windowMenu
        let helpMenu = NSMenu(title: "Help")
        helpMenu.addItem(item(CLGStrings.menu) { CLGWindow.shared.open() })   // [changelog]
        helpMenu.addItem(item(EGStrings.menu) { EGWindow.shared.open() })   // [guide]
        let h = NSMenuItem(title: "Help", action: nil, keyEquivalent: ""); h.submenu = helpMenu
        main.addItem(h)
        NSApp.helpMenu = helpMenu
        return main
    }
}

private extension NSMenuItem {
    /// Show a shortcut the menu can't bind (Space is handled by the window so it never fires while typing).
    func withTitleHint(_ hint: String) -> NSMenuItem {
        let a = NSMutableAttributedString(string: title)
        a.append(NSAttributedString(string: "\t" + hint, attributes: [.foregroundColor: NSColor.secondaryLabelColor]))
        let p = NSMutableParagraphStyle()
        p.tabStops = [NSTextTab(textAlignment: .right, location: 180)]
        a.addAttribute(.paragraphStyle, value: p, range: NSRange(location: 0, length: a.length))
        attributedTitle = a
        return self
    }
}

@MainActor private final class PracticeModeMenuItem: NSMenuItem {
    private nonisolated(unsafe) var observer: NSObjectProtocol?

    init() {
        super.init(title: "Practice Mode (Hide BPM & Scrolling Waveforms)", action: #selector(toggle), keyEquivalent: "p")
        keyEquivalentModifierMask = [.command, .shift]
        target = self
        state = PracticeMode.shared.enabled ? .on : .off
        observer = NotificationCenter.default.addObserver(
            forName: PracticeMode.changedNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.state = PracticeMode.shared.enabled ? .on : .off
            }
        }
    }

    required init(coder: NSCoder) { fatalError() }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    @objc private func toggle() {
        MainActor.assumeIsolated {
            PracticeMode.shared.toggle()
            state = PracticeMode.shared.enabled ? .on : .off
        }
    }
}
