import AppKit
import ObjectiveC
@testable import Summit

/// [uifuzz] Process-wide safety net for the UI fuzzer (`UIFuzzTests`): it presses every control it finds, so whatever
/// a control would do outside the scratch environment is stopped here, on top of the label denylist in
/// `UIFuzz.denied`. Installed once per test process (UI QA runs in a process of its own: scripts/uiqa.sh).
///
/// - Every window the test process shows (popovers, sheets, menus' windows, alerts) is made invisible and click-through
///   (alpha 0, ignores mouse events): nothing flashes on the user's screen, nothing takes their clicks.
/// - No URL / file / app is opened (`NSWorkspace`), no process launched (`NSTask`), no AppleScript run (Music.app),
///   no open / save panel or alert runs modally (they answer Cancel), no app-modal session starts.
/// - No network: http(s) requests through URLSession's shared / default sessions fail at once (`UIFuzzNoNetwork`).
/// - Lighting output stays None (`LightModel.outputLockedForTests`): no DMX, no Art-Net, no Control One.
/// - Menus never track (a modal loop): `popUpMenu…` / `popUpContextMenu…` record the menu in `menus` and return, so
///   the fuzzer can walk its items without showing it.
/// - Exceptions AppKit catches and logs (`reportException:`) are recorded in `exceptions` (a test fails on them).
@MainActor
enum UIFuzzGuards {
    /// Things a control tried to do that the guards stopped (for the report; not failures by themselves).
    static var blocked: [String] = []
    /// Menus a control tried to pop up (newest last), with the point it asked for (screen coordinates) and its view.
    static var menus: [(menu: NSMenu, location: NSPoint, view: NSView?)] = []
    static var exceptions: [String] = []
    /// Popovers shown (newest last), to read their behavior (transient ones close on a click outside).
    static var popovers: [NSPopover] = []
    /// What the fuzzer is doing now (printed if the process dies on an uncaught exception).
    nonisolated(unsafe) static var currentStep = ""

    private static var installed = false

    static func install() {
        guard !installed else { return }
        installed = true
        LightModel.outputLockedForTests = true
        URLProtocol.registerClass(UIFuzzNoNetwork.self)
        UIQAEvents.installOuterLoopGuard()   // [fuzzexit] AppKit's own posts must not end swift-testing's main loop
        NSSetUncaughtExceptionHandler { e in
            FileHandle.standardError.write("UIFUZZ uncaught exception during: \(UIFuzzGuards.currentStep)\n\(e)\n".data(using: .utf8)!)
        }
        func swap(_ cls: AnyClass, _ a: String, _ b: String, meta: Bool = false) {
            let c: AnyClass = meta ? object_getClass(cls)! : cls
            guard let m1 = class_getInstanceMethod(c, Selector((a))), let m2 = class_getInstanceMethod(c, Selector((b))) else {
                print("UIFUZZ guard: no \(cls).\(a)"); return
            }
            // Add first so a subclass doesn't swap its superclass's implementation.
            if class_addMethod(c, Selector((a)), method_getImplementation(m2), method_getTypeEncoding(m2)) {
                class_replaceMethod(c, Selector((b)), method_getImplementation(m1), method_getTypeEncoding(m1))
            } else {
                method_exchangeImplementations(m1, m2)
            }
        }
        swap(NSWindow.self, "orderWindow:relativeTo:", "uifuzz_orderWindow:relativeTo:")
        swap(NSWindow.self, "setAlphaValue:", "uifuzz_setAlphaValue:")
        swap(NSWorkspace.self, "openURL:", "uifuzz_openURL:")
        swap(NSWorkspace.self, "openURL:configuration:completionHandler:", "uifuzz_openURL:configuration:completionHandler:")
        swap(NSWorkspace.self, "openURLs:withApplicationAtURL:configuration:completionHandler:", "uifuzz_openURLs:withApplicationAtURL:configuration:completionHandler:")
        swap(NSWorkspace.self, "openApplicationAtURL:configuration:completionHandler:", "uifuzz_openApplicationAtURL:configuration:completionHandler:")
        swap(NSWorkspace.self, "activateFileViewerSelectingURLs:", "uifuzz_activateFileViewerSelectingURLs:")
        swap(NSWorkspace.self, "selectFile:inFileViewerRootedAtPath:", "uifuzz_selectFile:inFileViewerRootedAtPath:")
        if let t = NSClassFromString("NSConcreteTask") { swap(t, "launchAndReturnError:", "uifuzz_launchAndReturnError:") }
        swap(NSAppleScript.self, "executeAndReturnError:", "uifuzz_executeAndReturnError:")
        swap(NSSavePanel.self, "runModal", "uifuzz_runModal")
        swap(NSSavePanel.self, "beginSheetModalForWindow:completionHandler:", "uifuzz_beginSheetModalForWindow:completionHandler:")
        swap(NSSavePanel.self, "beginWithCompletionHandler:", "uifuzz_beginWithCompletionHandler:")
        swap(NSAlert.self, "runModal", "uifuzz_runModal")
        swap(NSAlert.self, "beginSheetModalForWindow:completionHandler:", "uifuzz_beginSheetModalForWindow:completionHandler:")
        swap(NSApplication.self, "runModalForWindow:", "uifuzz_runModalForWindow:")
        swap(NSApplication.self, "reportException:", "uifuzz_reportException:")
        swap(NSApplication.self, "terminate:", "uifuzz_terminate:")
        swap(NSApplication.self, "stop:", "uifuzz_stop:")
        swap(NSPopover.self, "showRelativeToRect:ofView:preferredEdge:", "uifuzz_showRelativeToRect:ofView:preferredEdge:")
        atexit { guard !UIFuzzGuards.currentStep.isEmpty else { return }   // [int] a normal exit (no walk running) says nothing
            FileHandle.standardError.write("UIFUZZ process exiting during: \(UIFuzzGuards.currentStep)\n\(Thread.callStackSymbols.prefix(25).joined(separator: "\n"))\n".data(using: .utf8)!) }
        swap(NSMenu.self, "popUpMenuPositioningItem:atLocation:inView:", "uifuzz_popUpMenuPositioningItem:atLocation:inView:")
        swap(NSMenu.self, "popUpContextMenu:withEvent:forView:", "uifuzz_popUpContextMenu:withEvent:forView:", meta: true)
        swap(NSMenu.self, "popUpContextMenu:withEvent:forView:withFont:", "uifuzz_popUpContextMenu:withEvent:forView:withFont:", meta: true)
    }

    nonisolated static func block(_ what: String) {
        MainActor.assumeIsolated { blocked.append("\(what)  [during \(currentStep)]") }
    }
}

/// Fails every http(s) request at once (registered for the shared / default sessions).
final class UIFuzzNoNetwork: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool {
        ["http", "https", "ws", "wss"].contains(request.url?.scheme?.lowercased() ?? "")
    }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let url = request.url?.absoluteString ?? "?"
        DispatchQueue.main.async { UIFuzzGuards.block("network \(url)") }
        client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
    }
    override func stopLoading() {}
}

extension NSWindow {
    @objc func uifuzz_orderWindow(_ place: NSWindow.OrderingMode, relativeTo other: Int) {
        if place != .out {
            uifuzz_setAlphaValue(0)
            ignoresMouseEvents = true
        }
        uifuzz_orderWindow(place, relativeTo: other)
    }
    @objc func uifuzz_setAlphaValue(_ v: CGFloat) { uifuzz_setAlphaValue(0) }
}

extension NSWorkspace {
    @objc func uifuzz_openURL(_ url: URL) -> Bool { UIFuzzGuards.block("open \(url)"); return false }
    @objc func uifuzz_openURL(_ url: URL, configuration: NSWorkspace.OpenConfiguration, completionHandler: ((NSRunningApplication?, Error?) -> Void)?) {
        UIFuzzGuards.block("open \(url)"); completionHandler?(nil, CocoaError(.userCancelled))
    }
    @objc func uifuzz_openURLs(_ urls: [URL], withApplicationAtURL app: URL, configuration: NSWorkspace.OpenConfiguration, completionHandler: ((NSRunningApplication?, Error?) -> Void)?) {
        UIFuzzGuards.block("open \(urls) with \(app)"); completionHandler?(nil, CocoaError(.userCancelled))
    }
    @objc func uifuzz_openApplicationAtURL(_ app: URL, configuration: NSWorkspace.OpenConfiguration, completionHandler: ((NSRunningApplication?, Error?) -> Void)?) {
        UIFuzzGuards.block("launch \(app)"); completionHandler?(nil, CocoaError(.userCancelled))
    }
    @objc func uifuzz_activateFileViewerSelectingURLs(_ urls: [URL]) { UIFuzzGuards.block("reveal \(urls)") }
    @objc func uifuzz_selectFile(_ path: String?, inFileViewerRootedAtPath root: String) -> Bool { UIFuzzGuards.block("reveal \(path ?? root)"); return false }
}

extension Process {
    @objc func uifuzz_launchAndReturnError() throws {
        UIFuzzGuards.block("process \(executableURL?.path ?? "?") \(arguments ?? [])")
        throw CocoaError(.featureUnsupported)
    }
}

extension NSAppleScript {
    @objc func uifuzz_executeAndReturnError(_ error: AutoreleasingUnsafeMutablePointer<NSDictionary?>?) -> NSAppleEventDescriptor {
        UIFuzzGuards.block("AppleScript \(source?.prefix(60) ?? "")")
        error?.pointee = [NSAppleScript.errorMessage: "blocked by the UI fuzzer"] as NSDictionary
        return NSAppleEventDescriptor.null()
    }
}

extension NSSavePanel {
    @objc func uifuzz_runModal() -> NSApplication.ModalResponse { UIFuzzGuards.block("\(type(of: self)) runModal"); return .cancel }
    @objc func uifuzz_beginSheetModalForWindow(_ w: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        UIFuzzGuards.block("\(type(of: self)) sheet"); DispatchQueue.main.async { completionHandler?(.cancel) }
    }
    @objc func uifuzz_beginWithCompletionHandler(_ handler: @escaping (NSApplication.ModalResponse) -> Void) {
        UIFuzzGuards.block("\(type(of: self)) begin"); DispatchQueue.main.async { handler(.cancel) }
    }
}

extension NSAlert {
    @objc func uifuzz_runModal() -> NSApplication.ModalResponse { UIFuzzGuards.block("alert “\(messageText)”"); return .cancel }
    @objc func uifuzz_beginSheetModalForWindow(_ w: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        UIFuzzGuards.block("alert sheet “\(messageText)”"); DispatchQueue.main.async { completionHandler?(.cancel) }
    }
}

extension NSApplication {
    @objc func uifuzz_runModalForWindow(_ w: NSWindow) -> NSApplication.ModalResponse {
        UIFuzzGuards.block("app-modal \(type(of: w)) “\(w.title)”"); w.orderOut(nil); return .abort
    }
    /// `stop:` ends the main run loop; under `swift test` that returns from the async main: the process exits mid-test.
    @objc func uifuzz_stop(_ sender: Any?) {
        UIFuzzGuards.block("NSApp.stop from \(Thread.callStackSymbols.dropFirst().prefix(6).joined(separator: " | "))")
        print("UIFUZZ NSApp.stop blocked during \(UIFuzzGuards.currentStep)\n\(Thread.callStackSymbols.prefix(14).joined(separator: "\n"))")
    }
    @objc func uifuzz_terminate(_ sender: Any?) { UIFuzzGuards.block("NSApp.terminate") }
    @objc func uifuzz_reportException(_ e: NSException) {
        MainActor.assumeIsolated { UIFuzzGuards.exceptions.append("\(e.name.rawValue): \(e.reason ?? "")  [during \(UIFuzzGuards.currentStep)]") }
        uifuzz_reportException(e)
    }
}

extension NSMenu {
    @objc func uifuzz_popUpMenuPositioningItem(_ item: NSMenuItem?, atLocation p: NSPoint, inView v: NSView?) -> Bool {
        let screen = v?.window.map { $0.convertPoint(toScreen: v!.convert(p, to: nil)) } ?? p
        MainActor.assumeIsolated { UIFuzzGuards.menus.append((self, screen, v)) }
        return false
    }
    @objc class func uifuzz_popUpContextMenu(_ menu: NSMenu, withEvent e: NSEvent, forView v: NSView) {
        let p = v.window.map { $0.convertPoint(toScreen: e.locationInWindow) } ?? .zero
        MainActor.assumeIsolated { UIFuzzGuards.menus.append((menu, p, v)) }
    }
    @objc class func uifuzz_popUpContextMenu(_ menu: NSMenu, withEvent e: NSEvent, forView v: NSView, withFont f: NSFont?) {
        let p = v.window.map { $0.convertPoint(toScreen: e.locationInWindow) } ?? .zero
        MainActor.assumeIsolated { UIFuzzGuards.menus.append((menu, p, v)) }
    }
}

extension NSPopover {
    @objc func uifuzz_showRelativeToRect(_ r: NSRect, ofView v: NSView, preferredEdge e: NSRectEdge) {
        MainActor.assumeIsolated {
            UIFuzzGuards.popovers.removeAll { !$0.isShown }
            UIFuzzGuards.popovers.append(self)
        }
        uifuzz_showRelativeToRect(r, ofView: v, preferredEdge: e)
    }
}
