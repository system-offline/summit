import AppKit
import Foundation
import PerformEngine
import Testing
@testable import Summit

@MainActor
struct MultiWindowControllerAndParkingTests {
    final class HookToken {}

    @Test func browserHooksPreferVisibleSelectionIsolateBrowseAndPreserveAzLive() {
        let model = PerformModel()
        let performToken = HookToken()
        let lightToken = HookToken()
        var performSel: Set<String> = ["track-a"]
        var lightSel: Set<String> = []
        var performVisible = true
        var lightVisible = true
        var performAzPushes = 0
        var lightAzPushes = 0

        let performHook = PerformBrowserHook(
            id: ObjectIdentifier(performToken),
            isVisible: { performVisible },
            rows: { ["track-a", "track-b"] },
            selection: { performSel },
            select: { performSel = [$0] },
            row: { nil },
            selectRow: { r in
                let rows = ["track-a", "track-b"]
                if rows.indices.contains(r) { performSel = [rows[r]] }
            },
            back: { false },
            onAzLive: { performAzPushes += 1 }
        )
        let lightHook = PerformBrowserHook(
            id: ObjectIdentifier(lightToken),
            isVisible: { lightVisible },
            rows: { ["track-b", "track-c"] },
            selection: { lightSel },
            select: { lightSel = [$0] },
            row: { nil },
            selectRow: { r in
                let rows = ["track-b", "track-c"]
                if rows.indices.contains(r) { lightSel = [rows[r]] }
            },
            back: { false },
            onAzLive: { lightAzPushes += 1 }
        )

        model.registerBrowserHook(performHook, claim: true)
        #expect(model.isControllerBrowser(ObjectIdentifier(performToken)))
        #expect(model.browserSelectionFirst() == "track-a")

        // Secondary pane registering with claim: false keeps Perform active and does not clobber onAzLive.
        model.registerBrowserHook(lightHook, claim: false)
        #expect(model.isControllerBrowser(ObjectIdentifier(performToken)))
        model.activeBrowserHook()?.onAzLive()
        #expect(performAzPushes == 1 && lightAzPushes == 0)

        // Stale/filtered-out selection in Lighting does not count as valid selection.
        lightSel = ["filtered-out"]
        #expect(!model.hasVisibleBrowserSelection(excluding: ObjectIdentifier(performToken)))
        model.registerBrowserHook(lightHook, claim: true)
        #expect(model.browserSelectionFirst() == "track-a")

        // Browsing operates strictly on the active hook's own rows (starts from -1 -> row 0 "track-b"),
        // never jumping relative to Perform's selection.
        model.handle(.browse(delta: 1))
        #expect(lightSel == ["track-b"])

        // Once Lighting holds a valid selection, LOAD resolves to Lighting's selection.
        lightSel = ["track-c"]
        #expect(model.browserSelectionFirst() == "track-c")
        model.activeBrowserHook()?.onAzLive()
        #expect(performAzPushes == 1 && lightAzPushes == 1)

        // Hiding Lighting falls back to Perform automatically.
        lightVisible = false
        #expect(model.isControllerBrowser(ObjectIdentifier(performToken)))
        #expect(model.browserSelectionFirst() == "track-a")

        // Unregistering Lighting leaves Perform active cleanly.
        lightVisible = true
        model.unregisterBrowserHook(id: ObjectIdentifier(lightToken))
        #expect(model.isControllerBrowser(ObjectIdentifier(performToken)))

        // With no selection anywhere, browserSelectionFirst returns nil.
        performSel = []
        #expect(model.browserSelectionFirst() == nil)
    }

    @Test func occlusionNotificationDoesNotParkWindowWhileMiniaturizeAndRestoreWork() {
        let app = AppModel(snapshot: false)
        let main = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        main.contentView = content
        let windows = ShellWindows(model: app, main: main)
        defer { windows.clearSaved() }

        // Occlusion notification must never replace contentView with a blank placeholder.
        NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: main)
        #expect(!windows.isParked(main))
        #expect(main.contentView === content)

        // Miniaturize parks, and deminiaturize/becomeMain/expose/becomeKey restore cleanly.
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: main)
        #expect(windows.isParked(main))
        #expect(main.contentView !== content)

        NotificationCenter.default.post(name: NSWindow.didDeminiaturizeNotification, object: main)
        #expect(!windows.isParked(main))
        #expect(main.contentView === content)

        windows.park(main)
        #expect(windows.isParked(main))
        NotificationCenter.default.post(name: NSWindow.didBecomeMainNotification, object: main)
        #expect(!windows.isParked(main))
        #expect(main.contentView === content)

        windows.park(main)
        #expect(windows.isParked(main))
        NotificationCenter.default.post(name: NSWindow.didExposeNotification, object: main)
        #expect(!windows.isParked(main))
        #expect(main.contentView === content)

        windows.park(main)
        #expect(windows.isParked(main))
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: main)
        #expect(!windows.isParked(main))
        #expect(main.contentView === content)
    }
}
