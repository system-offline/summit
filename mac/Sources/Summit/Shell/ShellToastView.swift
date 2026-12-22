import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [akshell] The toast (`ToastCenter`) in AppKit: one layer-backed panel, bottom-centre of the content, laid out by
/// frame once per toast; Core Animation slides it up and fades it in / out (no SwiftUI update, no window layout).
/// SwiftUI's ToastOverlay cost a Perform frame 36.7 ms (render + transition). Same look: solid menu surface, hairline
/// edge (red for errors), a 1 pt sign / danger line on top, the shadow; icon, up to 3 lines of text, the action
/// (Undo) as a compact flat button, × to dismiss. Clicks outside the panel go through to the content.
/// `active`: shown in this window (the toast follows the window in use).
@MainActor final class ShellToastView: NSView {
    private let center: ToastCenter
    private let active: () -> Bool
    private var panel: ToastPanel?
    /// The panel showing the current toast (UI QA).
    var shownPanel: NSView? { panel }
    private var shownID: UUID?
    private var loop: ShellObservation?

    init(center: ToastCenter, active: @escaping () -> Bool) {
        self.center = center
        self.active = active
        super.init(frame: .zero)
        wantsLayer = true
        isHidden = true
        loop = ShellObservation(read: { [center] in _ = center.current; _ = ShellWindows.shared?.activeID },
                                apply: { [weak self] in self?.update() })
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// The first toast must not pay for the text system's and the symbols' first use (measured: one 4.3 ms show):
    /// lay out a throwaway panel once, soon after the window appears.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, spares.isEmpty else { return }
        // [trims] Every toast host makes its spares; the text system's warm-up below is once per process.
        let warm = !Self.warmed
        Self.warmed = true
        let texts = warm ? [(L("toast.warm", en: "Liked “A track” and 3 more"), true), ("Couldn't reach it. Nothing was changed.", false)] : []
        // [warmups] One Prewarm idle step per throwaway panel and one for the spares (together 6 ms in one block at
        // launch before); without the scheduler (UI QA), one block 0.8 s after the window, as before.
        guard Prewarm.enabled else {
            ShellRunLoop.after(0.8) { [weak self] in
                guard let self else { return }
                if self.panel == nil { for t in texts { self.warmPanel(t.0, t.1) } }
                self.topUpSpares()
            }
            return
        }
        // [margins] Made and laid out in one step, drawn in the next (together 2.5-3.4 ms).
        for t in texts {
            var made: ToastPanel?
            Prewarm.idle("toast warm panel") { [weak self] in if let self, self.panel == nil { made = self.makeWarmPanel(t.0, t.1) }; return false }
            Prewarm.idle("toast warm draw") { if let p = made { _ = p.bitmapImageRepForCachingDisplay(in: p.bounds).map { p.cacheDisplay(in: p.bounds, to: $0) } }; made = nil; return false }
        }
        Prewarm.idle("toast spares") { [weak self] in self?.topUpSpares(); return false }
    }
    private func warmPanel(_ message: String, _ undo: Bool) {
        let p = makeWarmPanel(message, undo)
        _ = p.bitmapImageRepForCachingDisplay(in: p.bounds).map { p.cacheDisplay(in: p.bounds, to: $0) }
    }
    private func makeWarmPanel(_ message: String, _ undo: Bool) -> ToastPanel {
        let p = ToastPanel(message: message, isError: !undo, action: undo ? "Undo" : nil, shortcut: "⌘Z", center: center)
        p.frame.size = p.fit(maxWidth: 560)
        p.layoutSubtreeIfNeeded()
        return p
    }
    private static var warmed = false

    /// [trims] Panels made ahead, in this view and hidden: a toast takes one, sets its text and shows it (no view made
    /// or added to the window while the toast appears: that pass was 5-9 ms on a cold CPU), and a panel that has left
    /// comes back here. Two: one leaving while the next enters.
    private var spares: [ToastPanel] = []
    private static let spareCount = 2
    private func topUpSpares() {
        guard window != nil else { return }
        while spares.count < Self.spareCount {
            let p = ToastPanel(message: "", isError: false, action: "Undo", shortcut: "⌘Z", center: center)
            p.isHidden = true
            addSubview(p)
            spares.append(p)
        }
    }
    private func recycle(_ p: ToastPanel) {
        guard spares.count < Self.spareCount, p.superview === self else { p.removeFromSuperview(); return }
        p.isHidden = true
        p.leaving = false
        if let l = p.layer {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            l.removeAllAnimations(); l.transform = CATransform3DIdentity; l.opacity = 1
            CATransaction.commit()
        }
        spares.append(p)
    }

    /// Only the panel takes clicks.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let panel, !isHidden else { return nil }
        let p = convert(point, from: superview)
        return panel.frame.contains(p) ? panel.hitTest(convert(p, to: panel.superview)) ?? panel : nil
    }

    private func update() {
        let t = active() ? center.current : nil
        guard t?.id != shownID else { return }
        shownID = t?.id
        if let old = panel { leave(old) }
        panel = nil
        guard let t else { return }
        isHidden = false
        let p: ToastPanel
        if let s = spares.popLast() {
            s.set(message: t.message, isError: t.isError, action: t.actionTitle, shortcut: t.shortcut)
            s.isHidden = false
            p = s
        } else {
            p = ToastPanel(toast: t, center: center)
            addSubview(p)
        }
        panel = p
        place(p)
        enter(p)
        ShellRunLoop.after(0.4) { [weak self] in self?.topUpSpares() }   // idle, after the toast is in
    }

    override func layout() {
        super.layout()
        if let panel { place(panel) }
    }

    private func place(_ p: ToastPanel) {
        let s = p.fit(maxWidth: min(560, bounds.width - 2 * Tokens.s4))
        let r = CGRect(x: ((bounds.width - s.width) / 2).rounded(), y: bounds.height - Tokens.s4 - s.height, width: s.width, height: s.height)
        if p.frame != r { p.frame = r }
    }

    // SwiftUI's `.move(edge: .bottom).combined(with: .opacity)` with Tokens.smooth (spring, response 0.28, damping 0.9).
    private func spring(_ key: String, from: Any, to: Any) -> CASpringAnimation {
        let a = CASpringAnimation(keyPath: key)
        a.fromValue = from; a.toValue = to
        a.mass = 1; a.stiffness = pow(2 * .pi / 0.28, 2); a.damping = 4 * .pi * 0.9 / 0.28
        a.duration = a.settlingDuration
        return a
    }
    /// How far the panel travels: from below the content's bottom edge (the move transition's offset).
    private func travel(_ p: NSView) -> CGFloat { bounds.height - p.frame.minY }

    private func enter(_ p: ToastPanel) {
        guard let l = p.layer else { return }
        let dy = travel(p)
        l.add(spring("transform.translation.y", from: dy, to: 0), forKey: "enter.move")
        l.add(spring("opacity", from: 0, to: 1), forKey: "enter.fade")
    }

    private func leave(_ p: ToastPanel) {
        guard let l = p.layer else { p.removeFromSuperview(); return }
        p.leaving = true
        let dy = travel(p)
        let move = spring("transform.translation.y", from: 0, to: dy), fade = spring("opacity", from: 1, to: 0)
        l.transform = CATransform3DMakeTranslation(0, dy, 0)
        l.opacity = 0
        l.add(move, forKey: "leave.move")
        l.add(fade, forKey: "leave.fade")
        // A run-loop timer, not a CATransaction completion (that one waits on the render server).
        ShellRunLoop.after(max(move.duration, fade.duration)) { [weak self, weak p] in
            guard let p else { return }
            guard let self else { p.removeFromSuperview(); return }
            self.recycle(p)
            if self.panel == nil { self.isHidden = true }
        }
    }
}

/// The toast itself. Text and symbols are set once; `fit` measures it for a width.
@MainActor private final class ToastPanel: NSView {
    var leaving = false
    private let icon = NSImageView()
    private let text = NSTextField(wrappingLabelWithString: "")
    private var action: ToastFlatButton?
    private let center: ToastCenter
    private let close = ShellIconButton(symbol: "xmark", size: 9)
    private let topLine = CALayer()
    private let padH = Tokens.s4, padV: CGFloat = 10, gap = Tokens.s3

    convenience init(toast t: ToastCenter.Toast, center: ToastCenter) {
        self.init(message: t.message, isError: t.isError, action: t.actionTitle, shortcut: t.shortcut, center: center)
    }

    init(message: String, isError: Bool, action title: String?, shortcut: String?, center: ToastCenter) {
        self.center = center
        super.init(frame: .zero)
        wantsLayer = true
        let l = layer!
        l.backgroundColor = NSColor(Tokens.menuBg).cgColor
        l.borderWidth = 1
        l.shadowColor = NSColor.black.cgColor
        l.shadowOpacity = 0.5
        l.shadowRadius = 16 / 2   // SwiftUI's shadow radius is the blur's diameter-ish: half as a CALayer radius
        l.shadowOffset = CGSize(width: 0, height: -6)   // 6 pt down
        l.masksToBounds = false
        l.addSublayer(topLine)
        icon.imageScaling = .scaleNone
        text.font = Typo.nsBody(12.5)
        text.textColor = NSTokens.text
        text.maximumNumberOfLines = 3
        text.lineBreakMode = .byWordWrapping
        text.cell?.truncatesLastVisibleLine = true
        text.isSelectable = false
        close.action = { center.dismiss() }
        close.help = "Dismiss  (Esc)"
        [icon, text].forEach(addSubview)
        addSubview(close)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        set(message: message, isError: isError, action: title, shortcut: shortcut)
    }

    /// What the panel shows (a spare panel is set again for each toast it shows).
    private var shownKind: (isError: Bool, action: String?, shortcut: String?)?
    func set(message: String, isError: Bool, action title: String?, shortcut: String?) {
        if text.stringValue != message { text.stringValue = message; laid = nil }
        setAccessibilityLabel(message)
        if let k = shownKind, k.isError == isError, k.action == title, k.shortcut == shortcut { return }
        let first = shownKind == nil
        CATransaction.begin(); CATransaction.setDisableActions(true)   // the top line is a plain layer: no fade between kinds
        defer { CATransaction.commit() }
        if first || shownKind?.isError != isError {
            let l = layer!
            l.borderColor = (isError ? NSColor(Tokens.danger.opacity(0.5)) : NSTokens.line).cgColor
            topLine.backgroundColor = (isError ? NSColor(Tokens.danger) : NSTokens.sign).cgColor
            icon.image = NSImage(systemSymbolName: isError ? "exclamationmark.triangle.fill" : "checkmark", accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 11, weight: .bold))
            icon.contentTintColor = isError ? NSColor(Tokens.danger) : NSColor(Tokens.green)
        }
        if first || shownKind?.action != title || shownKind?.shortcut != shortcut {
            action?.removeFromSuperview()
            action = title.map { [center] in ToastFlatButton(title: $0, tip: $0 + (shortcut.map { "  (\($0))" } ?? "")) { center.runAction() } }
            if let action { addSubview(action, positioned: .below, relativeTo: close) }
            laid = nil
        }
        shownKind = (isError, title, shortcut)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { leaving ? nil : super.hitTest(point) ?? (frame.contains(point) ? self : nil) }
    override func mouseDown(with e: NSEvent) {}   // the panel's own surface takes the click (nothing under it gets it)

    private var iconSize: CGSize { CGSize(width: 14, height: 14) }
    private var closeSize: CGSize { CGSize(width: 13, height: 13) }

    /// The panel's size for a maximum width (HStack: icon, text, action, ×; 12 pt apart; 16 / 10 pt padding).
    func fit(maxWidth: CGFloat) -> CGSize {
        let fixed = iconSize.width + gap + (action.map { $0.fit.width + gap } ?? 0) + closeSize.width + gap + 2 * padH
        let room = max(40, maxWidth - fixed)
        let natural = text.cell!.cellSize(forBounds: CGRect(x: 0, y: 0, width: CGFloat.greatestFiniteMagnitude, height: 1000)).width
        let tw = ceil(min(room, natural))
        let th = ceil(text.cell!.cellSize(forBounds: CGRect(x: 0, y: 0, width: tw, height: 1000)).height)
        let rowH = max(th, iconSize.height, action?.fit.height ?? 0, closeSize.height)
        lay(tw: tw, th: th, rowH: rowH)
        return CGSize(width: fixed + tw, height: rowH + 2 * padV)
    }

    private var laid: (CGFloat, CGFloat, CGFloat)?
    private func lay(tw: CGFloat, th: CGFloat, rowH: CGFloat) {
        guard laid.map({ $0 != (tw, th, rowH) }) ?? true else { return }
        laid = (tw, th, rowH)
        var x = padH
        func mid(_ h: CGFloat) -> CGFloat { (padV + (rowH - h) / 2).rounded() }
        icon.frame = CGRect(x: x, y: mid(iconSize.height), width: iconSize.width, height: iconSize.height); x += iconSize.width + gap
        text.frame = CGRect(x: x, y: mid(th), width: tw, height: th); x += tw + gap
        if let action { let s = action.fit; action.frame = CGRect(x: x, y: mid(s.height), width: s.width, height: s.height); x += s.width + gap }
        close.frame = CGRect(x: x - 2, y: mid(closeSize.height + 4), width: closeSize.width + 4, height: closeSize.height + 4)
    }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        topLine.frame = CGRect(x: 0, y: 0, width: bounds.width, height: 1)
        layer?.shadowPath = CGPath(rect: bounds, transform: nil)
        CATransaction.commit()
    }
}

/// `FlatButton(title, compact: true)` (outline kind) in AppKit: Exo 2 10 pt upper case, 1.0 tracking, 8 pt padding,
/// 22 pt tall, a thin tube outline, tinted on hover.
@MainActor private final class ToastFlatButton: NSView {
    private let label = NSTextField(labelWithString: "")
    private let run: () -> Void
    private var hover = false { didSet { tint() } }
    private var pressed = false { didSet { tint() } }
    private var tracking: NSTrackingArea?
    let fit: CGSize
    private let labelWidth: CGFloat

    init(title: String, tip: String, run: @escaping () -> Void) {
        self.run = run
        let s = NSAttributedString(string: title.uppercased(), attributes: [.font: Typo.nsLabel(10), .kern: 1.0])
        label.attributedStringValue = s
        label.lineBreakMode = .byClipping
        let tw = ceil(s.size().width) + 2   // the attributed width (kerning included); the field's own inset on top
        fit = CGSize(width: tw + 16, height: 22)
        labelWidth = tw
        super.init(frame: CGRect(origin: .zero, size: fit))
        wantsLayer = true
        layer?.cornerRadius = Tokens.radius
        layer?.borderWidth = 1
        addSubview(label)
        toolTip = tip
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(title)
        tint()
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override func layout() {
        super.layout()
        let h = label.intrinsicContentSize.height
        label.frame = CGRect(x: ((bounds.width - labelWidth) / 2).rounded(), y: ((bounds.height - h) / 2).rounded(), width: labelWidth + 4, height: h)
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(t); tracking = t
    }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
    override func mouseDown(with e: NSEvent) { pressed = true }
    override func mouseUp(with e: NSEvent) {
        pressed = false
        if bounds.contains(convert(e.locationInWindow, from: nil)) { run() }
    }
    override func accessibilityPerformPress() -> Bool { run(); return true }
    private func tint() {
        label.textColor = hover ? NSTokens.hi : NSTokens.tube
        layer?.backgroundColor = (pressed ? NSTokens.tube.withAlphaComponent(0.16) : hover ? NSTokens.tube.withAlphaComponent(0.1) : .clear).cgColor
        layer?.borderColor = NSTokens.tube.withAlphaComponent(hover ? 0.6 : 0.32).cgColor
    }
}
