import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [akshell] The top bar in AppKit: sidebar toggle, back / forward, the screen title, (stems activity, tools,) the
/// vibe / name search box and its options. Frames only; a keystroke in the search box or a route change touches no
/// SwiftUI. The stems activity + tools buttons and the search options keep their SwiftUI popovers in two small
/// hosting views (low frequency: they change on a click or once a second while stems are prepared).
@MainActor final class ShellTopBar: NSView {
    private let model: AppModel
    private let state: ShellState
    private let toggle = ShellIconButton(symbol: "sidebar.left", size: 12)
    private let back = ShellIconButton(symbol: "chevron.left", size: 12)
    private let forward = ShellIconButton(symbol: "chevron.right", size: 12)
    /// [swshell] All commands (⌘K).
    private let commands = ShellIconButton(symbol: "command", size: 12)
    private let title = ShellTitleLabel()
    private let search: FlatSearchBox   // aksearch's shared AppKit search field
    private var lastQuery = ""
    private let tools: ShellFitHostingView
    private let options: ShellFitHostingView
    private var loop: ShellObservation?
    private var lastToken = 0

    override var isFlipped: Bool { true }

    init(model: AppModel, state: ShellState) {
        self.model = model
        self.state = state
        search = FlatSearchBox(prompt: L("shell.searchPh", en: "Search a vibe or a name"))
        let env = ShellEnvironment(model: model, router: model.router)
        tools = ShellFitHostingView(content: HStack(spacing: Tokens.s2) { StemsActivityButton(); ToolsButton() }.modifier(env))
        options = ShellFitHostingView(content: SearchOptionsButton().modifier(env))
        super.init(frame: NSRect(x: 0, y: 0, width: 1300, height: Tokens.topBarHeight))
        let r = model.router
        toggle.action = { ShellPrefs.toggleCollapsed() }
        toggle.uiAnchor("sidebar.toggle")
        back.action = { r.back() }
        back.help = L("backTip")
        back.uiAnchor("topbar.back")
        forward.action = { r.forward() }
        forward.help = L("fwdTip")
        commands.action = { ShellPalette.shared.toggle(model) }
        commands.help = L("cmd.tip", en: "Every command in one list: type what you want to do  (⌘K)")
        commands.uiAnchor("topbar.commands")
        title.uiAnchor("topbar.title")
        search.toolTip = L("searchTip", en: "Search by title, artist, or describe a sound: “rainy late night”, “acid”, “Daphni”") + "  (⌘F)"
        search.onSubmit = { r.search($0) }
        search.onEscape = { r.searchQuery = "" }
        search.debounce = 0   // nothing reads the text before Return
        search.escapePassesThrough = false
        search.setText(r.searchQuery)
        search.uiAnchor("shell.search")
        lastQuery = r.searchQuery
        for h in [tools, options] { h.onFitChange = { [weak self] in self?.needsLayout = true } }
        [toggle, back, forward, title, tools, search, options, commands].forEach(addSubview)
        lastToken = r.focusSearchToken
        loop = ShellObservation(read: {
            _ = r.screen; _ = r.canGoBack; _ = r.canGoForward; _ = r.searchQuery; _ = r.focusSearchToken
            _ = state.collapsed; _ = state.trafficLights; _ = state.compact
        }, apply: { [weak self] in self?.update() })
    }
    required init?(coder: NSCoder) { fatalError() }

    private var lastTitle = ""
    private func update() {
        let r = model.router
        let t = r.screen.title
        if t != lastTitle { lastTitle = t; title.text = t; needsLayout = true }
        back.isEnabled = r.canGoBack
        forward.isEnabled = r.canGoForward
        toggle.help = state.collapsed ? L("shell.showSidebar", en: "Show the sidebar (⌃⌘S)") : L("shell.hideSidebar", en: "Hide the sidebar (⌃⌘S)")
        toggle.title = state.collapsed && !state.compact ? L("shell.showSidebarWord", en: "Show sidebar") : nil
        let onPerform = r.screen == .perform
        let hideSearch = r.screen == .search || onPerform   // Search has its own field; Perform uses its browser search
        if search.isHidden != hideSearch { search.isHidden = hideSearch; needsLayout = true }
        if options.isHidden != onPerform { options.isHidden = onPerform; needsLayout = true }
        if tools.isHidden != onPerform { tools.isHidden = onPerform; needsLayout = true }
        if commands.isHidden != onPerform { commands.isHidden = onPerform; needsLayout = true }
        title.quiet = onPerform
        if r.searchQuery != lastQuery {
            lastQuery = r.searchQuery
            if search.field.currentEditor() == nil { search.setText(r.searchQuery) }
        }
        if r.focusSearchToken != lastToken {
            lastToken = r.focusSearchToken
            if !hideSearch { search.focus() }
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let h = bounds.height, s2 = Tokens.s2
        var x = Tokens.s3
        if state.collapsed && state.trafficLights { x += 64 + s2 }   // traffic lights (windowed only)
        func place(_ v: NSView, _ w: CGFloat, _ vh: CGFloat) {
            let r = CGRect(x: x, y: ((h - vh) / 2).rounded(), width: w, height: vh)
            if v.frame != r { v.frame = r }
            x += w + s2
        }
        place(toggle, toggle.side.width, toggle.side.height)
        place(back, back.side.width, back.side.height)
        place(forward, forward.side.width, forward.side.height)
        // Right side, from the right edge.
        var rx = bounds.width - Tokens.s3
        func placeRight(_ v: NSView, _ w: CGFloat, _ vh: CGFloat) {
            rx -= w
            let r = CGRect(x: rx, y: ((h - vh) / 2).rounded(), width: w, height: vh)
            if v.frame != r { v.frame = r }
            rx -= s2
        }
        if !commands.isHidden { placeRight(commands, commands.side.width, commands.side.height) }
        if !options.isHidden { placeRight(options, options.fit.width, options.fit.height) }
        if !search.isHidden {
            // min 160, ideal 320, max 360: what's left after the title (≥ 16 pt gap) decides.
            let titleW = title.natural.width
            let free = rx - (x + s2 + titleW + Tokens.s4)
            let toolsW = tools.isHidden ? 0 : tools.fit.width + s2
            placeRight(search, min(360, max(160, free - toolsW)), 28)
        }
        if !tools.isHidden { placeRight(tools, tools.fit.width, tools.fit.height) }
        let tx = x + s2
        let tr = CGRect(x: tx, y: ((h - title.natural.height) / 2).rounded(), width: max(0, min(title.natural.width, rx - Tokens.s4 + s2 - tx)), height: title.natural.height)
        if title.frame != tr { title.frame = tr }
    }

    /// The first keystroke in the search box must not pay for the window's field editor and the text system's
    /// first use (measured: one 20–70 ms frame): build them once, soon after the bar lands in its window.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let w = window, !warmed else { return }
        warmed = true
        if Prewarm.enabled { Self.queueTyping(self, w, 0); return }
        ShellRunLoop.after(0.5) { [weak self, weak w] in
            guard let self, let w, let ed = w.fieldEditor(true, for: self.search.field) as? NSTextView,
                  let lm = ed.layoutManager, let tc = ed.textContainer else { return }
            ed.string = "warm"
            lm.ensureLayout(for: tc)
            ed.string = ""
        }
    }
    private var warmed = false

    /// [r31] The first key and the first click into any text field, ahead of time and a piece per idle step: the text
    /// system set itself up on them (5-10 ms each, a dropped frame), whatever the field. Typed into the window's field
    /// editor while nobody is editing, so it reaches no field; then the focus there and back.
    /// The queued step holds neither the bar nor the window: a window closed before its turn is freed.
    private static func queueTyping(_ bar: ShellTopBar, _ w: NSWindow, _ piece: Int) {
        Prewarm.idle("typing \(piece)") { [weak bar, weak w] in
            if let bar, let w, bar.warmTyping(w, piece) { queueTyping(bar, w, piece + 1) }
            return false
        }
    }
    /// One piece; false: done, or someone is typing.
    private func warmTyping(_ w: NSWindow, _ piece: Int) -> Bool {
        guard w.isVisible, !(w.firstResponder is NSText), let ed = w.fieldEditor(true, for: search.field) as? NSTextView, ed.delegate == nil else { return false }
        switch piece {
        case 0: ed.font = search.field.font; ed.string = "deep house 12"
        case 1: if let lm = ed.layoutManager, let tc = ed.textContainer { lm.ensureLayout(for: tc) }
        case 2: ed.string = ""; _ = ed.inputContext
        case 3: ed.insertText("d", replacementRange: NSRange(location: NSNotFound, length: 0))   // [r38] the text system's part of the first key, then the key's own
        case 4, 5:
            let (c, code): (String, UInt16) = piece == 4 ? ("d", 2) : ("\u{7F}", 51)
            if let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                        context: nil, characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: code) { ed.interpretKeyEvents([e]) }
        case 6:
            ed.string = ""
            ed.undoManager?.removeAllActions(withTarget: ed.textStorage as Any)
        default:
            let r = w.firstResponder
            if w.makeFirstResponder(search.field) { w.makeFirstResponder(r) }   // in one step: no key lands in between
            return false
        }
        return true
    }

    // Empty space drags the window (the title bar is hidden); a double-click zooms.
    override var mouseDownCanMoveWindow: Bool { true }
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { window?.performZoom(nil) } else { window?.performDrag(with: e) }
    }
}

/// A hosting view sized to its content (a few buttons): reports when that size changes, never asks its superview.
final class ShellFitHostingView: NSHostingView<AnyView> {
    /// SwiftUI reports the content's ideal size (onGeometryChange on the fixed-size content), set by the view.
    @MainActor final class Sink { var set: (CGSize) -> Void = { _ in } }
    var onFitChange: (() -> Void)?
    private(set) var fit = CGSize(width: 10, height: 10)
    convenience init<V: View>(content: V) {
        let sink = Sink()
        self.init(rootView: AnyView(content.fixedSize()
            .onGeometryChange(for: CGSize.self) { $0.size } action: { sink.set($0) }))
        sink.set = { [weak self] in self?.setFit($0) }
        sizingOptions = []
        safeAreaRegions = []
        fit = fittingSize
    }
    required init(rootView: AnyView) { super.init(rootView: rootView) }
    @MainActor required dynamic init?(coder: NSCoder) { fatalError() }
    override func layout() {   // counted like the kept screens' hosting views (UI QA layout gates)
        if !KeptHostingView.inWindowLayout { KeptHostingView.layouts += 1 }
        super.layout()
    }
    private func setFit(_ n: CGSize) {
        let n = CGSize(width: ceil(n.width), height: ceil(n.height))
        if n != fit, n.width > 0 { fit = n; onFitChange?() }
    }
}

/// SummitUI `IconButton` in AppKit: an SF symbol, muted → bright on hover with a faint fill, 35 % when disabled.
@MainActor final class ShellIconButton: NSView {
    var action: () -> Void = {}
    var help: String? { didSet { toolTip = help; setAccessibilityLabel(help) } }
    var isEnabled = true { didSet { if isEnabled != oldValue { tint(); setAccessibilityEnabled(isEnabled) } } }
    /// Lit (sign blue), like a liked heart.
    var active = false { didSet { if active != oldValue { tint() } } }
    func setSymbol(_ name: String) {
        guard name != symbolName else { return }
        symbolName = name
        image.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: pointSize, weight: .medium))
    }
    private var symbolName = ""
    private var pointSize: CGFloat = 12
    private let iconSide: CGSize
    /// The icon's place, plus the word beside it.
    var side: CGSize { CGSize(width: iconSide.width + (word.isHidden ? 0 : ceil(word.attributedStringValue.size().width) + 14), height: iconSide.height) }
    private let image = NSImageView()
    private let word = NSTextField(labelWithString: "")
    /// A word beside the icon, for a button an icon alone doesn't explain.
    var title: String? {
        didSet {
            guard title != oldValue else { return }
            word.isHidden = title == nil
            word.attributedStringValue = NSAttributedString(string: title ?? "", attributes: [.font: ShellFont.exo(11.5)])
            tint(); needsLayout = true
        }
    }
    private var hover = false { didSet { tint() } }
    private var tracking: NSTrackingArea?
    private let symbol: String

    init(symbol: String, size: CGFloat) {
        self.symbol = symbol
        iconSide = CGSize(width: size + 16, height: size + 14)
        symbolName = symbol
        pointSize = size
        super.init(frame: NSRect(origin: .zero, size: iconSide))
        wantsLayer = true
        layer?.cornerRadius = Tokens.radius
        word.isHidden = true
        addSubview(word)
        image.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: size, weight: .medium))
        image.imageScaling = .scaleNone
        addSubview(image)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(symbol)
        tint()
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layout() {
        super.layout()
        image.frame = word.isHidden ? bounds : CGRect(x: 0, y: 0, width: iconSide.width, height: bounds.height)
        let h = ceil(word.attributedStringValue.size().height)
        word.frame = CGRect(x: iconSide.width, y: ((bounds.height - h) / 2).rounded(), width: max(0, bounds.width - iconSide.width), height: h)
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        guard isEnabled, bounds.contains(convert(e.locationInWindow, from: nil)) else { return }
        action()
    }
    override func accessibilityPerformPress() -> Bool { guard isEnabled else { return false }; action(); return true }
    private func tint() {
        image.contentTintColor = active ? NSTokens.sign : !isEnabled ? NSTokens.muted.withAlphaComponent(0.16)   /* = SwiftUI: disabled plain button × 0.35 */ : hover ? NSTokens.hi : NSTokens.muted
        word.textColor = image.contentTintColor
        layer?.backgroundColor = hover && isEnabled ? NSColor(Tokens.tint(0.06)).cgColor : NSColor.clear.cgColor
    }
}

/// The screen title (`titleStyle(14)`): Michroma, upper case, 1.2 tracking, white with the sign-colour glow.
@MainActor final class ShellTitleLabel: NSView {
    private let label = NSTextField(labelWithString: "")
    private let glow: NSShadow = {
        let sh = NSShadow()
        sh.shadowColor = NSTokens.sign.withAlphaComponent(0.55)
        sh.shadowBlurRadius = 8
        sh.shadowOffset = .zero
        return sh
    }()
    private(set) var natural = CGSize(width: 0, height: 20)
    var text = "" { didSet { apply() } }
    var quiet = false { didSet { if quiet != oldValue { apply() } } }
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 1
        label.cell?.truncatesLastVisibleLine = true
        label.shadow = glow
        addSubview(label)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }
    private func apply() {
        let font = NSFont(name: "Michroma", size: 14) ?? .systemFont(ofSize: 14)
        label.shadow = quiet ? nil : glow
        let color = quiet ? NSTokens.text : NSTokens.hi
        label.attributedStringValue = NSAttributedString(string: text.uppercased(), attributes: [.font: font, .kern: 1.2, .foregroundColor: color])
        natural = label.attributedStringValue.size()
        natural = CGSize(width: ceil(natural.width) + 2, height: ceil(natural.height))
    }
    override func layout() { super.layout(); label.frame = bounds.insetBy(dx: -2, dy: 0) }   // the label cell's 2 pt inset
}
