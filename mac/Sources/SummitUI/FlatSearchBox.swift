import AppKit
import SwiftUI

/// [aksearch] The one search / filter field of the app, in AppKit (native text entry, FlatSearchField's look: glass,
/// field, clear button, tint background, 1 pt underline that turns sign-blue with focus).
///
/// Typing touches no SwiftUI state: a keystroke only edits the field (and shows / hides the clear button). Who reads
/// the text gets it through callbacks:
/// - `onTextChange` on every keystroke (AppKit screens: start an off-main job there, cancelling the stale one),
/// - `onCommit` once typing pauses for `debounce` seconds (and at once on Return, Esc and the clear button) — the
///   SwiftUI wrapper `NativeSearchField` writes its binding here, so a SwiftUI parent re-renders once per pause, never
///   per key,
/// - `onSubmit` on Return, `onEscape` on Esc (after the field cleared itself and gave up focus).
/// Focus: `SearchFocus` (the `@FocusState` equivalent) or `focus()` / `resign()`.
@MainActor public final class FlatSearchBox: NSView, NSSearchFieldDelegate {
    public let field = FlatSearchTextField()
    private let glass = NSImageView()
    private let clear = NSButton()
    private let underline = CALayer()

    /// Every keystroke (no SwiftUI work: keep it cheap, hand heavy work to a background job).
    public var onTextChange: (String) -> Void = { _ in }
    /// The text once typing pauses for `debounce` s, and at once on Return / Esc / clear. Only called when it changed.
    public var onCommit: (String) -> Void = { _ in }
    public var onSubmit: (String) -> Void = { _ in }
    /// Esc (the field has already cleared itself and resigned).
    public var onEscape: () -> Void = {}
    public var onFocusChange: (Bool) -> Void = { _ in }
    /// Arrow keys, Return and Esc before the field's own handling (list navigation from the field). Return true when
    /// handled. The text is committed first, so the handler sees what is typed.
    public var onKey: (FlatSearchKey) -> Bool = { _ in false }
    /// Seconds of typing pause before `onCommit` (0: every keystroke).
    public var debounce: Double = 0.15
    /// Esc clears the text (default); false: Esc only leaves the field.
    public var escapeClears = true
    /// Esc in an empty field goes on up the responder chain (closes a sheet / popover); false: the field keeps it.
    public var escapePassesThrough = true

    /// The last text handed to `onCommit` (or set from outside).
    public private(set) var committed = ""
    public private(set) var isFocused = false
    private var pending: Timer?

    public var text: String {
        get { field.stringValue }
        set { setText(newValue) }
    }

    /// [akdecks] The look. `.flat`: FlatSearchField's (glass, tint, underline, clear button). `.outlined(fontSize)`: the
    /// plain filter field (NativeTextField in a 1 pt `Tokens.line` rounded rect, `Tokens.radius`, 6 pt padding; no
    /// glass, tint, underline or clear button), e.g. Controllers' rekordbox filter.
    public enum Style: Equatable { case flat, outlined(fontSize: CGFloat) }
    public let style: Style
    private var fontSize: CGFloat { if case .outlined(let f) = style { f } else { 12.5 } }

    public init(prompt: String, style: Style = .flat) {
        self.style = style
        super.init(frame: NSRect(x: 0, y: 0, width: 320, height: 28))
        wantsLayer = true
        glass.image = NSImage(systemSymbolName: "magnifyingglass", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        glass.setAccessibilityElement(false)
        field.isBordered = false
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = Typo.nsBody(fontSize)
        field.textColor = NSTokens.text
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.lineBreakMode = .byClipping
        if let c = field.cell as? NSSearchFieldCell {
            c.searchButtonCell = nil   // our own glass and clear button (the flat look), not the bezel's
            c.cancelButtonCell = nil
            c.maximumRecents = 0
        }
        field.sendsSearchStringImmediately = false
        field.sendsWholeSearchString = true
        field.delegate = self
        field.box = self
        setPrompt(prompt)
        clear.isBordered = false
        clear.image = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: "Clear")?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        clear.contentTintColor = NSTokens.faint
        clear.target = self
        clear.action = #selector(clearText)
        clear.toolTip = "Clear"
        clear.setAccessibilityLabel("Clear")
        clear.refusesFirstResponder = true
        if style == .flat {
            [glass, field, clear].forEach(addSubview)
            layer?.addSublayer(underline)
        } else {
            addSubview(field)
            clear.isHidden = true
            layer?.borderWidth = 1
            layer?.cornerRadius = Tokens.radius
        }
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }
    override public var isFlipped: Bool { true }
    override public var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: 28) }
    override public func invalidateIntrinsicContentSize() {}

    public func setPrompt(_ prompt: String) {
        // As SwiftUI's TextField drew FlatSearchField's prompt (placeholder colour, not the style's).
        field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(fontSize)])
        field.setAccessibilityPlaceholderValue(prompt)
        field.setAccessibilityLabel(prompt)
    }

    /// Sets the text from outside (no callbacks). Ignored while the user is typing something else.
    public func setText(_ s: String) {
        committed = s
        guard field.stringValue != s else { return }
        if field.currentEditor() != nil, pending != nil { return }   // mid-typing: the user's text wins
        field.stringValue = s
        refresh()
    }

    public func focus() {
        guard let w = window else { wantsFocus = true; return }
        if field.currentEditor() == nil, w.makeFirstResponder(field), let ed = field.currentEditor() {
            ed.selectedRange = NSRange(location: (field.stringValue as NSString).length, length: 0)   // type on, don't replace
        }
    }
    public func resign() {
        wantsFocus = false
        if field.currentEditor() != nil { window?.makeFirstResponder(nil) }
    }
    var wantsFocus = false
    override public func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if wantsFocus, window != nil {
            wantsFocus = false
            RunLoop.main.perform(inModes: [.common]) { [weak self] in MainActor.assumeIsolated { self?.focus() } }
        }
    }

    override public func layout() {
        super.layout()
        placeSubviews()
    }
    private func placeSubviews() {
        let h = bounds.height
        if style != .flat {
            // NativeTextField's text sat 6 pt in; NSSearchField's cell insets 2 pt more (and 1 pt lower).
            let fh = FlatSearchBox.fieldHeight(fontSize)
            field.frame = CGRect(x: 4, y: ((h - fh) / 2 - 1).rounded(.down), width: max(0, bounds.width - 8), height: fh)
            return
        }
        glass.frame = CGRect(x: 8, y: (h - 14) / 2, width: 13, height: 14)
        let clearW: CGFloat = 17   // [aksearch] always reserved: the first keystroke must not resize the field (its editor re-lays out)
        clear.frame = CGRect(x: bounds.width - 8 - 13, y: (h - 14) / 2, width: 13, height: 14)
        let fh = FlatSearchBox.fieldHeight
        // NSSearchField's cell insets its text 2 pt more than the NSTextField it replaces (and sits 1 pt lower).
        field.frame = CGRect(x: 25, y: (h - fh) / 2 - 1, width: max(0, bounds.width - 25 - 8 - clearW), height: fh)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        underline.frame = CGRect(x: 0, y: h - 1, width: bounds.width, height: 1)
        CATransaction.commit()
    }
    /// One line of Inter 12.5 (as the NSTextField it replaces measured itself).
    static let fieldHeight: CGFloat = fieldHeight(12.5)
    private static var heights: [CGFloat: CGFloat] = [:]
    static func fieldHeight(_ size: CGFloat) -> CGFloat {
        if let h = heights[size] { return h }
        let t = NSTextField(labelWithString: "Ag"); t.font = Typo.nsBody(size); t.isBordered = false; t.isBezeled = false
        let h = ceil(t.intrinsicContentSize.height)
        heights[size] = h
        return h
    }

    func setFocused(_ f: Bool) {
        guard f != isFocused else { return }
        isFocused = f
        refresh()
        onFocusChange(f)
    }

    private struct Ink { let glass: NSColor; let bg: CGColor; let line: CGColor }
    private static let focusedInk = Ink(glass: NSTokens.tube.usingColorSpace(.sRGB) ?? NSTokens.tube,
                                        bg: NSColor(Tokens.tint(0.05)).usingColorSpace(.sRGB)!.cgColor, line: NSTokens.sign.usingColorSpace(.sRGB)!.cgColor)
    private static let idleInk = Ink(glass: NSTokens.faint.usingColorSpace(.sRGB) ?? NSTokens.faint,
                                     bg: NSColor(Tokens.tint(0.03)).usingColorSpace(.sRGB)!.cgColor, line: NSTokens.line.usingColorSpace(.sRGB)!.cgColor)
    func refresh() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if style != .flat {
            layer?.borderColor = NSTokens.line.cgColor
            CATransaction.commit()
            return
        }
        let ink = isFocused ? Self.focusedInk : Self.idleInk   // [aksearch] resolved once: no appearance lookups per keystroke
        if glass.contentTintColor !== ink.glass { glass.contentTintColor = ink.glass }
        layer?.backgroundColor = ink.bg
        underline.backgroundColor = ink.line
        CATransaction.commit()
        let empty = field.stringValue.isEmpty
        // Frames set directly, never needsLayout: inside a SwiftUI host that bubbles up to a whole-window layout pass.
        if clear.isHidden != empty { clear.isHidden = empty }
    }

    /// Hands the current text to `onCommit` now (cancels the pending debounce).
    public func commitNow() {
        pending?.invalidate(); pending = nil
        let s = field.stringValue
        guard s != committed else { return }
        committed = s
        onCommit(s)
    }

    private func scheduleCommit() {
        pending?.invalidate()
        guard debounce > 0 else { pending = nil; commitNow(); return }
        // A run-loop timer in common modes (not the main queue): it also fires inside tracking loops and nested runs.
        let t = Timer(timeInterval: debounce, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.pending = nil; self?.commitNow() }
        }
        RunLoop.main.add(t, forMode: .common)
        pending = t
    }

    @objc private func clearText() {
        field.stringValue = ""
        refresh()
        onTextChange("")
        commitNow()
    }

    /// From the field (NSSearchField doesn't forward controlTextDidChange to its delegate reliably).
    func textChanged() {
        refresh()
        onTextChange(field.stringValue)
        scheduleCommit()
    }
    func endedEditing() {
        setFocused(false)
        if pending != nil { commitNow() }
    }
    public func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        let key: FlatSearchKey? = sel == #selector(NSResponder.moveUp(_:)) ? .up : sel == #selector(NSResponder.moveDown(_:)) ? .down
            : sel == #selector(NSResponder.insertNewline(_:)) ? .return : sel == #selector(NSResponder.cancelOperation(_:)) ? .escape : nil
        if let key { commitNow(); if onKey(key) { return true } }
        if sel == #selector(NSResponder.insertNewline(_:)) {
            commitNow()
            onSubmit(field.stringValue)
            return true
        }
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            let hadText = !field.stringValue.isEmpty
            if escapeClears, hadText { field.stringValue = ""; refresh(); onTextChange("") }
            commitNow()
            window?.makeFirstResponder(nil)
            onEscape()
            // An empty field passes Esc on (a sheet or popover closes, as it did with the SwiftUI field).
            if !hadText, escapePassesThrough { nextResponder?.tryToPerform(#selector(NSResponder.cancelOperation(_:)), with: nil) }
            return true
        }
        return false
    }
}

/// Keys `FlatSearchBox.onKey` sees.
public enum FlatSearchKey: Sendable { case up, down, `return`, escape }

/// The text field inside `FlatSearchBox`: a native NSSearchField (search-field accessibility role, native editing) with
/// the bezel, the search and the cancel buttons off (the box draws the flat look).
@MainActor public final class FlatSearchTextField: NSSearchField {
    weak var box: FlatSearchBox?
    // The box places it; a keystroke must not invalidate sizes up into a SwiftUI host (a whole-window layout pass).
    override public var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: FlatSearchBox.fieldHeight) }
    override public func invalidateIntrinsicContentSize() {}
    override public func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { box?.setFocused(true) }
        return ok
    }
    override public func textDidChange(_ n: Notification) { super.textDidChange(n); box?.textChanged() }
    override public func textDidEndEditing(_ n: Notification) { super.textDidEndEditing(n); box?.endedEditing() }
}

/// [aklower] Focusing a text field runs AppKit's password-AutoFill heuristic (`NSAutoFillHeuristicController`): on the
/// next run-loop turn it asks the field for its previous and next valid key views, and with no explicit key loop AppKit
/// finds them by gathering and geometrically sorting every view in the window. In Perform's window that was about half
/// of a click-to-focus (2-4 ms, more under load): the typing scenarios' one long frame.
///
/// `KeyLoop.install()` (at launch) gives every NSTextField (AppKit subclasses, NSSearchField, the fields behind SwiftUI's
/// TextField, alert accessory fields) a cheap answer when it has no explicit key loop: none (no whole-window sort).
/// AppKit's own answer runs whenever it's cheap or needed: a field with an explicit loop (`nextKeyView` /
/// `previousKeyView` set: AppKit walks it), while a Tab / Shift-Tab key is being handled, and wherever `cheap` is off.
/// Nothing to adopt per class.
@MainActor public enum KeyLoop {
    /// Off: always AppKit's full answer (A/B in tests).
    public static var cheap = true
    private static var installed = false

    /// Tab / Shift-Tab being handled (the event AppKit is dispatching): the real key-view neighbours are wanted.
    static var wantsFull: Bool { !cheap || isTab(NSApp.currentEvent) }
    /// A Tab or Shift-Tab key press.
    public static func isTab(_ e: NSEvent?) -> Bool {
        guard let e, e.type == .keyDown else { return false }
        return e.keyCode == 48 || e.charactersIgnoringModifiers == "\t" || e.charactersIgnoringModifiers == "\u{19}"
    }

    /// Once, on the main thread, before windows show (AppDelegate and AppModel call it; idempotent).
    public static func install() {
        guard !installed, ProcessInfo.processInfo.environment["SUMMIT_KEYLOOP_OFF"] == nil else { return }
        installed = true
        for (sel, next) in [(#selector(getter: NSView.nextValidKeyView), true), (#selector(getter: NSView.previousValidKeyView), false)] {
            guard let viewMethod = class_getInstanceMethod(NSView.self, sel) else { continue }
            // NSTextField's own implementation if it has one (as a method of that class), else NSView's.
            var count: UInt32 = 0
            let own = class_copyMethodList(NSTextField.self, &count).map { list -> Method? in
                defer { free(list) }
                return (0..<Int(count)).map { list[$0] }.first { method_getName($0) == sel }
            } ?? nil
            typealias Getter = @convention(c) (AnyObject, Selector) -> Unmanaged<NSView>?
            let original = unsafeBitCast(method_getImplementation(own ?? viewMethod), to: Getter.self)
            let block: @convention(block) (NSTextField) -> NSView? = { field in
                MainActor.assumeIsolated {
                    // An explicit loop: AppKit's own walk along it (cheap, and it knows which views can take the focus).
                    // No explicit loop: AppKit would sort the whole window by position; only for a real Tab.
                    if wantsFull || (next ? field.nextKeyView : field.previousKeyView) != nil { return original(field, sel)?.takeUnretainedValue() }
                    return nil
                }
            }
            let imp = imp_implementationWithBlock(block)
            if let own { method_setImplementation(own, imp) } else { class_addMethod(NSTextField.self, sel, imp, method_getTypeEncoding(viewMethod)) }
        }
    }
}

/// `@FocusState` for a `NativeSearchField` (an AppKit field SwiftUI's focus system doesn't see). Keep one in `@State`;
/// `focus()` works before the field is on screen (it focuses once it is).
@MainActor public final class SearchFocus {
    weak var box: FlatSearchBox?
    private var wanted = false
    public init() {}
    public var isFocused: Bool { box?.isFocused ?? false }
    public func focus() {
        if let box { box.focus() } else { wanted = true }
    }
    public func resign() { wanted = false; box?.resign() }
    func attach(_ b: FlatSearchBox) {
        box = b
        if wanted { wanted = false; b.focus() }
    }
}

/// [aksearch] SwiftUI wrapper of `FlatSearchBox`, a drop-in for `FlatSearchField`: the binding is written once typing
/// pauses (`debounce`, 150 ms) and at once on Return / Esc / clear — never per keystroke — so the parent's body runs
/// once per pause instead of per key. `onEscape` replaces `.onExitCommand` (Esc never reaches SwiftUI from the field).
public struct NativeSearchField: NSViewRepresentable {
    @Binding var text: String
    let prompt: String
    var focus: SearchFocus?
    var debounce: Double
    var onSubmit: () -> Void
    var onEscape: (() -> Void)?
    var anchor: ((NSView) -> Void)?
    var onKey: ((FlatSearchKey) -> Bool)?

    public init(_ prompt: String, text: Binding<String>, focus: SearchFocus? = nil, debounce: Double = 0.15,
                onSubmit: @escaping () -> Void = {}, onEscape: (() -> Void)? = nil, onKey: ((FlatSearchKey) -> Bool)? = nil,
                onMake: ((NSView) -> Void)? = nil) {
        _text = text; self.prompt = prompt; self.focus = focus; self.debounce = debounce
        self.onSubmit = onSubmit; self.onEscape = onEscape; self.onKey = onKey; self.anchor = onMake
    }

    public func makeNSView(context: Context) -> FlatSearchBox {
        let b = FlatSearchBox(prompt: prompt)
        b.setText(text)
        anchor?(b)
        return b
    }
    public func updateNSView(_ b: FlatSearchBox, context: Context) {
        let binding = $text
        b.debounce = debounce
        b.onCommit = { s in if binding.wrappedValue != s { binding.wrappedValue = s } }
        b.onSubmit = { _ in onSubmit() }
        b.onEscape = { onEscape?() }
        b.onKey = { k in onKey?(k) ?? false }
        if text != b.committed { b.setText(text) }   // set from elsewhere (a route, an example, a reset)
        if let focus, focus.box !== b { focus.attach(b) }
    }
    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: FlatSearchBox, context: Context) -> CGSize? {
        let w = proposal.width ?? 320
        return CGSize(width: w.isFinite ? w : 320, height: 28)
    }
}

/// [aksearch] A plain one-line text field (no glass / underline: the caller draws its frame), SwiftUI's
/// `TextField(...).textFieldStyle(.plain)` in AppKit with `NativeSearchField`'s rule: the binding is written once typing
/// pauses (`debounce`) and at once on Return / leaving the field, never per keystroke.
public struct NativeTextField: NSViewRepresentable {
    @Binding var text: String
    let prompt: String
    var fontSize: CGFloat
    var debounce: Double
    var onSubmit: () -> Void

    public init(_ prompt: String, text: Binding<String>, fontSize: CGFloat = 12.5, debounce: Double = 0.15, onSubmit: @escaping () -> Void = {}) {
        _text = text; self.prompt = prompt; self.fontSize = fontSize; self.debounce = debounce; self.onSubmit = onSubmit
    }

    public final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: NativeTextField
        var committed = ""
        var pending: Timer?
        init(_ p: NativeTextField) { parent = p }
        func commit(_ f: NSTextField) {
            pending?.invalidate(); pending = nil
            let s = f.stringValue
            guard s != committed else { return }
            committed = s
            if parent.text != s { parent.text = s }
        }
        public func controlTextDidChange(_ n: Notification) {
            guard let f = n.object as? NSTextField else { return }
            pending?.invalidate()
            let t = Timer(timeInterval: parent.debounce, repeats: false) { [weak self, weak f] _ in
                MainActor.assumeIsolated { if let f { self?.commit(f) } }
            }
            RunLoop.main.add(t, forMode: .common)
            pending = t
        }
        public func controlTextDidEndEditing(_ n: Notification) { if let f = n.object as? NSTextField { commit(f) } }
        public func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
            if sel == #selector(NSResponder.insertNewline(_:)), let f = control as? NSTextField { commit(f); parent.onSubmit(); return true }
            return false
        }
    }
    public func makeCoordinator() -> Coordinator { Coordinator(self) }

    public func makeNSView(context: Context) -> NSTextField {
        let f = NSTextField()
        f.isBordered = false
        f.isBezeled = false
        f.drawsBackground = false
        f.focusRingType = .none
        f.font = Typo.nsBody(fontSize)
        f.textColor = NSTokens.text
        f.cell?.isScrollable = true
        f.cell?.wraps = false
        f.lineBreakMode = .byClipping
        f.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(fontSize)])
        f.setAccessibilityLabel(prompt)
        f.delegate = context.coordinator
        f.stringValue = text
        context.coordinator.committed = text
        return f
    }
    public func updateNSView(_ f: NSTextField, context: Context) {
        let c = context.coordinator
        c.parent = self
        if text != c.committed, c.pending == nil { c.committed = text; f.stringValue = text }
    }
    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSTextField, context: Context) -> CGSize? {
        let w = proposal.width ?? 200
        return CGSize(width: w.isFinite ? w : 200, height: ceil(nsView.intrinsicContentSize.height))
    }
}
