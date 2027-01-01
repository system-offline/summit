import AppKit
import QuartzCore
import SummitUI
import SwiftUI

// [aklower] AppKit pieces for Perform's lower half (FX strip, browser header): the Rail key (PerformDeckKey's look for
// plain / toggle keys), a rail that fuses keys (PerformDeckGroup), a menu key that opens a native NSMenu built at
// open, single-line labels and hairlines. Fixed sizes, computed arithmetically (cached text widths): nothing here
// measures views or reports an intrinsic size, so changing a value never lays out anything but the view itself.

@MainActor enum RailText {
    private static var widths: [String: CGFloat] = [:]
    /// Attributed text like SwiftUI's `Text(s).font(f).tracking(k)` (uppercased when `upper`).
    static func attr(_ s: String, _ font: NSFont, _ color: NSColor, tracking: CGFloat = 0, upper: Bool = false) -> NSAttributedString {
        NSAttributedString(string: upper ? s.uppercased() : s, attributes: [.font: font, .foregroundColor: color, .kern: tracking])
    }
    /// Width of the text, rounded up to a half point; cached per string + font + tracking.
    static func width(_ s: String, _ font: NSFont, tracking: CGFloat = 0, upper: Bool = false) -> CGFloat {
        let k = "\(s)|\(font.fontName)|\(font.pointSize)|\(tracking)|\(upper)"
        if let w = widths[k] { return w }
        if widths.count > 4096 { widths.removeAll() }
        // Without the trailing tracking after the last glyph (SwiftUI's `Text.tracking` box doesn't include it).
        let w = ((attr(s, font, .white, tracking: tracking, upper: upper).size().width - (s.isEmpty ? 0 : tracking)) * 2).rounded(.up) / 2
        widths[k] = w
        return w
    }
    /// SwiftUI's `Font.custom(family).weight(w)` on the bundled variable fonts sets the `wght` axis; an NSFont
    /// weight *trait* doesn't (it drew Exo 2 / Inter at another weight): set the axis the same way.
    static func variable(_ family: String, _ size: CGFloat, wght: CGFloat) -> NSFont {
        // [akplaylists] The shared helper: the wght axis set and the size on whole points, as SwiftUI renders it.
        let w: NSFont.Weight = wght < 350 ? .light : wght < 450 ? .regular : wght < 550 ? .medium : wght < 650 ? .semibold : .bold
        return Typo.nsFont(family, size, weight: w)
    }
    private static func wght(_ w: NSFont.Weight) -> CGFloat {
        switch w {
        case .semibold: return 600
        case .bold: return 700
        case .medium: return 500
        case .light: return 300
        default: return 400
        }
    }
    /// `Typo.label(size)` (Exo 2 semibold).
    static func label(_ size: CGFloat) -> NSFont { variable("Exo 2", size, wght: 600) }
    /// `Typo.label(size, .regular)`.
    static func labelRegular(_ size: CGFloat) -> NSFont { variable("Exo 2", size, wght: 400) }
    /// `Typo.body(size, weight)` (Inter).
    static func body(_ size: CGFloat, _ w: NSFont.Weight = .regular) -> NSFont { variable("Inter", size, wght: wght(w)) }
}

/// [aklower] Labels that take text attributes as given (a seam for later rendering tweaks).
class SmoothTextField: NSTextField {}

/// A one-line label with no intrinsic size (its text can change without laying out its superview).
final class RailLabel: SmoothTextField {
    convenience init() {
        self.init(labelWithString: "")
        lineBreakMode = .byTruncatingTail
        maximumNumberOfLines = 1
        cell?.truncatesLastVisibleLine = true
    }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    func set(_ a: NSAttributedString) { if attributedStringValue != a { attributedStringValue = a } }
}

/// A flipped, layer-backed container with no intrinsic size.
class RailBox: NSView {
    override init(frame: NSRect) { super.init(frame: frame); wantsLayer = true; layerContentsRedrawPolicy = .never }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    override func invalidateIntrinsicContentSize() {}
}

/// A 1 px hairline (SummitUI `Hairline`).
final class RailHairline: RailBox {
    init(color: NSColor = NSTokens.line) {
        super.init(frame: .zero)
        layer?.backgroundColor = color.cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// A Rail key (PerformDeckKey, plain / toggle roles): title and / or SF symbol, lit (tinted fill + LED edge with glow),
/// hover, press, refused (40 % and says why when clicked). Inside a `RailGroup` it draws a leading divider instead of
/// its own outline.
@MainActor
final class RailKey: RailBox {
    struct Face: Equatable {
        var title = ""
        var icon: String?
        var lit = false
        var badge: String?
        var color = NSTokens.sign
        var enabled = true
        var width: CGFloat?
        var height: CGFloat = 24
        var titleColor: NSColor?
        /// A plain value cell (the beat value): Inter mono digits at this size, no fill, divider or LED.
        var mono: CGFloat?
    }
    var face = Face() { didSet { if face != oldValue { restyle() } } }
    var action: () -> Void = {}
    var onRefuse: () -> Void = {}
    var help = "" { didSet { if help != oldValue { toolTip = help; setAccessibilityHelp(help) } } }
    var inRail = false { didSet { if inRail != oldValue { restyle() } } }

    private let bg = CALayer(), led = CALayer(), divider = CALayer(), border = CALayer()
    private let label = RailLabel()
    private let iconView = NSImageView()
    private let badgeView = NSImageView()
    private var hover = false { didSet { if hover != oldValue { restyle() } } }
    private var pressed = false { didSet { if pressed != oldValue { restyle() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        guard let root = layer else { return }
        for l in [bg, led, divider, border] { l.actions = ["position": NSNull(), "bounds": NSNull(), "hidden": NSNull()]; root.addSublayer(l) }
        bg.actions?["backgroundColor"] = NSNull()
        led.shadowOffset = .zero; led.shadowRadius = 3
        divider.backgroundColor = NSColor(PerformDeckInk.railDivider).cgColor
        border.borderColor = NSColor(PerformDeckInk.railBorder).cgColor
        border.borderWidth = 1
        border.cornerRadius = Tokens.radius
        root.masksToBounds = false
        label.alignment = .left
        for v in [iconView, badgeView] { v.imageScaling = .scaleNone; v.wantsLayer = true }
        addSubview(iconView); addSubview(label); addSubview(badgeView)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    // MARK: size (PerformDeckKey: padding 8, or 6 for one-letter titles / short keys; min width 28 / 22)

    private var iconPt: CGFloat { face.height < 22 ? 10 : 11 }
    private var font: NSFont { face.mono.map { LiveFont.mono($0) } ?? RailText.label(face.height < 22 ? 9.5 : 10) }
    private var kern: CGFloat { face.mono == nil ? 1 : 0 }
    private var contentWidth: CGFloat {
        var parts: [CGFloat] = []
        if let i = face.icon { parts.append(Self.symbolSize(i, iconPt, .semibold).width) }
        if !face.title.isEmpty { parts.append(RailText.width(face.title, font, tracking: kern) + kern) }   // SwiftUI keeps the last glyph's tracking inside a key
        if let b = face.badge { parts.append(Self.symbolSize(b, 8, .bold).width) }
        return parts.reduce(0, +) + CGFloat(max(parts.count - 1, 0)) * 4
    }
    /// The key's width (fixed `width`, else its content + padding).
    /// Narrower than a key's least, to make room for one more in a row that must not grow.
    var squeezed: CGFloat?
    var keyWidth: CGFloat {
        if let squeezed { return squeezed }
        if let w = face.width { return max(w, face.height < 24 ? 22 : 28) }
        let pad: CGFloat = face.height < 24 || face.title.count == 1 ? 6 : 8
        return max(contentWidth + 2 * pad, face.height < 24 ? 22 : 28)
    }

    private static var symbols: [String: NSImage] = [:]
    static func symbol(_ name: String, _ pt: CGFloat, _ w: NSFont.Weight) -> NSImage? {
        let k = "\(name)|\(pt)|\(w.rawValue)"
        if let i = symbols[k] { return i }
        let i = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: pt, weight: w))
        i?.isTemplate = true
        symbols[k] = i
        return i
    }
    static func symbolSize(_ name: String, _ pt: CGFloat, _ w: NSFont.Weight) -> CGSize { symbol(name, pt, w)?.size ?? .zero }

    // MARK: draw

    private var live: Bool { face.enabled && hover }

    private func restyle() {
        let f = face
        let fg: NSColor = f.titleColor ?? (f.lit || live ? NSTokens.hi : NSTokens.tube.withAlphaComponent(0.85))
        label.set(RailText.attr(f.title, font, fg, tracking: kern))
        label.isHidden = f.title.isEmpty
        if let i = f.icon { iconView.image = Self.symbol(i, iconPt, .semibold); iconView.contentTintColor = fg }
        iconView.isHidden = f.icon == nil
        if let b = f.badge { badgeView.image = Self.symbol(b, 8, .bold); badgeView.contentTintColor = fg }
        badgeView.isHidden = f.badge == nil
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let bare = f.mono != nil
        bg.backgroundColor = bare ? NSColor.clear.cgColor : (pressed ? f.color.withAlphaComponent(0.34) : f.lit ? f.color.withAlphaComponent(0.18)
                              : live ? NSColor(Tokens.tint(0.06)) : .clear).cgColor
        led.isHidden = !f.lit
        led.backgroundColor = f.color.cgColor
        led.shadowColor = f.color.cgColor
        led.shadowOpacity = f.lit ? 1 : 0
        divider.isHidden = !inRail || bare
        border.isHidden = inRail || bare
        bg.cornerRadius = inRail ? 0 : Tokens.radius
        layer?.opacity = f.enabled ? 1 : 0.4
        CATransaction.commit()
        setAccessibilityLabel(f.title.isEmpty ? help : f.title)
        setAccessibilityValue(f.lit ? "on" : nil)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let b = bounds
        CATransaction.begin(); CATransaction.setDisableActions(true)
        bg.frame = b; border.frame = b
        led.frame = CGRect(x: 0, y: 0, width: b.width, height: 2)
        divider.frame = CGRect(x: 0, y: 0, width: 1, height: b.height)
        CATransaction.commit()
        // Content centred (SwiftUI: HStack(spacing 4) centred in the key's frame).
        var x = ((b.width - contentWidth) / 2).rounded()
        if let i = face.icon {
            let s = Self.symbolSize(i, iconPt, .semibold)
            iconView.frame = CGRect(x: x, y: ((b.height - s.height) / 2).rounded(), width: s.width, height: s.height)
            x += s.width + 4
        }
        if !face.title.isEmpty {
            let w = RailText.width(face.title, font, tracking: kern)
            let h = ceil(font.ascender - font.descender + font.leading)
            // An NSTextField label insets its text 2 pt: widen it by that so the glyphs land where SwiftUI's Text does.
            label.frame = CGRect(x: x - 2, y: ((b.height - h) / 2).rounded(), width: w + 4 + kern + 1, height: h)
            x += w + 4
        }
        if let bd = face.badge {
            let s = Self.symbolSize(bd, 8, .bold)
            badgeView.frame = CGRect(x: x, y: ((b.height - s.height) / 2).rounded(), width: s.width, height: s.height)
        }
    }

    // MARK: input

    /// Musical controls fire on mouseDown (ADR-0002); UI toggles keep mouseUp drag-off cancel.
    var onPress = false
    private var wasPressed = false

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        if onPress, e.timestamp > 0, ProcessInfo.processInfo.systemUptime - e.timestamp > 0.15 { return } // ADR-0003
        pressed = true
        wasPressed = true
        if onPress { fire() }
    }
    override func mouseDragged(with e: NSEvent) {
        if !onPress { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) }
    }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        let down = wasPressed
        wasPressed = false
        pressed = false
        if down, inside, !onPress { fire() }
    }
    private func fire() { if face.enabled { action() } else { onRefuse() } }
    override func accessibilityPerformPress() -> Bool { fire(); return true }

    private var tracking: NSTrackingArea?
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = tracking { removeTrackingArea(t) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// Keys fused into one outlined rail (PerformDeckGroup): no spacing, clipped to the rail's rounded outline.
@MainActor
final class RailGroup: RailBox {
    private(set) var keys: [RailKey] = []
    private let outline = CALayer()
    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.cornerRadius = Tokens.radius
        layer?.masksToBounds = true
        outline.borderColor = NSColor(PerformDeckInk.railBorder).cgColor
        outline.borderWidth = 1
        outline.cornerRadius = Tokens.radius
        outline.zPosition = 10
        outline.actions = ["position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(outline)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Exactly `n` keys (reused).
    func setCount(_ n: Int) {
        while keys.count < n {
            if let k = spare.popLast() { k.isHidden = false; keys.append(k); continue }
            let k = RailKey(); k.inRail = true; addSubview(k); keys.append(k)
        }
        while keys.count > n { let k = keys.removeLast(); k.isHidden = true; spare.append(k) }
    }
    /// [r32] Keys not shown now (decks C and D's), kept for the switch back.
    private var spare: [RailKey] = []
    var groupWidth: CGFloat { keys.reduce(0) { $0 + ($1.isHidden ? 0 : $1.keyWidth) } }
    var groupHeight: CGFloat { keys.map(\.face.height).max() ?? 24 }

    override func layout() {
        super.layout()
        var x: CGFloat = 0
        for k in keys where !k.isHidden {
            let r = CGRect(x: x, y: 0, width: k.keyWidth, height: bounds.height)
            if k.frame != r { k.frame = r }
            x += r.width
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        outline.frame = bounds
        CATransaction.commit()
    }
}

/// A borderless pull-down (SwiftUI `Menu` with `.menuStyle(.borderlessButton)` + visible indicator): a label and a
/// chevron; a click opens a native NSMenu built at open (`build`), positioned on the checked item like a pop-up.
@MainActor
final class RailPullDownKey: RailBox, NSMenuDelegate {
    var build: (NSMenu) -> Void = { _ in }
    var title: NSAttributedString = NSAttributedString() { didSet { if title != oldValue { label.set(title); setAccessibilityValue(title.string); needsLayout = true } } }
    var enabled = true { didSet { if enabled != oldValue { layer?.opacity = enabled ? 1 : 0.4 } } }
    var help = "" { didSet { if help != oldValue { toolTip = help; setAccessibilityHelp(help); setAccessibilityLabel(help) } } }
    var indicator = true { didSet { chevron.isHidden = !indicator } }
    /// Tests: time from the click to the menu being on screen (ms), last open.
    static var lastOpenMs: Double = 0
    static var onOpen: ((NSMenu) -> Void)?
    private var clickAt: CFTimeInterval = 0

    private let label = RailLabel()
    private let chevron = NSImageView()
    private let popMenu = NSMenu()

    override init(frame: NSRect) {
        super.init(frame: frame)
        label.lineBreakMode = .byTruncatingTail
        chevron.image = RailKey.symbol("chevron.down", 8, .semibold)
        chevron.contentTintColor = NSTokens.sign   // the borderless Menu's indicator: accent blue
        addSubview(label); addSubview(chevron)
        popMenu.delegate = self
        popMenu.autoenablesItems = false
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// The menu as it would open now (filled when asked: tests, accessibility, a right-click), like a pop-up button's.
    override var menu: NSMenu? {
        get { guard enabled else { return nil }; popMenu.removeAllItems(); build(popMenu); return popMenu }
        set {}
    }

    override func layout() {
        super.layout()
        let cw: CGFloat = indicator ? 13 : 0
        let font = title.length > 0 ? (title.attribute(.font, at: 0, effectiveRange: nil) as? NSFont) : nil
        let h = font.map { ceil($0.ascender - $0.descender + $0.leading) } ?? 14
        label.frame = CGRect(x: -2, y: ((bounds.height - h) / 2).rounded(), width: max(bounds.width - cw + 2, 0), height: h)
        let s = chevron.image?.size ?? .zero
        chevron.frame = CGRect(x: bounds.width - s.width - 5, y: ((bounds.height - s.height) / 2).rounded(), width: s.width, height: s.height)
    }

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }

    func open() {
        guard enabled else { return }
        clickAt = CACurrentMediaTime()
        popMenu.removeAllItems()
        build(popMenu)
        let checked = popMenu.items.first { $0.state == .on }
        // Like a pop-up button: the checked item over the label (else the menu drops below it).
        let at = checked != nil ? NSPoint(x: -14, y: bounds.height - 3) : NSPoint(x: -2, y: bounds.height + 2)
        popMenu.popUp(positioning: checked, at: at, in: self)
    }

    nonisolated func menuDidClose(_ menu: NSMenu) {}
    nonisolated func menuWillOpen(_ menu: NSMenu) {
        MainActor.assumeIsolated {
            Self.lastOpenMs = (CACurrentMediaTime() - clickAt) * 1000
            Self.onOpen?(menu)
        }
    }
}

/// A menu item that runs a closure.
final class RailMenuItem: NSMenuItem {
    private var run: () -> Void = {}
    convenience init(_ title: String, checked: Bool = false, enabled: Bool = true, _ run: @escaping () -> Void) {
        self.init(title: title, action: #selector(fire), keyEquivalent: "")
        self.target = self
        self.run = run
        self.state = checked ? .on : .off
        self.isEnabled = enabled
    }
    @objc private func fire() { run() }
}

/// [aklower] Runs `block` on the main run loop in every common mode (menu tracking, live resize, a nested run loop
/// spun from inside a main-queue job), unlike `DispatchQueue.main.async`, which waits for the main queue to drain.
/// Thread-safe; wakes the main run loop.
nonisolated(unsafe) let onMainLoopDiag = ProcessInfo.processInfo.environment["AKLOWER_DIAG"] != nil
func onMainLoop(_ file: StaticString = #fileID, _ line: UInt = #line, _ block: @escaping @MainActor () -> Void) {
    let main = CFRunLoopGetMain()
    if onMainLoopDiag {   // AKLOWER_DIAG: blocks over 1 ms, with where they were queued
        CFRunLoopPerformBlock(main, CFRunLoopMode.commonModes.rawValue) {
            let t0 = CACurrentMediaTime()
            MainActor.assumeIsolated(block)
            let ms = (CACurrentMediaTime() - t0) * 1000
            if ms > 1 { print(String(format: "[aklower] onMainLoop %@:%d %.2f ms", "\(file)", line, ms)) }
        }
        CFRunLoopWakeUp(main)
        return
    }
    if Prewarm.traceLaunch {   // [warmups] SUMMIT_LAUNCH_LOG: launch blocks over 1 ms go into Prewarm's log
        CFRunLoopPerformBlock(main, CFRunLoopMode.commonModes.rawValue) {
            MainActor.assumeIsolated { Prewarm.timed("main loop \(file):\(line)") { block() } }
        }
        CFRunLoopWakeUp(main)
        return
    }
    CFRunLoopPerformBlock(main, CFRunLoopMode.commonModes.rawValue) { MainActor.assumeIsolated(block) }
    CFRunLoopWakeUp(main)
}

/// [aklower] The right-clicked row's ring (what NSTableView draws for a contextual menu), drawn as a layer on that
/// row view only: NSTableView's own `menu(for:)` re-displays the whole table for it. Gone when the menu closes.
@MainActor enum ContextRing {
    private static weak var shown: CALayer?
    /// Tests: the ring on screen.
    static var shownLayer: CALayer? { shown }
    private static var token: NSObjectProtocol?
    private static var ended: (() -> Void)?
    /// Tests / screenshots: a view instead of a bare layer (`cacheDisplay` draws views, not added layers).
    nonisolated(unsafe) static var asView = false
    static func show(_ table: NSTableView, row: Int, menu: NSMenu?, ended e: (() -> Void)? = nil) {
        hide()
        ended = e
        guard row >= 0, row < table.numberOfRows else { return }
        // AppKit's ring: 2 pt, 1 pt past the row's top and bottom, square, the selected-content blue (checked
        // pixel for pixel against AppKit's in PerformLowerTests.contextRingShots). A layer over the scroll view: no
        // view is added (a subview re-tiles a table, and under a SwiftUI host it lays the window out).
        let host: NSView = table.enclosingScrollView ?? table
        let r = host.convert(table.rect(ofRow: row).insetBy(dx: 0, dy: -1), from: table)
        var c = NSColor.selectedContentBackgroundColor.cgColor
        table.effectiveAppearance.performAsCurrentDrawingAppearance { c = NSColor.selectedContentBackgroundColor.cgColor }
        if asView {
            let v = NSView(frame: r); v.wantsLayer = true
            v.layer?.borderWidth = 2; v.layer?.cornerRadius = 1; v.layer?.borderColor = c
            host.addSubview(v); shown = v.layer
        } else if let hl = host.layer {
            let l = CALayer()
            l.actions = ["bounds": NSNull(), "position": NSNull(), "hidden": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
            // Layer coordinates: a flipped host's layer is flipped too (geometryFlipped); otherwise convert.
            l.frame = host.isFlipped ? r : CGRect(x: r.minX, y: host.bounds.height - r.maxY, width: r.width, height: r.height)
            l.borderWidth = 2; l.cornerRadius = 1; l.borderColor = c
            l.zPosition = 1000
            hl.addSublayer(l); shown = l
        }
        guard let menu else { return }
        token = NotificationCenter.default.addObserver(forName: NSMenu.didEndTrackingNotification, object: menu, queue: nil) { _ in
            onMainLoop { hide() }
        }
    }
    static func hide() {
        if let t = token { NotificationCenter.default.removeObserver(t); token = nil }
        if let l = shown {
            if let v = l.delegate as? NSView { v.removeFromSuperview() } else { l.removeFromSuperlayer() }
        }
        shown = nil
        let e = ended; ended = nil; e?()
    }
}
