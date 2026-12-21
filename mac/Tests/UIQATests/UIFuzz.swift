import AppKit
import QuartzCore
import SwiftUI
import SummitUI
@testable import Summit

// [uifuzz] The UI fuzzer: finds every actionable control of a hosted RootView through the accessibility tree (the same
// tree VoiceOver reads), works each one, and checks after every step that nothing left the window, the shell's regions
// didn't move, popups opened inside the window, kept their size while their controls moved, and closed on Esc and on a
// click outside. Suites: UIFuzzTests.swift. Safety net: UIFuzzGuards.swift. See mac/TESTING.md ("UI fuzzer").

/// Labels (title, accessibility label, tooltip, identifier) and menu items the fuzzer never activates: destructive,
/// external (Finder, browser, Music.app, devices, network, DMX), modal-new-window, or long background jobs. Matched as
/// lower-case substrings. The guards (UIFuzzGuards) stop the same things at run time if a label slips through.
enum UIFuzzDeny {
    static let words: [String] = [
        // destructive / irreversible
        "delete", "remove", "erase", "trash", "clear all", "reset", "forget", "discard", "overwrite", "replace",
        // files, Finder, other apps, other windows
        "export", "import", "reveal", "finder", "choose", "browse", "folder", "save as", "open in", "own window",
        "new window", "show window", "back to main window", "copy log", "send to", "apple music", "music app",
        "add to music", "itunes",
        // network, accounts, devices, DMX
        "sign in", "sign out", "log in", "log out", "account", "connect", "pair", "download", "soundcloud", "bandcamp",
        "buy", "purchase", "sync", "eject", "usb", "device", "phone", "dmx", "art-net", "artnet", "control one",
        "enttec", "output", "fire on the rig", "firmware", "flash", "install", "update",
        // long background jobs / process-wide state
        "record", "rescan", "scan", "back up", "backup", "analy", "measure", "make copies", "place new tracks",
        "rebuild", "safety", "hang", "freeze", "stress", "prepare stems", "separate", "generate all", "quit",
        "skip ahead", "test the", "lookup", "look up", "tag…",
    ]
    static func denied(_ texts: [String]) -> String? {
        let t = texts.joined(separator: " ").lowercased()
        return words.first { t.contains($0) }
    }
}

/// Accessibility reads through KVC (works for AppKit views, cells and SwiftUI's own nodes alike).
@MainActor enum AX {
    static func kv(_ o: NSObject, _ k: String, getter: String? = nil) -> Any? {
        o.responds(to: Selector((getter ?? k))) ? o.value(forKey: k) : nil
    }
    static func role(_ o: NSObject) -> String { kv(o, "accessibilityRole") as? String ?? "" }
    static func str(_ o: NSObject, _ k: String) -> String { (kv(o, k) as? String) ?? "" }
    static func children(_ o: NSObject) -> [NSObject] { (kv(o, "accessibilityChildren") as? [Any] ?? []).compactMap { $0 as? NSObject } }
    static func enabled(_ o: NSObject) -> Bool { (kv(o, "accessibilityEnabled", getter: "isAccessibilityEnabled") as? Bool) ?? true }
    static func actions(_ o: NSObject) -> [String] { (kv(o, "accessibilityActionNames") as? [String]) ?? [] }
    static func screenFrame(_ o: NSObject) -> CGRect { (kv(o, "accessibilityFrame") as? NSValue)?.rectValue ?? .zero }
    @discardableResult static func act(_ o: NSObject, _ sel: String) -> Bool {
        guard o.responds(to: Selector((sel))) else { return false }
        _ = o.perform(Selector((sel)))
        return true
    }
    /// Turns SwiftUI's accessibility tree on for this process (it is built only while an assistive client asks).
    static func enable(_ host: NSView) {
        NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
        NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXManualAccessibility"))
        _ = host.accessibilityChildren()
    }
}

/// One actionable element.
@MainActor struct UIFuzzEl {
    enum Kind: String, CaseIterable { case press, toggle, popup, slider, stepper, text, rowMenu }
    let obj: NSObject
    let role: String
    let kind: Kind
    let name: String          // what a person would call it (label, title, tooltip or role)
    let texts: [String]       // everything the denylist looks at
    let frame: CGRect         // in its window, top-left origin
    let clip: CGRect          // the visible part of its scroll areas (window coordinates)
    let depth: Int
    var inScroll = false
    var key = ""              // stable id across re-discovery: kind|name#ordinal
    var ancestors: [ObjectIdentifier] = []
    var visible: Bool { clip.insetBy(dx: -1, dy: -1).contains(frame) && frame.width > 0 && frame.height > 0 }
    var describe: String { "\(kind.rawValue) “\(name)” at \(UIFuzz.r(frame))" }
}

@MainActor
final class UIFuzz {
    struct Options {
        var maxControlsPerScreen = Int.max
        var maxMenuItems = Int.max
        var settle = 0.1
        var popupSettle = 0.3
        var verbose = ProcessInfo.processInfo.environment["UIFUZZ_VERBOSE"] == "1"
        /// Run UILint.check after each control (needs the uilint suite's accessibility process: SUMMIT_UILINT=1).
        var lint = ProcessInfo.processInfo.environment["SUMMIT_UILINT"] == "1"
    }

    let h: UIHost
    let app: AppModel
    var opt: Options
    /// Problems found, keyed so each is reported once (first reproduction kept).
    private(set) var issues: [String: String] = [:]
    private(set) var issueOrder: [String] = []
    /// Controls worked per screen and kind (the coverage report).
    var coverage: [String: [UIFuzzEl.Kind: Int]] = [:]
    var skipped: [String: Set<String>] = [:]
    /// The steps since the screen was (re)opened: the reproduction printed with an issue.
    var trail: [String] = []
    var context = ""
    /// Steps kept in an issue's reproduction (a walk keeps all of them).
    var trailKeep = 12
    private var shellBase: [String: CGRect] = [:]
    private var popupDepth = 0
    /// Frames of the scroll areas the last discovery of the main window passed through.
    private(set) var lastScrollAreas: [CGRect] = []
    var lintBaseline: Set<String> = []
    /// Track titles, artists, albums, playlist names: designed truncation for the lint.
    var dataStrings: Set<String> = []
    var lintKinds: Set<UILint.Violation.Kind>? = nil

    init(h: UIHost, app: AppModel, options: Options = Options()) {
        self.h = h; self.app = app; self.opt = options
        AX.enable(h.host)
    }

    static func r(_ f: CGRect) -> String { "(\(Int(f.minX)),\(Int(f.minY)) \(Int(f.width))×\(Int(f.height)))" }

    // MARK: issues

    func issue(_ kind: String, _ detail: String, key: String? = nil) {
        let k = "\(context.split(separator: " ").first ?? "") \(kind): \(key ?? detail)"
        if probing { probeHits.append(k); return }
        guard issues[k] == nil else { return }
        let repro = (trail.suffix(trailKeep)).enumerated().map { "    \($0.offset + 1). \($0.element)" }.joined(separator: "\n")
        issues[k] = "[\(context)] \(kind): \(detail)\n  steps:\n\(repro)"
        issueOrder.append(k)
        print("UIFUZZ ISSUE [\(context)] \(kind): \(detail)")
    }
    var report: [String] { issueOrder.map { issues[$0]! } }
    /// While replaying a walk to shrink it: issues are collected here instead of reported.
    var probing = false
    var probeHits: [String] = []
    func appendToIssue(_ key: String, _ text: String) { issues[key]? += text }
    func step(_ s: String) {
        trail.append(s)
        UIFuzzGuards.currentStep = "\(context): \(s)"
        if opt.verbose { print("UIFUZZ step [\(context)] \(s)") }
    }

    // MARK: discovery

    static let actionRoles: [String: UIFuzzEl.Kind] = [
        "AXButton": .press, "AXRadioButton": .press, "AXLink": .press, "AXCheckBox": .toggle, "AXSwitch": .toggle,
        "AXDisclosureTriangle": .toggle, "AXPopUpButton": .popup, "AXMenuButton": .popup, "AXSlider": .slider,
        "AXIncrementor": .stepper, "AXStepper": .stepper, "AXTextField": .text, "AXTextArea": .text,
        "AXComboBox": .text, "AXSearchField": .text,
    ]
    static let listRoles: Set<String> = ["AXTable", "AXOutline", "AXList", "AXBrowser", "AXGrid"]

    /// Every actionable element under `root` (a window's content view), in reading order. Tables / lists contribute
    /// their first `rows` rows only (their row context menu, the controls in them).
    func discover(in window: NSWindow, rows: Int = 2) -> [UIFuzzEl] {
        guard let root = window.contentView else { return [] }
        var out: [UIFuzzEl] = []
        var budget = 4000
        var lastText = ""
        if window === h.window { lastScrollAreas = [] }
        let bounds = CGRect(origin: .zero, size: root.bounds.size)
        func toWindow(_ s: CGRect) -> CGRect {
            let r = window.convertFromScreen(s)
            return CGRect(x: r.minX, y: bounds.height - r.maxY, width: r.width, height: r.height)
        }
        func walk(_ o: NSObject, _ depth: Int, _ clip: CGRect, _ anc: [ObjectIdentifier]) {
            budget -= 1
            guard budget > 0, depth < 80 else { return }
            let role = AX.role(o)
            if role == "AXStaticText" { let t = (AX.kv(o, "accessibilityValue") as? String) ?? AX.str(o, "accessibilityLabel"); if !t.isEmpty { lastText = String(t.prefix(40)) } }
            var clip = clip
            let f = toWindow(AX.screenFrame(o))
            if role == "AXScrollArea" { clip = clip.intersection(f); if window === h.window { lastScrollAreas.append(f) } }
            if let kind = Self.actionRoles[role] ?? (AX.actions(o).contains("AXShowMenu") && role == "AXRow" ? .rowMenu : nil),
               AX.enabled(o), !(kind == .text && !Self.editable(o)) {
                let label = AX.str(o, "accessibilityLabel"), title = AX.str(o, "accessibilityTitle")
                let help = AX.str(o, "accessibilityHelp"), ident = AX.str(o, "accessibilityIdentifier")
                let name = [label, title, help, ident].first { !$0.isEmpty } ?? (lastText.isEmpty ? role : "\(role) after “\(lastText)”")
                var e = UIFuzzEl(obj: o, role: role, kind: kind, name: name, texts: [label, title, help, ident],
                                 frame: f, clip: clip, depth: depth)
                e.ancestors = anc
                e.inScroll = clip != bounds
                out.append(e)
            }
            var kids = AX.children(o)
            if Self.listRoles.contains(role) {
                var n = 0
                kids = kids.filter { k in
                    let r = AX.role(k)
                    if r == "AXRow" || r == "AXCell" { n += 1; return n <= rows }
                    return r != "AXColumn"
                }
            }
            if kids.count > 300 { kids = Array(kids.prefix(300)) }
            for k in kids { walk(k, depth + 1, clip, anc + [ObjectIdentifier(o)]) }
        }
        walk(root, 0, bounds, [])
        // Stable keys: kind|name#n in reading order.
        out.sort { ($0.frame.minY.rounded(), $0.frame.minX.rounded()) < ($1.frame.minY.rounded(), $1.frame.minX.rounded()) }
        var seen: [String: Int] = [:]
        for i in out.indices {
            let base = "\(out[i].kind.rawValue)|\(out[i].texts.first { !$0.isEmpty } ?? out[i].role)"
            seen[base, default: 0] += 1
            out[i].key = "\(base)#\(seen[base]!)"
        }
        return out
    }

    static func editable(_ o: NSObject) -> Bool {
        if let c = o as? NSTextFieldCell { return c.isEditable }
        if let t = o as? NSTextField { return t.isEditable }
        if let t = o as? NSTextView { return t.isEditable }
        return true
    }

    // MARK: shell regions and generic invariants

    func shell() -> [String: CGRect] {
        var s: [String: CGRect] = [:]
        for id in ["sidebar", "shell.topbar", "shell.main", "shell.player"] { if let f = h.frame(id) { s[id] = f } }
        return s
    }

    func rebaseShell() { shellBase = shell() }

    /// Generic layout invariants on the main window (the uilint agent's `UILint.check` joins these when it lands):
    /// the shell's regions tile the window; every visible control lies inside the window and inside one region (none
    /// straddles the sidebar / top bar / player bar edges: a panel drawing over the sidebar does); no two unrelated
    /// controls overlap.
    func checkWindow(_ what: String, elements: [UIFuzzEl]? = nil) {
        if app.toasts.current != nil { app.toasts.dismiss(); h.pump(0.4) }   // toasts float over content by design (dismissable, timed)
        let size = h.actualSize
        let win = CGRect(origin: .zero, size: size)
        let s = shell()
        guard let top = s["shell.topbar"], let scr = s["shell.main"], let player = s["shell.player"] else {
            issue("shell", "\(what): shell regions missing (\(s.keys.sorted()))"); return
        }
        if abs(player.maxY - size.height) > 1 || abs(player.width - size.width) > 1 {
            issue("shell", "\(what): player bar not along the bottom: \(Self.r(player))", key: "player bar")
        }
        if scr.minY < top.maxY - 0.5 || scr.maxY > player.minY + 0.5 {
            issue("shell", "\(what): screen \(Self.r(scr)) overlaps the top bar \(Self.r(top)) or player \(Self.r(player))", key: "screen vs bars")
        }
        if let sb = s["sidebar"], sb.maxX > scr.minX + 0.5 {
            issue("shell", "\(what): sidebar \(Self.r(sb)) runs under the screen \(Self.r(scr))", key: "sidebar vs screen")
        }
        for (id, f) in s where !win.insetBy(dx: -0.5, dy: -0.5).contains(f) {
            issue("shell", "\(what): \(id) \(Self.r(f)) outside the window", key: "\(id) outside")
        }
        let els = elements ?? discover(in: h.window)
        let sideX = s["sidebar"]?.maxX
        for f in lastScrollAreas where f.width > 0 && f.height > 0 && !win.insetBy(dx: -1, dy: -1).contains(f) {
            issue("off window", "\(what): a scroll area \(Self.r(f)) is (partly) outside the window", key: "scroll \(Self.r(f))")
        }
        for e in els where e.frame.width > 0 && e.frame.height > 0 {
            // Outside the window and not in a scroll area (scrolled-away content is reachable; its area is checked above).
            if !e.inScroll, !win.insetBy(dx: -1, dy: -1).contains(e.frame) {
                issue("off window", "\(e.describe) is (partly) outside the \(Int(size.width))×\(Int(size.height)) window", key: e.key)
                continue
            }
            guard e.visible else { continue }
            func straddles(_ edge: CGFloat, _ lo: CGFloat, _ hi: CGFloat) -> Bool { lo < edge - 2 && hi > edge + 2 }
            if let x = sideX, straddles(x, e.frame.minX, e.frame.maxX) {
                issue("straddle", "\(e.describe) crosses the sidebar edge x=\(Int(x))", key: e.key)
            }
            if straddles(top.maxY, e.frame.minY, e.frame.maxY) {
                issue("straddle", "\(e.describe) crosses the top bar's bottom y=\(Int(top.maxY))", key: e.key)
            }
            if straddles(player.minY, e.frame.minY, e.frame.maxY) {
                issue("straddle", "\(e.describe) crosses the player bar's top y=\(Int(player.minY))", key: e.key)
            }
        }
        checkOverlaps(els, what)
    }

    func checkOverlaps(_ els: [UIFuzzEl], _ what: String) {
        let vis = els.filter { $0.visible && $0.frame.width >= 6 && $0.frame.height >= 6 && $0.kind != .rowMenu }
        for i in vis.indices {
            for j in vis.indices where j > i {
                let a = vis[i], b = vis[j]
                if a.ancestors.contains(ObjectIdentifier(b.obj)) || b.ancestors.contains(ObjectIdentifier(a.obj)) { continue }
                let x = a.frame.intersection(b.frame)
                guard !x.isNull, x.width > 3, x.height > 3 else { continue }
                // A control nested in another's frame (a row's buttons, a field's clear button) is layout, not a clash.
                if a.frame.contains(b.frame) || b.frame.contains(a.frame) { continue }
                issue("overlap", "\(what): \(a.describe) overlaps \(b.describe)", key: "\(a.key) / \(b.key)")
            }
        }
    }

    /// The shell's regions are where they were (only the sidebar toggle / divider may move them).
    func checkShellStable(_ what: String) {
        let now = shell()
        for (id, f) in shellBase where now[id] != f {
            issue("layout jump", "\(what) moved \(id) \(Self.r(f)) → \(now[id].map(Self.r) ?? "gone")", key: "\(what) \(id)")
        }
    }

    // MARK: popups (popovers, sheets, other windows)

    func visibleWindows() -> Set<ObjectIdentifier> { Set(NSApp.windows.filter(\.isVisible).map(ObjectIdentifier.init)) }

    func newWindows(since before: Set<ObjectIdentifier>) -> [NSWindow] {
        NSApp.windows.filter { $0.isVisible && $0 !== h.window && !before.contains(ObjectIdentifier($0)) }
    }

    static func isPopover(_ w: NSWindow) -> Bool { NSStringFromClass(type(of: w)).contains("Popover") }
    func isSheet(_ w: NSWindow) -> Bool { w.sheetParent === h.window || h.window.attachedSheet === w || w.isSheet }

    func esc(_ w: NSWindow) {
        let t = ProcessInfo.processInfo.systemUptime
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let e = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: t, windowNumber: w.windowNumber,
                                           context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
                                           isARepeat: false, keyCode: 53) else { continue }
            if type == .keyDown, w.performKeyEquivalent(with: e) { continue }
            w.sendEvent(e)
        }
    }

    /// A click on the screen title in the top bar (inert text): "a click outside" for whatever popup is open.
    func clickOutside() {
        guard let t = h.frame("topbar.title") else { return }
        let p = NSPoint(x: t.minX + 4, y: h.actualSize.height - t.midY)
        let t0 = ProcessInfo.processInfo.systemUptime
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            guard let e = NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: t0, windowNumber: h.window.windowNumber,
                                             context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { continue }
            UIQAEvents.post(e)
        }
        drainEvents()
    }

    func drainEvents() {
        // Inside a nested run (UIQAEvents): dequeuing posts tracking-area events, and a post outside a run stops
        // swift-testing's main run loop (the process exits at the next await).
        UIQAEvents.nested {
            while let e = NSApp.nextEvent(matching: .any, until: Date(), inMode: .default, dequeue: true) { NSApp.sendEvent(e) }
        }
    }

    func forceClose(_ w: NSWindow) {
        guard w.isVisible else { return }
        if isSheet(w) { (w.sheetParent ?? h.window).endSheet(w) }
        if w.isVisible, let p = UIFuzzGuards.popovers.last(where: { $0.contentViewController?.view.window === w }) { p.performClose(nil); h.pump(0.1) }
        if w.isVisible { clickOutside() }
        if w.isVisible { w.performClose(nil) }
        if w.isVisible { w.orderOut(nil) }
        h.pump(opt.popupSettle)
    }

    /// Checks a popup that `open` opened: inside the window, its controls inside it, a steady size while its sliders /
    /// steppers / toggles / fields change, closes on Esc and (popovers) on a click outside, focus back in the window.
    func popup(_ w: NSWindow, from what: String, reopen: (() -> NSWindow?)?) {
        let kind0 = Self.isPopover(w) ? "popover" : isSheet(w) ? "sheet" : "window"
        let kind = "\(kind0) “\(firstText(w))”"
        step("\(kind) opened by \(what)")
        h.pump(opt.popupSettle)
        let host = h.window.frame
        let f0 = w.frame
        if kind0 == "window" {
            issue("new window", "\(what) opened a separate \(type(of: w)) “\(w.title)” \(Self.r(f0))", key: what)
            forceClose(w); return
        }
        if !host.insetBy(dx: -1, dy: -1).contains(f0) {
            let dx = max(host.minX - f0.minX, f0.maxX - host.maxX, 0), dy = max(host.minY - f0.minY, f0.maxY - host.maxY, 0)
            issue("popup off window", "the \(kind) from \(what) (\(Int(f0.width))×\(Int(f0.height))) sticks out of the window by \(Int(dx)) × \(Int(dy)) pt", key: what)
        }
        // Its controls: inside it, and its size steady while they move.
        popupDepth += 1
        defer { popupDepth -= 1 }
        let inner = discover(in: w)
        let bounds = CGRect(origin: .zero, size: w.contentView?.bounds.size ?? .zero)
        for e in inner where e.visible && !bounds.insetBy(dx: -1, dy: -1).contains(e.frame) {
            issue("off popup", "in the \(kind) from \(what): \(e.describe) outside its \(Int(bounds.width))×\(Int(bounds.height))", key: "\(what) \(e.key)")
        }
        checkOverlaps(inner, "\(kind) from \(what)")
        if popupDepth == 1 { lint("the \(kind) from \(what) open") }
        if popupDepth == 1 {
            for e in inner where [.slider, .stepper, .toggle, .text].contains(e.kind) && UIFuzzDeny.denied(e.texts) == nil {
                let before = w.frame
                valueControl(e, in: w) { label in
                    h.pump(opt.settle)
                    if w.frame.size != before.size {
                        issue("popup resizes", "the \(kind) from \(what) changed size \(Int(before.width))×\(Int(before.height)) → \(Int(w.frame.width))×\(Int(w.frame.height)) when \(label)",
                              key: "\(what) \(e.key)")
                    }
                }
                if !w.isVisible { break }
            }
        }
        // A click outside closes a popover (sheets are modal: Esc / their buttons only). The test app is never active
        // (it must not take the user's focus), and AppKit closes transient popovers only for an active app's clicks,
        // so this reads the popover's behavior: transient / semi-transient close on a click outside the popover.
        if kind0 == "popover" {
            let p = UIFuzzGuards.popovers.last { $0.contentViewController?.view.window === w }
            if let p, p.behavior == .applicationDefined {
                issue("no click-outside", "the \(kind) from \(what) is application-defined: a click outside doesn't close it", key: what)
            }
        }
        // Esc closes it: the key's equivalents (a Cancel button's .cancelAction), else cancelOperation: up the
        // responder chain from the popup's content, as the key window's hosting view sends it.
        guard w.isVisible else { return }
        step("Esc in the \(kind)")
        esc(w)
        h.pump(opt.popupSettle)
        if w.isVisible {
            w.makeFirstResponder(nil)
            (w.contentView ?? w).doCommand(by: #selector(NSResponder.cancelOperation(_:)))
            h.pump(opt.popupSettle)
        }
        if w.isVisible, kind0 == "popover", let p = UIFuzzGuards.popovers.last(where: { $0.contentViewController?.view.window === w }),
           p.behavior != .applicationDefined {
            // NSPopover's own Esc handling (transient popovers close on Esc in the key window); not reachable from an
            // inactive test app, so its behavior stands for it.
            p.performClose(nil)
            h.pump(opt.popupSettle)
        }
        if w.isVisible {
            issue("no Esc", "the \(kind) from \(what) doesn't close on Esc", key: what)
            forceClose(w)
        }
        checkFocus("after closing the \(kind) from \(what)")
    }

    func checkFocus(_ what: String) {
        if let v = h.window.firstResponder as? NSView, v.window !== h.window {
            issue("focus", "\(what): the window's first responder \(type(of: v)) is no longer in it", key: what)
        }
    }

    // MARK: working controls

    /// Moves a value control through its range (calling `after(label)` after each change) and back where it was.
    func valueControl(_ e: UIFuzzEl, in w: NSWindow, after: (String) -> Void) {
        switch e.kind {
        case .slider:
            guard let s = (e.obj as? NSCell)?.controlView as? NSSlider ?? e.obj as? NSSlider else {
                for _ in 0..<3 { AX.act(e.obj, "accessibilityPerformIncrement") }; after("\(e.name) went up")
                for _ in 0..<3 { AX.act(e.obj, "accessibilityPerformDecrement") }; after("\(e.name) went down")
                return
            }
            let v0 = s.doubleValue
            for (v, l) in [(s.minValue, "min"), ((s.minValue + s.maxValue) / 2, "mid"), (s.maxValue, "max"), (v0, "back")] {
                step("slider “\(e.name)” → \(l)")
                s.doubleValue = v
                s.sendAction(s.action, to: s.target)
                after("slider “\(e.name)” went to \(l) (\(String(format: "%.3g", v)))")
            }
        case .stepper:
            for (sel, l) in [("accessibilityPerformIncrement", "up"), ("accessibilityPerformIncrement", "up"),
                             ("accessibilityPerformDecrement", "down"), ("accessibilityPerformDecrement", "down")] {
                step("stepper “\(e.name)” \(l)")
                AX.act(e.obj, sel)
                after("stepper “\(e.name)” went \(l)")
            }
        case .toggle:
            for l in ["on/off", "back"] {
                step("toggle “\(e.name)” \(l)")
                AX.act(e.obj, "accessibilityPerformPress")
                after("toggle “\(e.name)” flipped (\(l))")
            }
        case .text:
            let tf = (e.obj as? NSCell)?.controlView as? NSTextField ?? e.obj as? NSTextField
            guard let tf, let tw = tf.window, tw.makeFirstResponder(tf), let fe = tf.currentEditor() as? NSTextView else { return }
            let old = fe.string
            let long = "A long entry to see that this field keeps its width and pushes nothing aside 0123456789 0123456789"
            step("type a long string into “\(e.name)”")
            fe.selectAll(nil); fe.insertText(long, replacementRange: fe.selectedRange())
            after("typing a long string into “\(e.name)”")
            step("restore “\(e.name)”")
            fe.selectAll(nil); fe.insertText(old, replacementRange: fe.selectedRange())
            if old.isEmpty { fe.selectAll(nil); fe.deleteBackward(nil) }
            after("clearing “\(e.name)”")
            tw.makeFirstResponder(nil)
        default: break
        }
    }

    /// The enabled, allowed items of a menu (one level of submenus), as paths of indices.
    func items(_ menu: NSMenu) -> [(path: [Int], title: String)] {
        menu.delegate?.menuNeedsUpdate?(menu)
        menu.update()
        var out: [(path: [Int], title: String)] = []
        for (i, it) in menu.items.enumerated() where !it.isSeparatorItem && !it.isHidden && !it.isSectionHeader {
            if let sub = it.submenu {
                sub.delegate?.menuNeedsUpdate?(sub)
                for (j, s) in sub.items.enumerated() where !s.isSeparatorItem && !s.isHidden && s.isEnabled && s.action != nil
                    && UIFuzzDeny.denied([it.title, s.title]) == nil {
                    out.append(([i, j], "\(it.title) › \(s.title)"))
                }
            } else if it.isEnabled, it.action != nil, UIFuzzDeny.denied([it.title, it.toolTip ?? ""]) == nil {
                out.append(([i], it.title))
            } else if UIFuzzDeny.denied([it.title]) != nil {
                skipped[context.components(separatedBy: " ").first ?? "", default: []].insert("menu item “\(it.title)”")
            }
        }
        return out
    }

    func perform(_ menu: NSMenu, _ path: [Int]) {
        if path.count == 2, let sub = menu.item(at: path[0])?.submenu { sub.performActionForItem(at: path[1]) }
        else { menu.performActionForItem(at: path[0]) }
    }

    /// Works one control on the main window and checks what follows. `rediscover` finds it again after a menu item
    /// changed the screen.
    func work(_ e: UIFuzzEl) {
        let route = app.router.route
        let screen = app.router.screen
        let before = visibleWindows()
        UIFuzzGuards.menus = []
        var cov = coverage[screen.rawValue, default: [:]]
        cov[e.kind, default: 0] += 1
        coverage[screen.rawValue] = cov
        switch e.kind {
        case .press:
            step("press \(e.describe)")
            AX.act(e.obj, "accessibilityPerformPress")
            h.pump(opt.settle)
            aftermath(of: e.describe, before: before, reopen: { [self] in
                let b = visibleWindows()
                AX.act(e.obj, "accessibilityPerformPress")
                h.pump(opt.popupSettle)
                return newWindows(since: b).first
            })
        case .slider, .stepper, .toggle, .text:
            let band = rowBand(of: e)
            valueControl(e, in: h.window) { label in
                h.pump(opt.settle)
                checkBand(band, of: e, label)
                checkShellStable(label)
                aftermath(of: label, before: before, reopen: nil)
            }
        case .popup:
            guard let cell = e.obj as? NSPopUpButtonCell, let menu = cell.menu else {
                step("press popup \(e.describe)")
                AX.act(e.obj, "accessibilityPerformPress")
                h.pump(opt.settle)
                aftermath(of: e.describe, before: before, reopen: nil)
                return
            }
            let selected = cell.pullsDown ? -1 : cell.indexOfSelectedItem
            menuItems(menu, of: e.describe, anchor: e.frame, before: before)
            if selected >= 0, selected < menu.numberOfItems, cell.indexOfSelectedItem != selected {
                step("restore “\(e.name)” to item \(selected)")
                menu.performActionForItem(at: selected)
                h.pump(opt.settle)
            }
        case .rowMenu:
            step("context menu on \(e.describe)")
            AX.act(e.obj, "accessibilityPerformShowMenu")
            h.pump(opt.settle)
            if let m = UIFuzzGuards.menus.last {
                UIFuzzGuards.menus = []
                menuItems(m.menu, of: "the context menu of \(e.describe)", anchor: e.frame, before: before)
            }
        }
        if app.router.route != route {
            step("back to \(route.screen.rawValue)")
            app.router.go(route.screen, route.param)
            h.pump(opt.settle)
        }
    }

    private func menuItems(_ menu: NSMenu, of what: String, anchor: CGRect, before: Set<ObjectIdentifier>) {
        let all = items(menu)
        let pick = all.count <= opt.maxMenuItems ? all
            : (0..<opt.maxMenuItems).map { all[$0 * all.count / opt.maxMenuItems] }
        for it in pick {
            let route = app.router.route
            step("\(what) › “\(it.title)”")
            UIFuzzGuards.menus = []
            perform(menu, it.path)
            h.pump(opt.settle)
            aftermath(of: "“\(it.title)” in \(what)", before: before, reopen: nil)
            if app.router.route != route { app.router.go(route.screen, route.param); h.pump(opt.settle) }
        }
    }

    /// After a control acted: menus it popped (their first items), popups it opened, the shell, the window.
    private func aftermath(of what: String, before: Set<ObjectIdentifier>, reopen: (() -> NSWindow?)?) {
        if popupDepth == 0, let m = UIFuzzGuards.menus.last {
            UIFuzzGuards.menus = []
            let loc = h.window.convertPoint(fromScreen: m.location)
            if !CGRect(origin: .zero, size: h.actualSize).insetBy(dx: -1, dy: -1).contains(loc) {
                issue("menu off window", "\(what) pops its menu at \(Int(loc.x)),\(Int(h.actualSize.height - loc.y)), outside the window", key: what)
            }
            let saved = opt.maxMenuItems
            opt.maxMenuItems = min(saved, 3)
            menuItems(m.menu, of: "the menu of \(what)", anchor: .zero, before: before)
            opt.maxMenuItems = saved
        }
        for w in newWindows(since: before) where w.isVisible {
            popup(w, from: what, reopen: reopen)
            if w.isVisible { forceClose(w) }
        }
        let exc = UIFuzzGuards.exceptions
        if !exc.isEmpty {
            for x in exc { issue("exception", x, key: x) }
            UIFuzzGuards.exceptions = []
        }
    }

    /// Controls on the same row as `e` (overlapping it vertically, within 500 pt): they must not move while it moves.
    private func rowBand(of e: UIFuzzEl) -> [String: CGRect] {
        var out: [String: CGRect] = [:]
        for o in discover(in: h.window) where o.key != e.key && o.visible
            && o.frame.maxY > e.frame.minY + 1 && o.frame.minY < e.frame.maxY - 1 && abs(o.frame.midX - e.frame.midX) < 500 {
            out[o.key] = o.frame
        }
        return out
    }

    private func checkBand(_ band: [String: CGRect], of e: UIFuzzEl, _ label: String) {
        guard !band.isEmpty else { return }
        let now = Dictionary(discover(in: h.window).map { ($0.key, $0.frame) }, uniquingKeysWith: { a, _ in a })
        for (k, f) in band {
            guard let g = now[k] else { continue }   // appeared / disappeared with the value: content, not layout
            if abs(g.minX - f.minX) > 0.5 || abs(g.minY - f.minY) > 0.5 || abs(g.width - f.width) > 0.5 {
                issue("sibling jumps", "\(label): \(k) moved \(Self.r(f)) → \(Self.r(g))", key: "\(e.key) → \(k)")
            }
        }
    }

    // MARK: whole screens

    /// Opens `screen` and works its controls (all, or an even spread of `maxControlsPerScreen`), checking after each.
    func sweep(_ screen: Screen, size: CGSize) {
        context = "\(screen.rawValue) \(Int(size.width))×\(Int(size.height))"
        trail = []
        h.resize(size)
        step("open \(screen.rawValue) at \(Int(size.width))×\(Int(size.height))")
        app.router.go(screen)
        h.pump(0.5)
        restoreShellState()
        rebaseShell()
        let all = discover(in: h.window)
        checkWindow("on arrival", elements: all)
        lintBaseline = []
        lint("on arrival", baseline: true)
        var todo: [UIFuzzEl] = []
        for e in all where e.visible {
            if let w = UIFuzzDeny.denied(e.texts) {
                skipped[screen.rawValue, default: []].insert("“\(e.name)” (\(w))")
            } else { todo.append(e) }
        }
        if todo.count > opt.maxControlsPerScreen {
            // An even spread, value controls and menus first (they are fewer and find the size / jump bugs).
            let n = opt.maxControlsPerScreen
            let other = todo.filter { $0.kind != .press }, press = todo.filter { $0.kind == .press }
            let k = min(other.count, n / 2)
            func spread(_ a: [UIFuzzEl], _ m: Int) -> [UIFuzzEl] { m >= a.count ? a : (0..<m).map { a[$0 * a.count / m] } }
            todo = spread(other, k) + spread(press, n - k)
        }
        for target in todo {
            // Find it again (earlier controls may have changed the screen).
            guard let e = discover(in: h.window).first(where: { $0.key == target.key }), e.visible else { continue }
            let t0 = CACurrentMediaTime()
            work(e)
            restoreShellState()
            if CACurrentMediaTime() - t0 > 5 { print("UIFUZZ slow: \(e.describe) took \(Int(CACurrentMediaTime() - t0)) s") }
            // The sidebar toggle is meant to move the regions.
            if !(h.frame("sidebar.toggle").map { $0.insetBy(dx: -2, dy: -2).contains(CGPoint(x: e.frame.midX, y: e.frame.midY)) } ?? false) {
                checkShellStable("working \(e.describe)")
            }
            checkWindow("after \(e.describe)")
            lint("after \(e.describe)")
            rebaseShell()
            trail = [trail.first ?? ""]
        }
        // Nothing left running hot.
        h.pump(0.6)
        let cpu = h.mainThreadCPU(over: 0.6)
        if cpu > 35 { issue("cpu", String(format: "main thread at %.0f %% of a core after working every control", cpu), key: "cpu") }
    }

    /// Puts back the shell state a control may have flipped (sidebar, help layer), so the next control starts alike.
    func restoreShellState() {
        if ShellPrefs.collapsed { ShellPrefs.collapsed = false }
        if HelpLayer.shared.isOn { HelpLayer.shared.isOn = false }
        if app.trackInfoIndex != nil { app.trackInfoIndex = nil }
        let w = (ShellPrefs.storedWidth ?? 0)
        if w != 0, w != Double(Tokens.sidebarWidth) {
            print("UIFUZZ note: sidebar.width was \(w) after \(UIFuzzGuards.currentStep); reset")
            ShellPrefs.setStoredWidth(Double(Tokens.sidebarWidth))
        }
        for w in NSApp.windows where w.isVisible && w !== h.window { forceClose(w) }
        settle()
    }

    /// Pumps until the shell's regions stop moving (the sidebar slides with Tokens.smooth; screens animate in):
    /// two equal reads 50 ms apart, at most 1.5 s.
    func settle() {
        var last = shell()
        var same = 0
        for _ in 0..<30 {
            h.pump(0.05)
            let now = shell()
            same = now == last ? same + 1 : 0
            last = now
            if same >= 2 { return }
        }
    }
}

extension UIFuzz {
    /// The first text a popup shows (its title, as a person would name it), up to 40 characters.
    func firstText(_ w: NSWindow) -> String {
        guard let root = w.contentView else { return "" }
        var budget = 400
        func find(_ o: NSObject) -> String? {
            budget -= 1
            guard budget > 0 else { return nil }
            if AX.role(o) == "AXStaticText" {
                let t = (AX.kv(o, "accessibilityValue") as? String) ?? AX.str(o, "accessibilityLabel")
                if !t.trimmingCharacters(in: .whitespaces).isEmpty { return String(t.prefix(40)) }
            }
            for c in AX.children(o) { if let t = find(c) { return t } }
            return nil
        }
        return find(root) ?? ""
    }
}

// MARK: - UILint after interactions

extension UIFuzz {
    /// The uilint agent's generic invariants (UILint.swift) on the window and its popups, after an interaction.
    /// Violations already there when the screen opened (`lintBaseline`) belong to the UILint matrix, not to the
    /// interaction: only new ones are issues here. `lintKinds` limits the kinds (walks: layout breakage only).
    func lint(_ what: String, baseline: Bool = false) {
        guard opt.lint else { return }
        let screen = app.router.screen.rawValue
        var regions: [String: CGRect] = [:]
        for id in UILint.Options().regionIDs { if let f = h.frame(id), f.width > 1, f.height > 1 { regions[id] = f } }
        let size = h.actualSize
        var o = UILint.Options()
        o.dataStrings = dataStrings
        o.ignore = UILintAllow.ignore
        var v = UILint.check(root: h.host, size: size, screen: screen, state: what, regions: regions, options: o)
        v += UILint.childWindows(of: h.window, screen: screen, state: what, size: size, options: o)
        v = v.filter { !o.ignore($0) }
        if baseline { lintBaseline.formUnion(v.map(\.key)); return }
        for x in v where !lintBaseline.contains(x.key) && (lintKinds?.contains(x.kind) ?? true) {
            issue("lint \(x.kind.rawValue)", x.description, key: x.key)
        }
    }
}
