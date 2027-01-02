import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitObjC
import SummitUI
import SwiftUI

// [aklight2] Lighting's control bar in AppKit (no SwiftUI): level, status, Stage | Videos, colour set + theme chips,
// output (top row); blackout, build, house, freeze, set clock, live scheme, master, follow, role chips, hold,
// autoloop / ⋯ (second row). Same look and behaviour as the SwiftUI `LightControlBar` it replaces. One fixed
// arrangement per width class (`LightControlBar.fit`): no ViewThatFits, nothing measured by SwiftUI. Each group has
// its own observation scope and reports its width to the bar, which places the groups by frames. Menus are native,
// built when they open. The master slider and its percentage are drawn by the frame loop; the build button's
// countdown too (only while a build runs); the live pads poll the engine twice a second while shown and on.

// MARK: - kit

extension PKView {
    /// Places a native control as SwiftUI places a representable: `r` is its alignment rect (an NSSlider's or a
    /// pop-up button's frame is a little larger than the box it is laid out in).
    func placeAligned(_ v: NSView, _ r: CGRect) { place(v, v.frame(forAlignmentRect: r)) }
}

extension PKLabel {
    /// The width SwiftUI gives `Text(…).tracking(k)`: the glyphs plus the tracking after the last one.
    var trackedWidth: CGFloat { ideal.width + (text.isEmpty ? 0 : kern) }
    /// `place(in:)` at the tracked width, centred on `midY`, from `x`.
    func place(x: CGFloat, midY: CGFloat) {
        let t = ideal
        place(in: CGRect(x: x, y: midY - t.height / 2, width: trackedWidth, height: t.height))
    }
}

/// SummitUI `Segmented` (compact) as SwiftUI lays it out: each option its text (with the tracking after the last
/// glyph) + 8 pt padding, a 1 px hairline between two unselected options, the selected one tinted with a sign-blue edge.
@MainActor final class LSegmented: PKView {
    var options: [String] { didSet { if options != oldValue { needsDisplay = true } } }
    var selected = 0 { didSet { if selected != oldValue { needsDisplay = true; setAccessibilityValue(options.indices.contains(selected) ? options[selected] : "") } } }
    var onPick: (Int) -> Void = { _ in }
    private let font = PKFont.label(10)

    init(_ options: [String]) {
        self.options = options
        super.init(frame: .zero)
        keepsContents = true
        layer?.cornerRadius = Tokens.radius
        layer?.masksToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Room after the last glyph (SwiftUI's trailing tracking; 0 matches the Follow switch in the SwiftUI shots).
    var trailing: CGFloat = 1.2 { didSet { if trailing != oldValue { needsDisplay = true } } }
    /// Horizontal padding per side inside each segment cell.
    var hPad: CGFloat = 8 { didSet { if hPad != oldValue { needsDisplay = true } } }
    private func w(_ k: Int) -> CGFloat { PKFont.width(options[k].uppercased(), font, kern: 1.2) + trailing + hPad * 2 }
    private func line(after k: Int) -> Bool { k < options.count - 1 && k + 1 != selected && k != selected }
    /// Cells (x, width) in order.
    var cells: [(CGFloat, CGFloat)] {
        let px = PKHairline.px(self)
        var x: CGFloat = 0
        var out: [(CGFloat, CGFloat)] = []
        for k in options.indices {
            out.append((x, w(k))); x += w(k)
            if line(after: k) { x += px }
        }
        return out
    }
    var idealWidth: CGFloat { cells.last.map { $0.0 + $0.1 } ?? 0 }

    override func draw(_ r: NSRect) {
        let px = PKHairline.px(self)
        for (k, (x, cw)) in cells.enumerated() {
            let cell = CGRect(x: x, y: 0, width: cw, height: bounds.height)
            let on = k == selected
            if on {
                PKColor.sign.withAlphaComponent(0.24).setFill(); cell.fill()
                PKColor.sign.setStroke()
                let b = NSBezierPath(rect: cell.insetBy(dx: 0.5, dy: 0.5)); b.lineWidth = 1; b.stroke()
            }
            PKDraw.text(options[k].uppercased(), font, color: on ? PKColor.hi : PKColor.muted, kern: 1.2, x: cell.minX + hPad, midY: cell.midY)
            if line(after: k) { PKColor.line.setFill(); CGRect(x: cell.maxX, y: (bounds.height - 12) / 2, width: px, height: 12).fill() }
        }
        PKColor.line.setStroke()
        let b = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5)
        b.lineWidth = 1; b.stroke()
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard bounds.contains(p) else { return }
        for (k, (x, cw)) in cells.enumerated() where p.x < x + cw {
            if k != selected { selected = k; onPick(k) }
            return
        }
    }
    override func accessibilityPerformIncrement() -> Bool { pick(selected + 1) }
    override func accessibilityPerformDecrement() -> Bool { pick(selected - 1) }
    private func pick(_ k: Int) -> Bool {
        let k = min(max(k, 0), options.count - 1)
        if k != selected { selected = k; onPick(k) }
        return true
    }
}

/// SummitUI `FlatButtonStyle` (compact) in AppKit: uppercase Exo 2 10 pt, tracking 1, 8 pt padding, 22 pt high,
/// outline / danger kinds, `active`, hover and press.
@MainActor final class LFlatButton: PKView {
    enum Kind { case outline, danger }
    struct Face: Equatable {
        var title = ""
        var icon: String?
        var kind = Kind.outline
        var active = false
        var enabled = true
    }
    var face = Face() { didSet { if face != oldValue { needsDisplay = true; alphaValue = face.enabled ? 1 : 0.4; setAccessibilityLabel(a11y ?? face.title) } } }
    var action: () -> Void = {}
    var a11y: String? { didSet { setAccessibilityLabel(a11y ?? face.title) } }
    var help: String? { didSet { if help != oldValue { toolTip = help; setAccessibilityHelp(help) } } }
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }
    static var font: NSFont { PKFont.label(10) }   // [aklight3] not frozen at first use: a fallback taken before the fonts were registered stayed (UI QA widths 19 pt wide)
    /// SwiftUI `Label`'s icon-to-title gap at this size (measured against the SwiftUI button).
    static var labelGap: CGFloat = 7.5

    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    static func iconSize(_ name: String) -> CGSize { PKFont.symbol(name, 10, .regular)?.size ?? CGSize(width: 12, height: 12) }
    static func width(_ f: Face) -> CGFloat {
        var w: CGFloat = 0
        if let i = f.icon { w += iconSize(i).width }
        if !f.title.isEmpty { w += (f.icon != nil ? labelGap : 0) + PKFont.width(f.title.uppercased(), font, kern: 1) + 1 }
        return ceil(w) + 16
    }
    /// [aklight] Added to `idealWidth` (the stage strip's Plan button measured 1.5 pt narrower than the bar's).
    var widthAdjust: CGFloat = 0
    /// [aklight] More room between the icon and the title (the stage strip's Plan, measured against SwiftUI).
    var gapAdjust: CGFloat = 0
    var idealWidth: CGFloat { Self.width(face) + widthAdjust }

    override func draw(_ r: NSRect) {
        let f = face
        let b = bounds
        let fg: NSColor
        let fill: NSColor?
        let border: NSColor
        switch f.kind {
        case .danger:
            fg = PKColor.danger
            fill = hover || pressed ? PKColor.danger.withAlphaComponent(0.2) : nil
            border = PKColor.danger.withAlphaComponent(0.6)
        case .outline:
            fg = f.active || hover ? PKColor.hi : PKColor.tube
            fill = f.active ? PKColor.sign.withAlphaComponent(pressed ? 0.34 : 0.24) : pressed ? PKColor.tube.withAlphaComponent(0.16) : hover ? PKColor.tube.withAlphaComponent(0.1) : nil
            border = f.active ? PKColor.sign : PKColor.tube.withAlphaComponent(hover ? 0.6 : 0.32)
        }
        if let fill { fill.setFill(); NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius).fill() }
        border.setStroke()
        let o = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5); o.lineWidth = 1; o.stroke()
        var x = (b.width - (Self.width(f) - 16)) / 2
        if let i = f.icon {
            let s = Self.iconSize(i)
            PKDraw.symbol(i, 10, .regular, color: fg, center: CGPoint(x: x + s.width / 2, y: b.midY))
            x += s.width + Self.labelGap + gapAdjust
        }
        if !f.title.isEmpty { PKDraw.text(f.title.uppercased(), Self.font, color: fg, kern: 1, x: x, midY: b.midY) }
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { if face.enabled { pressed = true } }
    override func mouseDragged(with e: NSEvent) { if face.enabled { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) } }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if inside, face.enabled { action() }
    }
    override func accessibilityPerformPress() -> Bool { if face.enabled { action() }; return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// A live pad (House / Freeze, `LightBlockPads.pad`): icon + uppercase label, 22 pt, its colour's fill when on.
@MainActor final class LPadButton: PKView {
    struct Face: Equatable { var icon: String; var text: String; var on = false; var iconOnly = false; var color = NSColor.white }
    var face: Face { didSet { if face != oldValue { needsDisplay = true; setAccessibilityLabel(face.text); setAccessibilityValue(face.on ? "on" : nil) } } }
    var action: () -> Void = {}
    var contextMenu: (() -> NSMenu?)?
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false
    private var wasPressed = false
    static var font: NSFont { PKFont.label(10) }   // [aklight3] not frozen at first use: a fallback taken before the fonts were registered stayed (UI QA widths 19 pt wide)
    static let gap: CGFloat = 5

    init(_ f: Face) {
        face = f
        super.init(frame: .zero)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(f.text)
    }
    required init?(coder: NSCoder) { fatalError() }

    static func width(_ f: Face) -> CGFloat {
        let iw = PKFont.symbol(f.icon, 10, .regular)?.size.width ?? 12
        let showText = !f.iconOnly || f.on
        return ceil(iw + (showText ? gap + PKFont.width(f.text.uppercased(), font, kern: 1) + 1 : 0)) + 16
    }
    var idealWidth: CGFloat { Self.width(face) }

    override func draw(_ r: NSRect) {
        let f = face, b = bounds
        let fg = f.on || hover ? PKColor.hi : PKColor.tube
        if f.on { f.color.withAlphaComponent(0.28).setFill(); NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius).fill() }
        (f.on ? f.color : PKColor.tube.withAlphaComponent(hover ? 0.6 : 0.32)).setStroke()
        let o = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5); o.lineWidth = 1; o.stroke()
        var x: CGFloat = 8
        let iw = PKFont.symbol(f.icon, 10, .regular)?.size.width ?? 12
        PKDraw.symbol(f.icon, 10, .regular, color: fg, center: CGPoint(x: x + iw / 2, y: b.midY))
        x += iw + Self.gap
        if !f.iconOnly || f.on { PKDraw.text(f.text.uppercased(), LMenu.monoDigits(Self.font), color: fg, kern: 1, x: x, midY: b.midY) }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        if e.timestamp > 0 && ProcessInfo.processInfo.systemUptime - e.timestamp > 0.15 { return } // ADR-0003
        pressed = true
        wasPressed = true
        action() // ADR-0010
    }
    override func mouseUp(with e: NSEvent) {
        guard wasPressed else { return }
        wasPressed = false
        pressed = false
    }
    override func accessibilityPerformPress() -> Bool { action(); return true }
    override func menu(for event: NSEvent) -> NSMenu? { contextMenu?() }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// A borderless native pull-down (`LNativePopUp`): system font in the app's tint, the arrow, items built when it
/// opens. Its width only changes with its title.
@MainActor enum LPopUp {
    static func make() -> LPopUpButton {
        let b = LPopUpButton(frame: .zero, pullsDown: true)
        b.isBordered = false
        b.focusRingType = .none
        b.appearance = NSAppearance(named: .darkAqua)
        (b.cell as? NSPopUpButtonCell)?.arrowPosition = .arrowAtBottom
        b.contentTintColor = NSTokens.sign
        return b
    }
    static func update(_ b: LPopUpButton, title: String, sizedFor: [String] = [], symbol: String? = nil, help: String? = nil, a11y: String? = nil,
                       itemsKey: AnyHashable? = nil, items: @escaping @MainActor () -> [NSMenuItem]) {
        b.build = items
        b.setItemsKey(itemsKey)   // [aklight] items prebuilt while idle; opening reuses them while the key holds
        b.set(title: title, font: .systemFont(ofSize: NSFont.systemFontSize), color: NSTokens.sign, sizedFor: sizedFor, symbol: symbol)
        if b.toolTip != help { b.toolTip = help }
        b.setAccessibilityLabel(a11y ?? title)
    }
    /// The button's size (its intrinsic size: cached by the cell per title).
    static func size(_ b: LPopUpButton) -> CGSize { let s = b.intrinsicContentSize; return CGSize(width: ceil(s.width), height: ceil(s.height)) }
}

/// A tinted text menu label with a chevron (the scheme switch, SwiftUI's borderless Menu look) that opens a native
/// menu under itself.
@MainActor final class LMenuLabel: PKView {
    var title = "" { didSet { if title != oldValue { needsDisplay = true; setAccessibilityValue(title) } } }
    var swatches: [NSColor] = [] { didSet { if swatches != oldValue { needsDisplay = true } } }
    var items: () -> [NSMenuItem] = { [] }
    var enabled = true { didSet { if enabled != oldValue { alphaValue = enabled ? 1 : 0.4 } } }
    private let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)

    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
    }
    required init?(coder: NSCoder) { fatalError() }

    var idealWidth: CGFloat {
        let sw: CGFloat = swatches.isEmpty ? 0 : CGFloat(swatches.count) * 8 + CGFloat(swatches.count - 1) * 2 + 4
        let cw = PKFont.symbol("chevron.down", 9, .semibold)?.size.width ?? 9
        return ceil(sw + PKFont.width(title, font) + 4 + cw)
    }
    override func draw(_ r: NSRect) {
        var x: CGFloat = 0
        let mid = bounds.midY
        for c in swatches {
            let s = CGRect(x: x, y: (mid - 4).rounded(), width: 8, height: 8)
            c.setFill(); s.fill()
            PKColor.line.setStroke(); let p = NSBezierPath(rect: s.insetBy(dx: 0.25, dy: 0.25)); p.lineWidth = 0.5; p.stroke()
            x += 10
        }
        if !swatches.isEmpty { x += 2 }
        PKDraw.text(title, font, color: PKColor.sign, x: x, midY: mid)
        x += PKFont.width(title, font) + 4
        let cw = PKFont.symbol("chevron.down", 9, .semibold)?.size.width ?? 9
        PKDraw.symbol("chevron.down", 9, .semibold, color: PKColor.sign, center: CGPoint(x: x + cw / 2, y: mid))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    func open() {
        guard enabled else { return }
        let m = NSMenu(); m.autoenablesItems = false
        for i in items() { m.addItem(i) }
        m.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 2), in: self)
    }
}

/// A row of colour squares (`LColorStrip`).
@MainActor final class LSwatchStrip: PKView {
    var colors: [NSColor] = [] { didSet { if colors != oldValue { needsDisplay = true } } }
    var size: CGFloat = 7
    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
    }
    required init?(coder: NSCoder) { fatalError() }
    var idealWidth: CGFloat { colors.isEmpty ? 0 : CGFloat(colors.count) * size + CGFloat(colors.count - 1) }
    override func draw(_ r: NSRect) {
        for (i, c) in colors.enumerated() {
            let s = CGRect(x: CGFloat(i) * (size + 1), y: ((bounds.height - size) / 2).rounded(), width: size, height: size)
            c.setFill(); s.fill()
            PKColor.line.setStroke(); let p = NSBezierPath(rect: s.insetBy(dx: 0.25, dy: 0.25)); p.lineWidth = 0.5; p.stroke()
        }
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// A group that lays out its children left to right at their ideal widths, centred vertically (an HStack with
/// `fixedSize`), and reports its width.
@MainActor class LRow: PKView {
    var spacing: CGFloat = Tokens.s2
    /// (view, width, height) for each shown item, in order.
    var items: () -> [(NSView, CGFloat, CGFloat)] = { [] }
    var idealWidth: CGFloat {
        let it = items()
        return it.reduce(0) { $0 + $1.1 } + CGFloat(max(0, it.count - 1)) * spacing
    }
    override func layout() {
        super.layout()
        var x: CGFloat = 0
        for (v, w, h) in items() {
            let r = CGRect(x: x, y: ((bounds.height - h) / 2).rounded(.toNearestOrEven), width: w, height: h)
            if let l = v as? PKLabel { l.place(in: r) } else { place(v, r) }
            x += w + spacing
        }
    }
}

// MARK: - the bar

/// The Lighting control bar (`LightControlBar`). Single-row live console:
/// Left: Power (OFF/LOUNGE/PEAK) · Blackout · Build · House · Freeze
/// Right: Master · Follow (The Mix | Faders) · Show Palette + New Pair · Rig & Setup ⌄
/// One-time venue/rig setup (DMX Output, Control One status, Flash limit, Set clock, Autoloop, Live scheme,
/// Stage | Videos, Pro DJ Link…) lives in the `Rig & Setup ⌄` menu so the live bar stays single-row and calm.
@MainActor final class LightControlBarView: PKView {
    private let ctx: LightRegionContext
    /// UI QA: what each piece of the last build cost (ms), in build order.
    static var buildLog: [(String, Double)] = []
    static func timed<T>(_ name: String, _ f: () -> T) -> T {
        let t0 = CACurrentMediaTime(); let v = f(); buildLog.append((name, (CACurrentMediaTime() - t0) * 1000)); return v
    }
    var videos = false { didSet { if videos != oldValue { needsLayout = true; syncVisibility() } } }

    private var modeBox: LModeBox!
    private let modeLine = PKHairline()
    private var energy: LEnergyBox!
    private let backToStage = LFlatButton()
    private let leftLine = PKHairline()
    private var pads: LPadsBox!
    private let rowLine = PKHairline(PKColor.lineSoft)
    private var mix: LMixBox!
    private let midLine = PKHairline()
    private var colours: LColourSetBox!
    private let rightLine = PKHairline()
    private var rigSetup: LRigSetupButton!
    private var modeObs: PKObservation?

    private var stage = 0
    /// Every group made (layout and refresh wait for it).
    private(set) var complete = false
    private var wantsActive = true
    static var refreshes = 0

    /// `staged`: make nothing yet; the caller calls `buildStep()` once per pass until it returns false (the screen's
    /// hidden prewarm: no pass over a few ms).
    init(ctx: LightRegionContext, staged: Bool = false) {
        self.ctx = ctx
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        backToStage.face = .init(title: SVPS.stage, icon: "chevron.left")
        backToStage.help = SVPS.tabHelp
        backToStage.action = { UserDefaults.standard.set("stage", forKey: "light.view") }
        for v in [modeLine, backToStage, leftLine, rowLine, midLine, rightLine] as [NSView] { addSubview(v) }
        uiAnchor("light.toolbar")
        if !staged { while buildStep() {} }
        modeObs = PKObservation { [weak self] in
            _ = LightModel.shared.mode
            self?.syncVisibility()
            self?.needsLayout = true
        }
    }

    private func adopt<G: LGroup>(_ g: G, _ anchor: String?) -> G {
        addSubview(g)
        g.onResize = { [weak self] in self?.needsLayout = true }
        if let anchor { g.uiAnchor(anchor) }
        return g
    }

    /// Makes the next group; false when the bar is complete.
    @discardableResult func buildStep() -> Bool {
        guard !complete else { return false }
        switch stage {
        case 0: modeBox = Self.timed("mode") { adopt(LModeBox(), "light.top.mode") }
        case 1: energy = Self.timed("energy") { adopt(LEnergyBox(), "light.top.energy") }
        case 2: pads = Self.timed("pads") { adopt(LPadsBox(), "light.tb.pads") }
        case 3: mix = Self.timed("mix") { adopt(LMixBox(), nil) }
        case 4: colours = Self.timed("colours") { adopt(LColourSetBox(), nil) }
        case 5: rigSetup = Self.timed("setup") { adopt(LRigSetupButton(ctx: ctx), "light.top.setup") }
        default:
            complete = true
            syncVisibility()
            if !wantsActive { setActive(false) }
            needsLayout = true
            return false
        }
        stage += 1
        return true
    }
    required init?(coder: NSCoder) { fatalError() }

    private func syncVisibility() {
        guard complete else { return }
        let editing = LightModel.shared.mode == .edit
        show(modeBox, !videos)
        show(modeLine, !videos)
        show(backToStage, videos)
        let showLive = !videos && !editing
        for v in [leftLine, pads, mix, rightLine] as [NSView] { show(v, showLive) }
        show(midLine, false)
        show(colours, false)
        if videos || editing { show(rowLine, false) }
    }

    /// Shown / hidden with the screen: polls and frame sinks stop while hidden.
    func setActive(_ on: Bool) {
        wantsActive = on
        guard complete else { return }
        pads.active = on
        colours.active = false
        LightSinks.suspend(self, !on)
    }

    /// The bar's height (`LightScreenLayout.controlBarHeight`).
    static func height(width: CGFloat, videos: Bool) -> CGFloat { LightScreenLayout.controlBarHeight(width: width, videos: videos) }

    private func applyFit(_ fit: LightControlBar.Fit) {
        energy.showLabel = false
        pads.fit = fit
        mix.fit = fit
        rigSetup.compact = fit == .tight
    }

    override func layout() {
        super.layout()
        guard complete else { return }
        let b = bounds
        let px = PKHairline.px(self)
        let x0 = Tokens.s4, x1 = b.width - Tokens.s4
        let sep = Tokens.s2
        func cy(_ h: CGFloat, _ top: CGFloat, _ rh: CGFloat) -> CGFloat { top + ((rh - h) / 2).rounded(.toNearestOrEven) }

        syncVisibility()
        if videos {
            energy.showLabel = true
            rigSetup.compact = false
            var x = x0
            place(energy, CGRect(x: x, y: cy(22, 0, 40), width: energy.idealWidth, height: 22)); x += energy.idealWidth + Tokens.s3
            place(backToStage, CGRect(x: x, y: cy(22, 0, 40), width: backToStage.idealWidth, height: 22))
            let sw = rigSetup.idealWidth
            place(rigSetup, CGRect(x: x1 - sw, y: cy(22, 0, 40), width: sw, height: 22))
            return
        }

        if LightModel.shared.mode == .edit {
            energy.showLabel = false
            rigSetup.compact = false
            var x = x0
            place(modeBox, CGRect(x: x, y: cy(22, 0, 40), width: modeBox.idealWidth, height: 22)); x += modeBox.idealWidth + sep
            place(modeLine, CGRect(x: x, y: cy(16, 0, 40), width: px, height: 16)); x += px + sep
            place(energy, CGRect(x: x, y: cy(22, 0, 40), width: energy.idealWidth, height: 22))
            let sw = rigSetup.idealWidth
            place(rigSetup, CGRect(x: x1 - sw, y: cy(22, 0, 40), width: sw, height: 22))
            return
        }

        if let fit = LightControlBar.fit(rowWidth: x1 - x0) {
            show(rowLine, false)
            applyFit(fit)
            // Left: Perform|Edit · Power · hairline · pads
            var x = x0
            place(modeBox, CGRect(x: x, y: cy(22, 0, 40), width: modeBox.idealWidth, height: 22)); x += modeBox.idealWidth + sep
            place(modeLine, CGRect(x: x, y: cy(16, 0, 40), width: px, height: 16)); x += px + sep
            place(energy, CGRect(x: x, y: cy(22, 0, 40), width: energy.idealWidth, height: 22)); x += energy.idealWidth + sep
            place(leftLine, CGRect(x: x, y: cy(16, 0, 40), width: px, height: 16)); x += px + sep
            let padsX = x
            // Right: Rig & Setup · hairline · Mix (Show & Color Schemes live in LightShowStripView below)
            var r = x1
            let sw = rigSetup.idealWidth
            place(rigSetup, CGRect(x: r - sw, y: cy(22, 0, 40), width: sw, height: 22)); r -= sw + sep
            place(rightLine, CGRect(x: r - px, y: cy(16, 0, 40), width: px, height: 16)); r -= px + sep
            let mw = mix.idealWidth
            place(mix, CGRect(x: r - mw, y: cy(22, 0, 40), width: mw, height: 22))
            // Pads reach up to the mix half so live labels (e.g. "Drop in 4") can grow into the gap
            place(pads, CGRect(x: padsX, y: cy(36, 0, 40), width: max(pads.idleWidth, r - mw - padsX - Tokens.s2), height: 36))
        } else {
            // Very narrow window fallback: two calm rows
            show(rowLine, true)
            applyFit(.tight)
            var x = x0
            place(modeBox, CGRect(x: x, y: cy(22, 0, 40), width: modeBox.idealWidth, height: 22)); x += modeBox.idealWidth + sep
            place(modeLine, CGRect(x: x, y: cy(16, 0, 40), width: px, height: 16)); x += px + sep
            place(energy, CGRect(x: x, y: cy(22, 0, 40), width: energy.idealWidth, height: 22)); x += energy.idealWidth + sep
            place(leftLine, CGRect(x: x, y: cy(16, 0, 40), width: px, height: 16)); x += px + sep
            let sw = rigSetup.idealWidth
            place(rigSetup, CGRect(x: x1 - sw, y: cy(22, 0, 40), width: sw, height: 22))
            place(pads, CGRect(x: x, y: cy(36, 0, 40), width: max(pads.idleWidth, x1 - sw - Tokens.s2 - x), height: 36))
            place(rowLine, CGRect(x: x0, y: 40, width: x1 - x0, height: px))
            let top: CGFloat = 40 + px
            show(rightLine, false)
            let r = x1
            let mw = mix.idealWidth
            place(mix, CGRect(x: r - mw, y: cy(22, top, 36), width: mw, height: 22))
        }
    }

    /// UI QA: the single row's ideal width for a variant (Mode + Power + pads at idle + gap + mix + Rig & Setup).
    func rowWidth(_ fit: LightControlBar.Fit) -> CGFloat {
        applyFit(fit)
        let px: CGFloat = 1
        let sep = Tokens.s2
        return modeBox.idealWidth + sep + px + sep + energy.idealWidth + sep + px + sep + pads.idleWidth + 12
            + mix.idealWidth + sep + px + sep + rigSetup.idealWidth
    }
    func rowReport(_ fit: LightControlBar.Fit) -> String {
        applyFit(fit)
        return "mode \(modeBox.idealWidth) energy \(energy.idealWidth) pads \(pads.idleWidth) mix \(mix.widthReport) setup \(rigSetup.idealWidth)"
    }
}

/// Top-level Lighting mode switch: `PERFORM | EDIT`.
@MainActor final class LModeBox: LGroup {
    private let seg = LSegmented([L("light.mode.perform", en: "Perform"), L("light.mode.edit", en: "Edit")])
    private var obs: PKObservation?

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(seg)
        seg.toolTip = L("light.mode.help", en: "Switch between Perform (live DMX, Show color schemes, rig switcher, pop-out stage) and Edit (Track Patterns, Shows, Rigs, Videos).")
        seg.setAccessibilityLabel(L("light.mode", en: "Lighting Mode"))
        seg.onPick = { idx in
            LightModel.shared.mode = idx == 0 ? .perform : .edit
        }
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        seg.selected = LightModel.shared.mode == .perform ? 0 : 1
        resized()
    }

    override var idealWidth: CGFloat { seg.idealWidth }
    override func layout() {
        super.layout()
        place(seg, CGRect(x: 0, y: ((bounds.height - 22) / 2).rounded(.toNearestOrEven), width: seg.idealWidth, height: 22))
    }
}

/// A bar group: reports width changes to the bar.
@MainActor class LGroup: PKView {
    var onResize: () -> Void = {}
    private var lastW: CGFloat = -1
    /// Call after changing what the group shows.
    func resized() {
        let w = idealWidth
        if w != lastW { lastW = w; onResize() }
        needsLayout = true
    }
    var idealWidth: CGFloat { 0 }
}

// MARK: - level

/// "LIGHTING  [OFF | LOUNGE | PEAK]" (`LightEnergyControl`).
@MainActor final class LEnergyBox: LGroup {
    private let label = PKLabel(L("nav.lighting", en: "Lighting").uppercased(), font: PKFont.label(11), color: PKColor.muted, kern: 1.4)
    private let seg = LSegmented([L("light.energy.off", en: "Off"), L("light.energy.lounge", en: "Lounge"), L("light.energy.peak", en: "Peak")])
    private var obs: PKObservation?
    private static let levels: [LightEnergy.Level] = [.off, .low, .high]
    var showLabel = true { didSet { if showLabel != oldValue { show(label, showLabel); resized() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(label); addSubview(seg)
        seg.hPad = 6
        seg.setAccessibilityLabel(L("nav.lighting", en: "Lighting"))
        seg.onPick = { [weak self] k in
            // [r33] Switched on: the button answers in this frame, the engine and the stage start in the next.
            guard RowStage.live, Self.levels[k] != .off, !LightModel.shared.isOn else { LightEnergy.shared.set(Self.levels[k]); return }
            SummitVeilActing(0.1)
            ShellRunLoop.after(0.012) { if self?.seg.selected == k { LightEnergy.shared.set(Self.levels[k]) } } // ADR-0010
        }
        toolTip = L("light.energy.help",
                    en: "Global lighting energy for the whole mix. Off: nothing runs (no thread, no output). Lounge: early-night / cocktail-hour show (same colors and structure; gentler levels, smoother motion, no strobe hits). Peak: full late-night club show. Switching between Lounge and Peak crossfades over two beats.")
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let l = LightEnergy.shared.level
        seg.selected = Self.levels.firstIndex(of: l) ?? 0
        label.set(label.text, color: l == .off ? PKColor.muted : PKColor.hi)
    }
    override var idealWidth: CGFloat { (showLabel ? label.trackedWidth + Tokens.s2 : 0) + seg.idealWidth }
    override func layout() {
        super.layout()
        show(label, showLabel)
        let x: CGFloat = showLabel ? label.trackedWidth + Tokens.s2 : 0
        if showLabel { label.place(x: 0, midY: bounds.height / 2) }
        place(seg, CGRect(x: x, y: 0, width: seg.idealWidth, height: 22))
    }
}

/// Stage | Videos (`SVPViewSwitch`): writes `light.view`.
@MainActor final class LViewSwitch: LGroup {
    private let seg = LSegmented([SVPS.stage, SVPS.tab])
    private let turn = RowStage.Turn()
    private var obs: PKObservation?
    private var defaultsToken: NSObjectProtocol?

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(seg)
        seg.toolTip = SVPS.tabHelp
        seg.setAccessibilityLabel(SVPS.tab)
        seg.onPick = { [turn] k in turn.next { UserDefaults.standard.set(k == 0 ? "stage" : "videos", forKey: "light.view") } }
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
        defaultsToken = MainDefaults.observe(UserDefaults.standard) { [weak self] in self?.refresh() }   // [int] any thread may write defaults
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }

    private func refresh() {
        let q = SVPQueue.shared
        let n = q.films.count, busy = q.jobs.count
        let opts = [SVPS.stage, SVPS.tab + (busy > 0 ? " ●" : n > 0 ? " \(n)" : "")]
        let changed = opts != seg.options
        seg.options = opts
        if !turn.pending { seg.selected = (q.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos" ? 1 : 0 }
        if changed { resized() }
    }
    override var idealWidth: CGFloat { seg.idealWidth }
    override func layout() { super.layout(); place(seg, bounds) }
}

// MARK: - show palette (global 1–8 slots + live override + new pair)

/// Show Palette toolbar control: crisp Override/Song-Colors button (opens `LShowPalettePopover`)
/// plus a compact 1-click Live "New Pair" generator icon button. Adapts cleanly to `room` so the
/// 40 pt single-row control bar stays calm and overlap-free at 1512×982, 1512×945, and narrow widths.
@MainActor final class LColourSetBox: LGroup {
    private let paletteBtn = LPaletteBarButton()
    private let newPairBtn = LNewPairBarButton()
    private var popover: NSPopover?
    private var obs: PKObservation?
    private var timer: Timer?
    var room: CGFloat = .infinity { didSet { if room != oldValue { arrange() } } }
    var active = true {
        didSet {
            if active != oldValue {
                if !active { closePopover() }
                poll()
            }
        }
    }
    private struct Variant: Equatable { var nameChars: Int; var compactOff: Bool; var iconOnlyOff: Bool; var showNewPair: Bool }
    private static let variants = [
        Variant(nameChars: 18, compactOff: false, iconOnlyOff: false, showNewPair: true),
        Variant(nameChars: 11, compactOff: false, iconOnlyOff: false, showNewPair: true),
        Variant(nameChars: 0, compactOff: true, iconOnlyOff: false, showNewPair: true),
        Variant(nameChars: 0, compactOff: true, iconOnlyOff: false, showNewPair: false),
        Variant(nameChars: 0, compactOff: true, iconOnlyOff: true, showNewPair: false),
    ]
    private var variant = variants[0]
    private var isOn = false
    private let gap: CGFloat = 4

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(paletteBtn)
        addSubview(newPairBtn)
        paletteBtn.uiAnchor("light.top.colorset")
        newPairBtn.uiAnchor("light.top.newpair")
        paletteBtn.action = { [weak self] in self?.togglePopover() }
        paletteBtn.contextMenu = { [weak self] in self?.quickMenu() }
        newPairBtn.action = {
            LColorSets.shared.generateNewPair()
        }
        newPairBtn.toolTip = L("cs.bar.newPair.h", en: "Generate a fresh Main + Secondary club color pair and apply it live")
        if !LightPrewarm.running { LColorSets.shared.ensureLoaded() }
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let cs = LColorSets.shared
        _ = cs.sets; _ = cs.activeSet; _ = cs.activeTheme; _ = cs.livePair; _ = cs.decks
        newPairBtn.active = cs.isLivePairActive
        toolTip = help()
        paletteBtn.toolTip = help()
        let on = LightModel.shared.isOn
        if on != isOn { isOn = on; poll() }
        arrange()
    }

    /// The 0.9 s status poll while lighting is on and the screen is shown.
    private func poll() {
        timer?.invalidate(); timer = nil
        guard isOn, active, !LightModel.isSnapshot else { return }
        LColorSets.shared.refreshStatus()
        let t = Timer(timeInterval: 0.9, repeats: true) { _ in MainActor.assumeIsolated { LColorSets.shared.refreshStatus() } } // ADR-0010
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func buttonFace(for v: Variant) -> LPaletteBarButton.Face {
        let cs = LColorSets.shared
        if !cs.overrideEnabled {
            let label = v.iconOnlyOff ? "" : (v.compactOff ? L("cs.bar.colors", en: "Colors") : L("cs.bar.songColors", en: "Song colors"))
            return .init(mode: .off, swatchMain: nil, swatchSec: nil, badge: nil, title: label)
        }
        if cs.isLivePairActive, let lp = cs.livePair {
            let name = v.nameChars > 0 ? LColorSetControl.short(lp.name, v.nameChars) : ""
            return .init(mode: .live, swatchMain: NSColor(LColorSets.color(lp.main.rgb)),
                         swatchSec: NSColor(LColorSets.color(lp.secondary.rgb)),
                         badge: L("cs.live.badge", en: "LIVE"), title: name)
        }
        if let pair = cs.activePairColors {
            let slotPrefix = cs.activeSlotIndex.map { "\($0 + 1)" }
            let rawName = cs.activeDisplayName ?? ""
            let name = v.nameChars > 0 ? LColorSetControl.short(rawName, v.nameChars) : ""
            return .init(mode: .slot, swatchMain: NSColor(LColorSets.color(pair.main)),
                         swatchSec: NSColor(LColorSets.color(pair.secondary)),
                         badge: slotPrefix, title: name)
        }
        let label = v.iconOnlyOff ? "" : (v.compactOff ? L("cs.bar.colors", en: "Colors") : L("cs.bar.songColors", en: "Song colors"))
        return .init(mode: .off, swatchMain: nil, swatchSec: nil, badge: nil, title: label)
    }

    private func width(_ v: Variant) -> CGFloat {
        let bw = LPaletteBarButton.width(buttonFace(for: v))
        return bw + (v.showNewPair ? gap + LNewPairBarButton.side : 0)
    }

    private func arrange() {
        let v = Self.variants.first { width($0) <= room } ?? Self.variants.last!
        variant = v
        paletteBtn.face = buttonFace(for: v)
        show(newPairBtn, v.showNewPair)
        resized()
    }

    var minWidth: CGFloat { width(Self.variants.last!) }
    override var idealWidth: CGFloat { width(variant) }

    override func layout() {
        super.layout()
        let bw = paletteBtn.idealWidth
        place(paletteBtn, CGRect(x: 0, y: 0, width: bw, height: 22))
        if variant.showNewPair {
            place(newPairBtn, CGRect(x: bw + gap, y: 0, width: LNewPairBarButton.side, height: 22))
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { closePopover() }
    }

    private func togglePopover() {
        if let pop = popover, pop.isShown {
            closePopover()
            return
        }
        let pop = NSPopover()
        pop.behavior = .transient
        pop.animates = true
        pop.appearance = NSAppearance(named: .darkAqua)
        let host = NSHostingController(rootView: LShowPalettePopover(onClose: { [weak self] in
            self?.closePopover()
        }).environment(\.colorScheme, .dark))
        host.sizingOptions = [.preferredContentSize]
        pop.contentViewController = host
        pop.show(relativeTo: paletteBtn.bounds, of: paletteBtn, preferredEdge: .maxY)
        popover = pop
    }

    private func closePopover() {
        popover?.performClose(nil)
        popover = nil
    }

    private func quickMenu() -> NSMenu {
        let cs = LColorSets.shared
        cs.ensureLoaded()
        let m = NSMenu()
        m.autoenablesItems = false
        m.addItem(LMenu.item(L("cs.menu.songColors", en: "Override Off — Song colors"), checked: !cs.overrideEnabled) {
            cs.setOverrideEnabled(false)
        })
        m.addItem(LMenu.item(L("cs.menu.newPair", en: "Generate New Live Pair")) {
            cs.generateNewPair()
        })
        m.addItem(LMenu.divider)
        m.addItem(LMenu.header(L("cs.pop.title", en: "Show Palette")))
        for (i, slot) in cs.paletteSlots.enumerated() {
            let on = cs.overrideEnabled && cs.activeSlotIndex == i
            m.addItem(LMenu.item("\(i + 1). \(slot.name)", checked: on) { cs.selectSlot(at: i) })
        }
        m.addItem(LMenu.divider)
        m.addItem(LMenu.item(L("cs.pop.manage", en: "Manage Sets…")) {
            cs.editorSelection = cs.sets.first?.id
            cs.editorOpen = true
        })
        return m
    }

    private func help() -> String {
        let cs = LColorSets.shared
        if !cs.overrideEnabled {
            return L("cs.help.none", en: "Show Palette: override is off (each song plays its own colors). Click to open your 1–8 color pairs, toggle Override, or generate a fresh pair live.")
        }
        var lines: [String]
        if cs.isLivePairActive, let lp = cs.livePair {
            lines = [L("cs.help.live", en: "Live override: {n} (unsaved). Click to save to a 1–8 Show Palette slot or turn Override off.", ["n": lp.name])]
        } else if let name = cs.activeDisplayName {
            let slotText = cs.activeSlotIndex.map { "Slot \($0 + 1) · " } ?? ""
            lines = [L("cs.help.on", en: "Show Palette override active: {slot}{n}. Every deck crossfades to these colors over two bars.", ["slot": slotText, "n": name])]
        } else {
            lines = []
        }
        for (i, d) in cs.decks.enumerated() where !d.source.isEmpty {
            lines.append(L("cs.help.deck", en: "Deck {n}: {why}", ["n": i + 1, "why": LColorSets.sourceText(d.source)]))
        }
        return lines.joined(separator: "\n")
    }
}

extension LPopUp {
    /// The width a borderless pull-down takes for `title` (its cell's size, cached per title).
    static func width(title: String) -> CGFloat {
        if let w = widths[title] { return w }
        let b = make()
        b.set(title: title, font: .systemFont(ofSize: NSFont.systemFontSize), color: NSTokens.sign, sizedFor: [])
        let w = ceil(b.intrinsicContentSize.width)
        if widths.count > 256 { widths.removeAll() }
        widths[title] = w
        return w
    }
    private static var widths: [String: CGFloat] = [:]
}

/// Sharp 0 px Show Palette control bar button: displays Override OFF ("SONG COLORS ⌄") or
/// Override ON (`[Main | Secondary]` split swatch + slot number / `LIVE` + pair name + `⌄`).
@MainActor final class LPaletteBarButton: PKView {
    enum Mode: Equatable { case off, slot, live }
    struct Face: Equatable {
        var mode: Mode = .off
        var swatchMain: NSColor?
        var swatchSec: NSColor?
        var badge: String?
        var title: String = ""
    }
    var face = Face() {
        didSet {
            if face != oldValue {
                needsDisplay = true
                let val = [face.badge, face.title].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " ")
                setAccessibilityValue(val)
            }
        }
    }
    var action: () -> Void = {}
    var contextMenu: (() -> NSMenu?)?
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }
    static var font: NSFont { PKFont.label(10) }
    static var badgeFont: NSFont { PKFont.label(9.5) }
    private static let swatchW: CGFloat = 16
    private static let swatchH: CGFloat = 10

    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
        setAccessibilityLabel(L("cs.pop.title", en: "Show Palette"))
    }
    required init?(coder: NSCoder) { fatalError() }

    static func width(_ f: Face) -> CGFloat {
        let chevW = PKFont.symbol("chevron.down", 8.5, .semibold)?.size.width ?? 8
        let hasText = !(f.badge ?? "").isEmpty || !f.title.isEmpty
        var w: CGFloat = 7
        if f.swatchMain != nil {
            w += swatchW + (hasText ? 6 : 4)
        } else {
            w += 10 + (hasText ? 6 : 4)
        }
        if let badge = f.badge, !badge.isEmpty {
            w += PKFont.width(badge.uppercased(), badgeFont, kern: 0.9) + 1
            if !f.title.isEmpty { w += 5 }
        }
        if !f.title.isEmpty {
            w += PKFont.width(f.title.uppercased(), font, kern: 1.0) + 1
        }
        w += (hasText ? 6 : 2) + chevW + 7
        return ceil(w)
    }
    var idealWidth: CGFloat { Self.width(face) }

    override func draw(_ r: NSRect) {
        let b = bounds
        let f = face
        let fill: NSColor?
        let border: NSColor
        let textColor: NSColor
        let badgeColor: NSColor
        let barAccent: NSColor?

        switch f.mode {
        case .off:
            fill = pressed ? PKColor.tube.withAlphaComponent(0.14) : hover ? PKColor.tube.withAlphaComponent(0.08) : nil
            border = PKColor.tube.withAlphaComponent(hover ? 0.58 : 0.30)
            textColor = hover ? PKColor.hi : PKColor.muted
            badgeColor = PKColor.muted
            barAccent = nil
        case .slot:
            fill = pressed ? NSTokens.cobaltFill.withAlphaComponent(0.32) : hover ? NSTokens.cobaltFill.withAlphaComponent(0.24) : NSTokens.cobaltWash
            border = NSTokens.cobaltText
            textColor = PKColor.hi
            badgeColor = NSTokens.cobaltText
            barAccent = NSTokens.cobaltText
        case .live:
            fill = pressed ? NSTokens.amethystFill.withAlphaComponent(0.34) : hover ? NSTokens.amethystFill.withAlphaComponent(0.26) : NSTokens.amethystWash
            border = NSTokens.amethystText
            textColor = PKColor.hi
            badgeColor = NSTokens.amethystText
            barAccent = NSTokens.amethystText
        }

        if let fill { fill.setFill(); b.fill() }
        border.setStroke()
        let outline = NSBezierPath(rect: b.insetBy(dx: 0.5, dy: 0.5))
        outline.lineWidth = 1
        outline.stroke()
        if let accent = barAccent {
            accent.setFill()
            CGRect(x: 0, y: 0, width: 2, height: b.height).fill()
        }

        var x: CGFloat = 7
        if let m = f.swatchMain, let s = f.swatchSec {
            let sw = CGRect(x: x, y: ((b.height - Self.swatchH) / 2).rounded(), width: Self.swatchW, height: Self.swatchH)
            let half = (Self.swatchW - 1) / 2
            m.setFill(); CGRect(x: sw.minX, y: sw.minY, width: half, height: sw.height).fill()
            NSColor.black.withAlphaComponent(0.4).setFill(); CGRect(x: sw.minX + half, y: sw.minY, width: 1, height: sw.height).fill()
            s.setFill(); CGRect(x: sw.minX + half + 1, y: sw.minY, width: sw.width - half - 1, height: sw.height).fill()
            PKColor.line.setStroke()
            let sp = NSBezierPath(rect: sw.insetBy(dx: 0.25, dy: 0.25)); sp.lineWidth = 0.5; sp.stroke()
            x += Self.swatchW + 6
        } else {
            // Subtle crisp split-square outline indicating Song Colors (override off)
            let sw = CGRect(x: x, y: ((b.height - 9) / 2).rounded(), width: 10, height: 9)
            PKColor.muted.withAlphaComponent(hover ? 0.9 : 0.6).setStroke()
            let sp = NSBezierPath(rect: sw.insetBy(dx: 0.5, dy: 0.5)); sp.lineWidth = 1; sp.stroke()
            PKColor.muted.withAlphaComponent(0.45).setFill()
            CGRect(x: sw.midX - 0.5, y: sw.minY + 1, width: 1, height: sw.height - 2).fill()
            x += 10 + 6
        }

        if let badge = f.badge, !badge.isEmpty {
            let up = badge.uppercased()
            PKDraw.text(up, Self.badgeFont, color: badgeColor, kern: 0.9, x: x, midY: b.midY)
            x += PKFont.width(up, Self.badgeFont, kern: 0.9) + 1
            if !f.title.isEmpty { x += 5 }
        }
        if !f.title.isEmpty {
            let up = f.title.uppercased()
            PKDraw.text(up, Self.font, color: textColor, kern: 1.0, x: x, midY: b.midY)
            x += PKFont.width(up, Self.font, kern: 1.0) + 1
        }
        let chevW = PKFont.symbol("chevron.down", 8.5, .semibold)?.size.width ?? 8
        let chevColor = f.mode == .live ? NSTokens.amethystText : f.mode == .slot ? NSTokens.cobaltText : textColor
        PKDraw.symbol("chevron.down", 8.5, .semibold, color: chevColor, center: CGPoint(x: b.maxX - 7 - chevW / 2, y: b.midY))
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { pressed = true }
    override func mouseDragged(with e: NSEvent) { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if inside { action() }
    }
    override func menu(for event: NSEvent) -> NSMenu? { contextMenu?() }
    override func accessibilityPerformPress() -> Bool { action(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// Compact 22×22 sharp 0 px Amethyst icon button to generate & apply a fresh live 1+1 club pair in one click.
@MainActor final class LNewPairBarButton: PKView {
    static let side: CGFloat = 22
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    var action: () -> Void = {}
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(L("cs.pop.newPair", en: "New Pair"))
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ r: NSRect) {
        let b = bounds
        let fill: NSColor? = pressed ? NSTokens.amethystFill.withAlphaComponent(0.36)
            : (hover || active) ? NSTokens.amethystWash : nil
        if let fill { fill.setFill(); b.fill() }
        let border = NSTokens.amethystText.withAlphaComponent(active || hover ? 0.85 : 0.42)
        border.setStroke()
        let o = NSBezierPath(rect: b.insetBy(dx: 0.5, dy: 0.5)); o.lineWidth = 1; o.stroke()
        let iconColor = hover || pressed ? PKColor.hi : NSTokens.amethystText
        PKDraw.symbol("sparkles", 10, .semibold, color: iconColor, center: CGPoint(x: b.midX, y: b.midY))
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { pressed = true }
    override func mouseDragged(with e: NSEvent) { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if inside { action() }
    }
    override func accessibilityPerformPress() -> Bool { action(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

// MARK: - output

/// "OUTPUT [None ▾] ● Control One state" (`LightOutputMenu`).
@MainActor final class LOutputBox: LGroup {
    private let label = PKLabel(L("light.output", en: "Output").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.4)
    private let popup = LPopUp.make()
    private let dot = CALayer()
    private let dotHit = PKView()
    private let c1Icon = NSImageView()
    private let c1Text = PKLabel("", font: PKFont.body(11), color: PKColor.faint)
    private let c1Hit = PKView()
    private var obs: PKObservation?
    var room: CGFloat = .infinity { didSet { if room != oldValue { resized() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(label); addSubview(popup); addSubview(dotHit); addSubview(c1Icon); addSubview(c1Text); addSubview(c1Hit)
        dot.cornerRadius = 3.5
        dot.shadowOffset = .zero; dot.shadowRadius = 3; dot.shadowOpacity = 1
        dot.actions = ["backgroundColor": NSNull(), "shadowColor": NSNull(), "position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(dot)
        layer?.masksToBounds = false
        c1Icon.image = PKFont.symbol("cable.connector", 10, .regular)
        c1Icon.imageScaling = .scaleNone
        if !LightPrewarm.running { LightModel.shared.refreshDevices() }
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let m = LightModel.shared
        let help: String = {
            if let e = m.outputError { return e }
            if m.output == .none { return L("light.out.help.none", en: "No DMX is sent. Pick an output to drive real lights or LightViz.") }
            if !m.isOn { return L("light.out.help.off", en: "Opens when Lighting is turned on.") }
            return m.outputOK ? L("light.out.help.ok", en: "Sending DMX") : L("light.out.help.wait", en: "Connecting…")
        }()
        LPopUp.update(popup, title: LightNames.output(m.output), help: help, itemsKey: Self.itemsKey()) { Self.items() }
        let dc: NSColor = m.output == .none || !m.isOn ? PKColor.faint : m.outputError != nil ? PKColor.danger : m.outputOK ? PKColor.green : PKColor.tube
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.backgroundColor = dc.cgColor; dot.shadowColor = dc.cgColor
        CATransaction.commit()
        dotHit.toolTip = help
        let found = !m.controlOnes.isEmpty
        let inUse: Bool = { if case .controlOne = m.output { return true }; return false }()
        c1Icon.contentTintColor = found ? PKColor.green : PKColor.faint
        c1Text.set(found ? (inUse ? L("light.c1.inuse", en: "Control One in use") : L("light.c1.found", en: "Control One found · not used"))
                         : L("light.c1.missing", en: "No Control One"), color: found ? PKColor.muted : PKColor.faint)
        c1Hit.toolTip = found ? L("light.c1.help.found", en: "Detected on USB. Summit only sends to it if you choose it in Output.")
                              : L("light.c1.help.missing", en: "Plug the Control One in by USB (and quit SoundSwitch) to use it.")
        c1Hit.setAccessibilityElement(true)
        c1Hit.setAccessibilityRole(.staticText)
        c1Hit.setAccessibilityLabel(c1Text.text)
        resized()
    }

    private static func item(_ t: String, _ on: Bool, _ run: @escaping @MainActor () -> Void) -> NSMenuItem { LMenu.item(t, checked: on, run) }
    /// What the Output menu shows (its items are rebuilt only when this changes).
    /// The DMX lines (venue universes, from 0) the rig uses.
    private static func dmxLines() -> [Int] {
        let f = LightModel.shared.venue?.fixtures ?? []
        return Set(f.map(\.universe)).sorted()
    }

    private static func itemsKey() -> AnyHashable {
        let m = LightModel.shared
        var k: [String] = [LightNames.output(m.output), "\(m.output)"]
        k += m.controlOnes.map { d in "\(d.model)|\(d.serial ?? "")" }
        k.append("|"); k += m.serialPorts
        k.append("|"); k += dmxLines().map { String($0) }
        return AnyHashable(k)
    }

    static func items() -> [NSMenuItem] {
        let m = LightModel.shared
        var r: [NSMenuItem] = [
            item(L("light.out.none", en: "None (preview only)"), m.output == .none) { m.setOutput(.none) },
            item(L("light.out.artnet", en: "Art-Net → this Mac (LightViz)"), m.output == .artNet("127.0.0.1")) { m.setOutput(.artNet("127.0.0.1")) },
            LMenu.divider,
            LMenu.header(L("light.out.controlOne", en: "SoundSwitch Control One")),
        ]
        if m.controlOnes.isEmpty { r.append(LMenu.note(L("light.out.c1.none", en: "Not connected: plug it in via USB and quit SoundSwitch"))) }
        for d in m.controlOnes {
            r.append(item("\(d.model)\(d.serial.map { " · \($0)" } ?? "")", m.output == .controlOne(d.serial)) { m.setOutput(.controlOne(d.serial)) })
        }
        r.append(LMenu.header(L("light.out.enttec", en: "Enttec DMX USB Pro")))
        if m.serialPorts.isEmpty { r.append(LMenu.note(L("light.out.enttec.none", en: "No USB-DMX adapter found"))) }
        // [rig] The adapter carries one DMX line: one entry per line the rig uses (MAIN's wedges are on DMX 2).
        let lines = dmxLines()
        for p in m.serialPorts {
            for u in lines.isEmpty ? [0] : lines {
                r.append(item(lines.count > 1 || u > 0 ? "\(p) · DMX \(u + 1)" : p, m.output == .enttec(p, universe: u)) { m.setOutput(.enttec(p, universe: u)) })
            }
        }
        return r
    }

    private var iconW: CGFloat { c1Icon.image?.size.width ?? 10 }
    private var fixedW: CGFloat { label.trackedWidth + Tokens.s2 + LPopUp.size(popup).width + Tokens.s2 + 7 + Tokens.s2 }
    private var showText: Bool { fixedW + iconW + 4 + c1Text.ideal.width <= room }
    override var idealWidth: CGFloat { fixedW + iconW + (showText ? 4 + c1Text.ideal.width : 0) }

    override func layout() {
        super.layout()
        let h = bounds.height
        var x: CGFloat = 0
        label.place(x: 0, midY: h / 2); x = label.trackedWidth + Tokens.s2
        let ps = LPopUp.size(popup)
        placeAligned(popup, CGRect(x: x, y: ((h - ps.height) / 2).rounded(.toNearestOrEven), width: ps.width, height: ps.height)); x += ps.width + Tokens.s2
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.frame = CGRect(x: x, y: ((h - 7) / 2).rounded(.toNearestOrEven), width: 7, height: 7)
        CATransaction.commit()
        place(dotHit, CGRect(x: x - 2, y: 0, width: 11, height: h)); x += 7 + Tokens.s2
        let c1x = x
        let isz = c1Icon.image?.size ?? CGSize(width: 10, height: 10)
        place(c1Icon, CGRect(x: x, y: ((h - isz.height) / 2).rounded(.toNearestOrEven), width: isz.width, height: isz.height)); x += isz.width + 4
        show(c1Text, showText)
        if showText {
            let ct = c1Text.ideal
            c1Text.place(in: CGRect(x: x, y: ((h - ct.height) / 2).rounded(.toNearestOrEven), width: ct.width, height: ct.height)); x += ct.width
        }
        place(c1Hit, CGRect(x: c1x, y: 0, width: x - c1x, height: h))
    }
}

// MARK: - live pads

/// Blackout · Build · House · Freeze (`LightControlBar.pads`), at their idle size: a live label (a countdown,
/// "House · drop in 4") draws wider over the gap after them; nothing moves.
@MainActor final class LPadsBox: LGroup {
    private let blackout = LFlatButton()
    private let build = LBuildButton()
    private let house = LPadButton(.init(icon: "lamp.ceiling", text: L("light.house", en: "House"), color: NSColor(LightBlockLook.color("house"))))
    private let freeze = LPadButton(.init(icon: "pause.rectangle", text: L("light.ff", en: "Freeze"), color: NSColor(LightBlockLook.color("freeze"))))
    private let block = PKView()   // house · freeze (dimmed while lighting is off)
    private var obs: PKObservation?
    private var timer: Timer?
    var fit: LightControlBar.Fit = .full { didSet { if fit != oldValue { refreshFaces(); resized() } } }
    var active = true { didSet { if active != oldValue { poll() } } }

    // polled live state (LightBlockPads)
    private var houseStatus: Lighting.OverrideStatus?
    private var frozen = false
    private var freezeMode: Lighting.FreezeFrameMode = .freeze
    private var isOn = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.masksToBounds = false
        addSubview(blackout); addSubview(build); addSubview(block)
        for v in [house, freeze] as [NSView] { block.addSubview(v) }
        blackout.help = L("light.blackout.help", en: "All lights dark until you press it again")
        blackout.a11y = L("light.blackout", en: "Blackout")
        blackout.action = { let m = LightModel.shared; m.setBlackout(!m.blackout) }
        build.onResize = { [weak self] in self?.needsLayout = true }
        house.action = { [weak self] in self?.toggleHouse() }
        house.toolTip = L("light.house.help", en: "Flat warm room light. Releases itself at the leading deck's next drop (show sections), or when you click again.")
        freeze.action = { [weak self] in self?.toggleFreeze() }
        freeze.toolTip = L("light.ff.help", en: "Freeze Frame: hold the look, cut to black or keep one light (right-click to choose). Click again to let go.")
        freeze.contextMenu = { [weak self] in
            guard let self else { return nil }
            let menu = NSMenu()
            for md in Lighting.FreezeFrameMode.allCases {
                menu.addItem(LMenu.item(LightBlockLook.choice(md.rawValue), checked: self.freezeMode == md) { [weak self] in
                    guard let self else { return }
                    self.freezeMode = md
                    if self.frozen { try? LightModel.shared.liveLighting?.pressFreezeFrame(mode: md) }   // [rig] held now: change it now
                    self.refreshFaces()
                })
            }
            return menu
        }
        refreshFaces()
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private var icons: Bool { fit.rawValue >= LightControlBar.Fit.compact.rawValue }

    private func refresh() {
        let m = LightModel.shared
        _ = m.blackout; _ = m.building; _ = m.buildHeld
        let on = m.isOn
        if on != isOn {
            isOn = on
            if !on { houseStatus = nil; frozen = false }
            poll()
        }
        refreshFaces()
        resized()
    }

    private func refreshFaces() {
        let m = LightModel.shared
        let icons = self.icons
        blackout.face = .init(title: icons ? "" : L("light.blackout", en: "Blackout"), icon: "moon.fill", kind: m.blackout ? .danger : .outline, active: m.blackout)
        build.iconOnly = icons
        build.refreshFace()
        house.face.iconOnly = icons
        house.face.on = houseStatus != nil
        house.face.text = houseStatus.map { h in
            h.beats_left.map { L("light.house.left", en: "House · drop in {n}", ["n": $0.rounded(.up).trapFreeInt()]) } ?? L("light.house.on", en: "House · until released")
        } ?? L("light.house", en: "House")
        freeze.face.iconOnly = icons
        freeze.face.on = frozen
        freeze.face.text = frozen ? LightBlockLook.choice(freezeMode.rawValue) : L("light.ff", en: "Freeze")
        block.alphaValue = m.isOn ? 1 : 0.4
        needsLayout = true
    }

    // MARK: polling (2 Hz while on and shown)

    private func poll() {
        timer?.invalidate(); timer = nil
        guard isOn, active, !LightModel.isSnapshot else { return }
        tick()
        let t = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } } // ADR-0010
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func tick() {
        guard let l = LightModel.shared.liveLighting else { return }
        var changed = false
        if let st = try? l.liveStatus() {
            let h = st.overrides.first { $0.kind == "house" && !$0.releasing }
            if h?.beats_left != houseStatus?.beats_left || (h == nil) != (houseStatus == nil) { houseStatus = h; changed = true }
            let f = st.overrides.contains { $0.kind == "freeze_frame" && !$0.releasing }
            if f != frozen { frozen = f; changed = true }
        }
        if changed { refreshFaces() }
    }

    private func toggleHouse() {
        guard isOn, let l = LightModel.shared.liveLighting else { return }
        if houseStatus != nil { try? l.release(override: "house") } else { try? l.pressHouse() }
        tick()
    }
    private func toggleFreeze() {
        guard isOn, let l = LightModel.shared.liveLighting else { return }
        if frozen { try? l.release(override: "freeze_frame") } else { try? l.pressFreezeFrame(mode: freezeMode) }
        tick()
    }

    // MARK: layout (idle widths: live labels overhang)

    private func idleWidths() -> [CGFloat] {
        let icons = self.icons
        var hf = house.face; hf.on = false; hf.text = L("light.house", en: "House")
        var ff = freeze.face; ff.on = false; ff.text = L("light.ff", en: "Freeze")
        return [LFlatButton.width(.init(title: icons ? "" : L("light.blackout", en: "Blackout"), icon: "moon.fill")),
                build.idleWidth, LPadButton.width(hf), LPadButton.width(ff)]
    }
    /// The pads' width at their idle faces (what the row is sized by).
    var idleWidth: CGFloat {
        let w = idleWidths()
        return w[0] + Tokens.s2 + w[1] + Tokens.s2 + w[2] + Tokens.s2 + w[3]
    }
    override var idealWidth: CGFloat { idleWidth }

    override func layout() {
        super.layout()
        let h = bounds.height
        func cy(_ hh: CGFloat) -> CGFloat { ((h - hh) / 2).rounded(.toNearestOrEven) }
        let idle = idleWidths()
        var x: CGFloat = 0
        place(blackout, CGRect(x: x, y: cy(22), width: blackout.idealWidth, height: 22)); x += idle[0] + Tokens.s2
        place(build, CGRect(x: x, y: cy(22), width: build.liveWidth, height: 22)); x += idle[1] + Tokens.s2
        // the live block: its own live widths, placed from the idle start (a live label pushes the rest right)
        let bx = x
        var lx: CGFloat = 0
        place(house, CGRect(x: lx, y: cy(22), width: house.idealWidth, height: 22)); lx += house.idealWidth + Tokens.s2
        place(freeze, CGRect(x: lx, y: cy(22), width: freeze.idealWidth, height: 22)); lx += freeze.idealWidth
        place(block, CGRect(x: bx, y: 0, width: lx, height: h))
    }
}

extension LPopUp {
    /// The width of an icon-only pull-down.
    static func width(symbol: String) -> CGFloat {
        if let w = widths2[symbol] { return w }
        let b = make()
        b.set(title: symbol, font: .systemFont(ofSize: NSFont.systemFontSize), color: NSTokens.sign, sizedFor: [], symbol: symbol)
        let w = ceil(b.intrinsicContentSize.width)
        widths2[symbol] = w
        return w
    }
    private static var widths2: [String: CGFloat] = [:]
}

/// Build (`LightBuildButton`): tap = build to the next phrase line, then hit (tap again to drop early); hold = build
/// while held, release = hit. While a build runs it fills up and counts the beats down, drawn by the frame loop.
@MainActor final class LBuildButton: PKView, PerformFrameSink {
    var iconOnly = false { didSet { if iconOnly != oldValue { refreshFace() } } }
    var onResize: () -> Void = {}
    private let fill = CALayer()
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var down = false { didSet { if down != oldValue { needsDisplay = true; drawFill() } } }
    private var heldTimer: Timer?
    private var text = L("light.build", en: "Build")
    private var progress: Double?
    private var lastDraw = 0.0
    private var building = false
    private var available = false
    static var font: NSFont { PKFont.label(10) }   // [aklight3] not frozen at first use: a fallback taken before the fonts were registered stayed (UI QA widths 19 pt wide)

    override init(frame: NSRect) {
        super.init(frame: frame)
        fill.actions = ["bounds": NSNull(), "position": NSNull(), "backgroundColor": NSNull()]
        fill.cornerRadius = 0
        layer?.masksToBounds = true
        layer?.cornerRadius = Tokens.radius
        layer?.addSublayer(fill)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(L("light.build", en: "Build"))
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Reads the build state (tracked by the owner's observation scope).
    func refreshFace() {
        let m = LightModel.shared
        building = m.building
        available = m.buildAvailable
        alphaValue = available ? 1 : 0.4
        toolTip = available
            ? L("light.build.help", en: "Build-up into a drop. Click: builds to the next 8-bar phrase, then hits. Hold: builds while held, hits on release. Click again during a build to drop now.")
            : L("light.build.helpOff", en: "Build-up into a drop. Turn Lighting on to use it.")
        if !building { progress = nil; setText(L("light.build", en: "Build")) }
        else { render(PerformModel.shared, force: true) }
        needsDisplay = true
        drawFill()
    }

    private func setText(_ t: String) {
        guard t != text else { return }
        let w0 = liveWidth
        text = t
        needsDisplay = true
        if liveWidth != w0 { onResize() }
    }

    private static func width(_ t: String?) -> CGFloat {
        let iw = PKFont.symbol("chart.line.uptrend.xyaxis", 10, .regular)?.size.width ?? 12
        return ceil(iw + (t.map { 5 + PKFont.width($0.uppercased(), font, kern: 1) + 1 } ?? 0)) + 16
    }
    var idleWidth: CGFloat { Self.width(iconOnly ? nil : L("light.build", en: "Build")) }
    var liveWidth: CGFloat { Self.width(iconOnly && !building ? nil : text) }

    func render(_ m: PerformModel) { render(m, force: false) }
    private func render(_ m: PerformModel, force: Bool) {
        guard building else { return }
        let now = CACurrentMediaTime()
        guard force || now - lastDraw >= 1.0 / 30 else { return }
        lastDraw = now
        let lm = LightModel.shared
        let f = lm.liveFrameNow()
        let p = f?.buildProgress.map { Double($0) }
        let left = f?.buildBeatsLeft.map { $0.rounded(.up).trapFreeInt() }
        let t = lm.buildHeld || p == nil ? L("light.build.held", en: "Building") : L("light.build.left", en: "Drop in {n}", ["n": left ?? 0])
        setText(t)
        if p != progress { progress = p; drawFill() }
    }

    private func drawFill() {
        let w = bounds.width
        let fw: CGFloat = building ? w * CGFloat(progress ?? 1) : (down ? w : 0)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        fill.frame = CGRect(x: 0, y: 0, width: fw, height: bounds.height)
        fill.backgroundColor = NSColor(LightBuildLook.color).withAlphaComponent(down ? 0.45 : 0.32).cgColor
        CATransaction.commit()
    }

    override func layout() { super.layout(); drawFill() }

    override func draw(_ r: NSRect) {
        let b = bounds
        let fg = building || hover ? PKColor.hi : PKColor.tube
        (building ? NSColor(LightBuildLook.color) : PKColor.tube.withAlphaComponent(hover ? 0.6 : 0.32)).setStroke()
        let o = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5); o.lineWidth = 1; o.stroke()
        var x: CGFloat = 8
        let iw = PKFont.symbol("chart.line.uptrend.xyaxis", 10, .regular)?.size.width ?? 12
        PKDraw.symbol("chart.line.uptrend.xyaxis", 10, .regular, color: fg, center: CGPoint(x: x + iw / 2, y: b.midY))
        x += iw + 5
        if !iconOnly || building { PKDraw.text(text.uppercased(), LMenu.monoDigits(Self.font), color: fg, kern: 1, x: x, midY: b.midY) }
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        guard available, !down else { return }
        down = true
        heldTimer = Timer.scheduledTimer(withTimeInterval: 0.35, repeats: false) { [weak self] _ in // ADR-0006
            MainActor.assumeIsolated {
                guard let self, self.down, !LightModel.shared.building else { return }
                LightModel.shared.holdBuild()
            }
        }
    }
    override func mouseUp(with e: NSEvent) {
        guard down else { return }
        down = false
        heldTimer?.invalidate(); heldTimer = nil
        let m = LightModel.shared
        if m.buildHeld { m.dropBuild() } else { m.tapBuild() }
    }
    override func accessibilityPerformPress() -> Bool { if available { LightModel.shared.tapBuild() }; return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

// MARK: - mix controls (Master · Follow)

/// Master · Follow · deck chips · Hold (`LightControlBar.mixControls`), fixed widths so nothing slides.
@MainActor final class LMixBox: LGroup {
    private let masterBox = PKView()
    private let masterLabel = PKLabel(L("light.master", en: "Master").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.4)
    private let master = LightSlider.make(tint: PKColor.sign, size: .small)
    private let pct = PerformLiveLabel(font: LiveFont.mono(10.5), align: .right)
    private let line1 = PKHairline()
    private let followBox = PKView()
    private let followLabel = PKLabel(L("light.follow", en: "Follow").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.4)
    private let follow = LSegmented([L("light.follow.auto", en: "The mix"), L("light.follow.faders", en: "Faders")])
    private let chips = LFollowChips()
    private var obs: PKObservation?
    var fit: LightControlBar.Fit = .full { didSet { if fit != oldValue { chips.holdIconOnly = fit != .full; refresh(); resized() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        for v in [masterLabel, master, pct] as [NSView] { masterBox.addSubview(v) }
        for v in [followLabel, follow] as [NSView] { followBox.addSubview(v) }
        for v in [masterBox, line1, followBox, chips] as [NSView] { addSubview(v) }
        masterBox.toolTip = L("light.master.help", en: "Master dimmer for every fixture")
        masterBox.uiAnchor("light.tb.master")
        master.get = { LightModel.shared.master }
        master.set = { LightModel.shared.setMaster($0) }
        master.setAccessibilityLabel(L("light.master", en: "Master"))
        pct.model = PerformModel.shared
        pct.provider = { _ in ("\(Int((LightModel.shared.master * 100).rounded()))%", NSTokens.muted) }
        followBox.uiAnchor("light.tb.follow")
        follow.toolTip = L("light.follow.help2", en: "The mix: the lights work out who leads by themselves (the bass swap hands over; layers add on top; no crossfader needed). Faders: every deck's show weighted by its channel fader and the crossfader.")
        follow.setAccessibilityLabel(L("light.follow", en: "Follow"))
        follow.trailing = 0
        follow.hPad = 6
        follow.onPick = { LightModel.shared.setFollow($0 == 0 ? .auto : .faders) }
        chips.uiAnchor("light.tb.chips")
        chips.onResize = { [weak self] in self?.resized() }
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    static func autoloopItems() -> [NSMenuItem] {
        let m = LightModel.shared
        return [LMenu.item(L("light.autoloop.off", en: "Dark"), checked: m.autoloop == nil) { m.setAutoloop(nil) }, LMenu.divider]
            + m.autoloops.map { a in LMenu.item(LightNames.autoloop(a), checked: m.autoloop == a) { m.setAutoloop(a) } }
    }
    static func autoloopTitle(_ a: String?) -> String {
        L("light.autoloop", en: "Without a show: {a}", ["a": a.map(LightNames.autoloop) ?? L("light.autoloop.off", en: "Dark")])
    }

    private var showMasterLabel: Bool { fit == .full || fit == .medium }
    private var showChips: Bool { fit == .full || fit == .medium }

    private func refresh() {
        let m = LightModel.shared
        let auto = m.followMode == .auto
        follow.selected = auto ? 0 : 1
        chips.alphaValue = auto ? 1 : 0
        chips.isAutoMode = auto
        show(masterLabel, showMasterLabel)
        show(followLabel, fit == .full)
        show(chips, showChips)
        needsLayout = true
    }

    private var sliderW: CGFloat { fit == .full ? 96 : fit == .medium ? 76 : 64 }
    private var masterW: CGFloat { (showMasterLabel ? masterLabel.ideal.width + Tokens.s2 : 0) + sliderW + Tokens.s2 + 34 }
    private var followW: CGFloat { (fit == .full ? followLabel.trackedWidth + Tokens.s2 : 0) + follow.idealWidth }
    /// UI QA: the pieces of `idealWidth`.
    var widthReport: String { "master \(masterW) follow \(followW) chips \(showChips ? chips.idealWidth : 0)" }
    override var idealWidth: CGFloat {
        let px = PKHairline.px(self)
        return masterW + Tokens.s2 + px + Tokens.s2 + followW + (showChips ? Tokens.s2 + chips.idealWidth : 0)
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        let px = PKHairline.px(self)
        func cy(_ hh: CGFloat) -> CGFloat { ((h - hh) / 2).rounded(.toNearestOrEven) }
        var x: CGFloat = 0
        // master: [label] · slider · 34 pt percentage
        let sh = LightSlider.smallHeight
        let mh = max(sh, masterLabel.ideal.height)
        place(masterBox, CGRect(x: x, y: cy(mh), width: masterW, height: mh))
        let sx: CGFloat = showMasterLabel ? masterLabel.ideal.width + Tokens.s2 : 0
        if showMasterLabel { masterLabel.place(x: 0, midY: mh / 2) }
        placeAligned(master, CGRect(x: sx, y: ((mh - sh) / 2).rounded(), width: sliderW, height: sh))
        let th = PKFont.lineHeight(LiveFont.mono(10.5))
        place(pct, CGRect(x: masterW - 34 - 2, y: ((mh - th) / 2).rounded(.toNearestOrEven) - 2, width: 34 + 4, height: th))
        x += masterW + Tokens.s2
        place(line1, CGRect(x: x, y: cy(16), width: px, height: 16)); x += px + Tokens.s2
        // follow
        place(followBox, CGRect(x: x, y: cy(22), width: followW, height: 22))
        var fx: CGFloat = 0
        if fit == .full {
            followLabel.place(x: 0, midY: 11); fx = followLabel.trackedWidth + Tokens.s2
        }
        place(follow, CGRect(x: fx, y: 0, width: follow.idealWidth, height: 22))
        x += followW
        if showChips {
            x += Tokens.s2
            place(chips, CGRect(x: x, y: cy(22), width: chips.idealWidth, height: 22))
        }
    }
}

// MARK: - Rig & Setup menu

/// One-time rig and venue setup menu (`Rig & Setup ⌄`): DMX Output, Control One status, Flash limit,
/// Set clock schedule, Autoloop, Live color scheme, Stage | Videos toggle, and a direct Pro DJ Link shortcut.
@MainActor final class LRigSetupButton: LGroup {
    private let ctx: LightRegionContext
    private let dot = CALayer()
    private var obs: PKObservation?
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }
    var compact = false { didSet { if compact != oldValue { needsDisplay = true; resized() } } }
    static var font: NSFont { PKFont.label(10) }

    init(ctx: LightRegionContext) {
        self.ctx = ctx
        super.init(frame: .zero)
        dot.cornerRadius = 3
        dot.shadowOffset = .zero; dot.shadowRadius = 2.5; dot.shadowOpacity = 1
        dot.actions = ["backgroundColor": NSNull(), "shadowColor": NSNull(), "position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(dot)
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
        setAccessibilityLabel(L("light.setup", en: "Rig & Setup"))
        if !LightPrewarm.running { LightModel.shared.refreshDevices() }
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private var titleText: String {
        (compact ? L("light.setup.short", en: "Setup") : L("light.setup", en: "Rig & Setup")).uppercased()
    }

    override var idealWidth: CGFloat {
        let cw = PKFont.symbol("chevron.down", 8.5, .semibold)?.size.width ?? 8
        return ceil(8 + 6 + 6 + PKFont.width(titleText, Self.font, kern: 1) + 1 + 5 + cw + 8)
    }

    private func refresh() {
        let m = LightModel.shared
        let dc: NSColor = m.output == .none || !m.isOn ? PKColor.faint : m.outputError != nil ? PKColor.danger : m.outputOK ? PKColor.green : PKColor.tube
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.backgroundColor = dc.cgColor; dot.shadowColor = dc.cgColor
        CATransaction.commit()
        let outSummary = LightNames.output(m.output)
        let c1Summary = m.controlOnes.isEmpty ? L("light.c1.missing", en: "No Control One")
            : { if case .controlOne = m.output { return L("light.c1.inuse", en: "Control One in use") }; return L("light.c1.found", en: "Control One found · not used") }()
        toolTip = L("light.setup.help", en: "Rig & Setup — DMX output ({o}), {c1}, flash limit, set clock, autoloop, Stage/Videos, and Pro DJ Link.", ["o": outSummary, "c1": c1Summary])
        needsDisplay = true
    }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.frame = CGRect(x: 8, y: ((bounds.height - 6) / 2).rounded(.toNearestOrEven), width: 6, height: 6)
        CATransaction.commit()
    }

    override func draw(_ r: NSRect) {
        let b = bounds
        let fg = hover || pressed ? PKColor.hi : PKColor.tube
        let fill: NSColor? = pressed ? PKColor.tube.withAlphaComponent(0.16) : hover ? PKColor.tube.withAlphaComponent(0.1) : nil
        if let fill { fill.setFill(); NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius).fill() }
        PKColor.tube.withAlphaComponent(hover ? 0.6 : 0.32).setStroke()
        let o = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5)
        o.lineWidth = 1; o.stroke()
        let x: CGFloat = 8 + 6 + 6
        let t = titleText
        PKDraw.text(t, Self.font, color: fg, kern: 1, x: x, midY: b.midY)
        let cw = PKFont.symbol("chevron.down", 8.5, .semibold)?.size.width ?? 8
        let cx = x + PKFont.width(t, Self.font, kern: 1) + 1 + 5
        PKDraw.symbol("chevron.down", 8.5, .semibold, color: fg, center: CGPoint(x: cx + cw / 2, y: b.midY))
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { pressed = true; open(); pressed = false }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }

    private func submenuItem(_ title: String, items: [NSMenuItem], enabled: Bool = true) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.isEnabled = enabled
        let sub = NSMenu(); sub.autoenablesItems = false
        for i in items { sub.addItem(i) }
        item.submenu = sub
        return item
    }

    private func open() {
        let m = LightModel.shared
        m.refreshDevices()
        let menu = NSMenu(); menu.autoenablesItems = false

        // 1. DMX Output + Control One status
        menu.addItem(LMenu.header(L("light.setup.dmx", en: "DMX & Hardware")))
        menu.addItem(submenuItem(L("light.setup.output", en: "DMX Output: {o}", ["o": LightNames.output(m.output)]), items: LOutputBox.items()))
        let found = !m.controlOnes.isEmpty
        let inUse: Bool = { if case .controlOne = m.output { return true }; return false }()
        let c1Status = found ? (inUse ? L("light.c1.inuse", en: "Control One in use") : L("light.c1.found", en: "Control One found · not used"))
                             : L("light.c1.missing", en: "No Control One")
        menu.addItem(LMenu.note(c1Status))

        menu.addItem(LMenu.divider)

        // 2. Show Safety & Schedule (Flash limit, Set clock, Autoloop, Live scheme)
        menu.addItem(LMenu.header(L("light.setup.show", en: "Show & Venue")))
        let fl = LightFlashLimit.shared
        menu.addItem(submenuItem(L("light.setup.flash", en: "Flash limit: {f}", ["f": fl.face]), items: fl.items()))
        menu.addItem(submenuItem(clockTitle(), items: clockItems(), enabled: m.isOn))
        menu.addItem(submenuItem(LMixBox.autoloopTitle(m.autoloop), items: LMixBox.autoloopItems()))
        menu.addItem(submenuItem(L("ls.live", en: "Live color scheme"), items: schemeItems(), enabled: m.isOn))

        menu.addItem(LMenu.divider)

        // 3. Stage | Videos view toggle
        menu.addItem(LMenu.header(L("light.setup.view", en: "View")))
        let q = SVPQueue.shared
        let isVideos = (q.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos"
        let videosLabel = SVPS.tab + (q.jobs.count > 0 ? " ●" : q.films.count > 0 ? " (\(q.films.count))" : "")
        menu.addItem(LMenu.item(SVPS.stage, checked: !isVideos) { UserDefaults.standard.set("stage", forKey: "light.view") })
        menu.addItem(LMenu.item(videosLabel, checked: isVideos) { UserDefaults.standard.set("videos", forKey: "light.view") })

        menu.addItem(LMenu.divider)

        // 4. Direct Pro DJ Link shortcut (Controllers Tab 1)
        menu.addItem(LMenu.item(L("light.setup.prodjlink", en: "Pro DJ Link…")) { [weak self] in
            UserDefaults.standard.set(1, forKey: "controllers.tab")
            self?.ctx.router?.go(.controllers)
        })

        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 2), in: self)
    }

    private func clockStatusNow() -> Lighting.AccretionStatus? { try? LightModel.shared.liveLighting?.accretionStatus() }
    private func layerName(_ l: String) -> String {
        switch l {
        case "wash": L("light.layer.wash", en: "washes")
        case "pulse": L("light.layer.pulse", en: "pulses")
        case "movement": L("light.layer.movement", en: "movement")
        case "strobe": L("light.layer.strobe", en: "strobe")
        case "colour": L("light.layer.colour", en: "color")
        case "accent": L("light.layer.accent", en: "accents")
        default: l
        }
    }
    private func clockTitle() -> String {
        guard let c = clockStatusNow(), c.armed else { return L("light.acc", en: "Set clock") }
        if c.waiting { return L("light.acc.waiting", en: "Set clock · waiting for play") }
        let next = c.next.map { n in c.next_in_min.map { " · " + L("light.acc.next", en: "{l} in {m}′", ["l": layerName(n), "m": $0.rounded(.up).trapFreeInt()]) } ?? "" } ?? ""
        return L("light.acc.on", en: "Set clock {m}′", ["m": Int(c.minutes)]) + next
    }
    private func clockItems() -> [NSMenuItem] {
        let m = LightModel.shared
        let c = clockStatusNow()
        let schedule = c?.settings?.schedule ?? [.init(layer: "pulse", at_min: 20), .init(layer: "movement", at_min: 40),
                                                 .init(layer: "strobe", at_min: 70), .init(layer: "colour", at_min: 90)]
        var r: [NSMenuItem] = []
        if c?.armed == true {
            r.append(LMenu.item(L("light.acc.disarm", en: "Disarm (everything allowed)")) { try? m.liveLighting?.disarmAccretion() })
            r.append(LMenu.item(L("light.acc.skip", en: "Skip ahead 10 minutes")) { try? m.liveLighting?.armAccretion(offsetMin: (c?.minutes ?? 0) + 10) })
        } else {
            r.append(LMenu.item(L("light.acc.arm", en: "Arm: start with washes only")) { try? m.liveLighting?.armAccretion() })
        }
        r.append(LMenu.divider)
        for s in schedule { r.append(LMenu.note(L("light.acc.step", en: "{l} from {m} min", ["l": layerName(s.layer), "m": Int(s.at_min)]))) }
        return r
    }

    private func schemeItems() -> [NSMenuItem] {
        let store = LightingShowStore.shared
        let activeID = store.activeSchemeID
        let showSchemes = store.activeShow?.schemeIDs ?? []
        var r: [NSMenuItem] = []
        if let cat = LSchemeCatalog.shared {
            for id in showSchemes {
                if let s = cat.scheme(id) {
                    r.append(LMenu.item(LSchemeCatalog.name(s), checked: activeID == s.id) {
                        LightingShowStore.shared.selectScheme(s.id)
                    })
                }
            }
            if !r.isEmpty { r.append(LMenu.divider) }
        }
        r.append(LMenu.item(L("light.strip.editShows", en: "Edit Shows…")) {
            LightModel.shared.openEdit(tab: .shows)
        })
        return r
    }
}

/// The ⋯ menu (narrower rows: the autoloop choice): `ellipsis.circle` in the tint.
@MainActor final class LMoreButton: PKView {
    var items: () -> [NSMenuItem] = { [] }
    static var size: CGSize { let s = PKFont.symbol("ellipsis.circle", 13, .regular)?.size ?? CGSize(width: 15, height: 15); return CGSize(width: ceil(s.width), height: ceil(s.height)) }
    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ r: NSRect) { PKDraw.symbol("ellipsis.circle", 13, .regular, color: PKColor.sign, center: CGPoint(x: bounds.midX, y: bounds.midY)) }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    private func open() {
        let m = NSMenu(); m.autoenablesItems = false
        for i in items() { m.addItem(i) }
        m.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 2), in: self)
    }
}

/// Who leads, who is blending in and how far, the layers; Hold (`LightFollowIndicator`). Room for every deck's chip
/// whatever the deck count, so Hold stays put. Its own observation scope (the mix state changes 4×/s while mixing):
/// a change redraws the chips only.
@MainActor final class LFollowChips: PKView {
    private let chipsView = Chips()
    private let hold = LFlatButton()
    private var obs: PKObservation?
    var holdIconOnly = false { didSet { if holdIconOnly != oldValue { refresh(); onResize() } } }
    var isAutoMode = true { didSet { if isAutoMode != oldValue { hold.isHidden = false; setAccessibilityElement(false); chipsView.setAccessibilityElement(isAutoMode) } } }
    var onResize: () -> Void = {}
    static var slotW: CGFloat { CGFloat(min(Lighting.decks, max(4, PerformModel.shared.deckCount))) * 25 - 5 }

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(chipsView); addSubview(hold)
        chipsView.toolTip = L("light.mix.help", en: "The lights follow the mix by themselves. Filled = the deck leading the look; the bar = how far the next track's show is in; a dot = a layer on top. The lead moves when the bass does.")
        hold.help = L("light.mix.hold.help", en: "Hold: keep the lights on the deck that leads now, whatever the mixer does. Press again to follow the mix.")
        hold.a11y = LightMixText.hold
        hold.action = { let m = LightModel.shared; m.setHold(m.mix.hold == nil ? m.mix.lead : nil) }
        refresh()   // laid out at its real size from the first pass
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let m = LightModel.shared
        let s = m.mix
        let n = max(2, min(PerformModel.shared.deckCount, Lighting.decks))
        chipsView.state = Chips.State(n: n, on: m.isOn, mix: s)
        let held = s.hold != nil
        let w0 = hold.idealWidth
        hold.face = .init(title: holdIconOnly ? "" : LightMixText.hold, icon: held ? "pin.fill" : "pin", active: held,
                          enabled: m.isOn && !(s.hold == nil && s.lead == nil))
        if hold.idealWidth != w0 { onResize() }
        // allowsHitTesting / accessibility under Faders
        hold.isHidden = false
    }

    var idealWidth: CGFloat { Self.slotW + 5 + hold.idealWidth }
    override func layout() {
        super.layout()
        place(chipsView, CGRect(x: 0, y: ((bounds.height - 18) / 2).rounded(), width: Self.slotW, height: 18))
        place(hold, CGRect(x: Self.slotW + 5, y: 0, width: hold.idealWidth, height: 22))
    }
    override func hitTest(_ point: NSPoint) -> NSView? { isAutoMode ? super.hitTest(point) : nil }
    override func accessibilityChildren() -> [Any]? { isAutoMode ? super.accessibilityChildren() : [] }

    /// The deck chips, drawn in one view.
    @MainActor final class Chips: PKView {
        struct State: Equatable { var n = 2; var on = false; var mix = LightMixState() }
        var state = State() { didSet { if state != oldValue { needsDisplay = true; setAccessibilityValue(a11y) } } }
        override init(frame: NSRect) {
            super.init(frame: frame)
            setAccessibilityElement(true)
            setAccessibilityRole(.group)
            setAccessibilityLabel(L("light.follow", en: "Follow"))
        }
        required init?(coder: NSCoder) { fatalError() }
        private var a11y: String {
            (0..<state.n).map { performDeckLetter($0) + " " + (LightMixText.tag(state.mix, $0) ?? "") }.joined(separator: ", ")
        }
        override func draw(_ r: NSRect) {
            let s = state.mix
            for d in 0..<state.n {
                let role = state.on ? s.roles[d] : .off
                let c = PKColor.deck(d)
                let rect = CGRect(x: CGFloat(d) * 25, y: 0, width: 20, height: 18)
                if role == .lead { c.setFill(); NSBezierPath(roundedRect: rect, xRadius: 2, yRadius: 2).fill() }
                (role == .off ? PKColor.lineSoft : c.withAlphaComponent(role == .lead ? 1 : 0.6)).setStroke()
                let o = NSBezierPath(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), xRadius: 1.5, yRadius: 1.5); o.lineWidth = 1; o.stroke()
                if role == .second {
                    c.withAlphaComponent(0.8).setFill()
                    CGRect(x: rect.minX, y: rect.maxY - 3, width: 20 * CGFloat(s.blend), height: 3).fill()
                }
                let f = PKFont.label(10)
                let l = performDeckLetter(d)
                let lw = PKFont.width(l, f)
                PKDraw.text(l, f, color: role == .lead ? PKColor.ink : role == .off ? PKColor.faint : c, x: (rect.midX - lw / 2).rounded(.toNearestOrEven), midY: rect.midY)
                if role == .layer {
                    c.setFill()
                    NSBezierPath(ovalIn: CGRect(x: rect.minX + 14, y: rect.maxY - 4 - 12, width: 4, height: 4)).fill()   // bottom-leading + (14, -12)
                }
                if s.pending == d {
                    PKColor.hi.withAlphaComponent(0.9).setStroke()
                    let p = NSBezierPath(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), xRadius: 1.5, yRadius: 1.5); p.lineWidth = 1; p.stroke()
                }
            }
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}


// MARK: - prewarm

/// [aklight2] The first Lighting build in a process paid ~300 ms for the bar and ~100 ms for the deck row: not their
/// own work (a rebuild is ~7 ms) but what they touch first (fonts, SF Symbols, NSSlider / NSPopUpButton, text
/// measuring, view classes). The screen's hidden prewarm (`ShellScreens.prewarm`) runs these atoms one per
/// main-thread pass before it builds the bar and the deck row in stages, so no pass is long. No engine work: the
/// colour sets aren't loaded and USB devices aren't scanned while the bar is built hidden.
@MainActor enum LightPrewarm {
    /// True while the screen builds hidden (its bar skips engine calls; the visit does them).
    static var running = false
    /// UI QA: what each atom cost (ms).
    static var log: [(String, Double)] = []
    private static var next = 0
    private static var warmPopUp: LPopUpButton?

    private static let atoms: [(String, @MainActor () -> Void)] = {
        var a: [(String, @MainActor () -> Void)] = []
        a.append(("models", { _ = LightModel.shared; _ = LightEnergy.shared }))
        a.append(("colour sets", { _ = LColorSets.shared }))
        for sz: CGFloat in [8, 8.5, 9, 10, 10.5, 11] { a.append(("label \(sz)", { _ = PKFont.label(sz); _ = PKFont.width("ABC", PKFont.label(sz), kern: 1) })) }
        for sz: CGFloat in [11, 12] { a.append(("body \(sz)", { _ = PKFont.width("Abc", PKFont.body(sz)); _ = PKFont.width("Abc", PKFont.body(sz, .semibold)) })) }
        a.append(("display", { _ = PKFont.width("A", PKFont.display(13)) }))
        a.append(("mono", { _ = PKFont.liveWidth("120.0", LiveFont.mono(12)); _ = PKFont.liveWidth("100%", LiveFont.mono(10.5)) }))
        a.append(("system", { _ = ("Set clock" as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: NSFont.systemFontSize)]) }))
        for n in ["moon.fill", "chart.line.uptrend.xyaxis", "lamp.ceiling", "pause.rectangle", "pin", "pin.fill", "ellipsis.circle",
                  "chevron.down", "light.beacon.max.fill", "cable.connector", "clock", "play.fill", "pause.fill", "sparkles"] {
            a.append(("symbol \(n)", { _ = PKFont.symbol(n, 10, .regular); _ = PKFont.symbol(n, 10) }))
        }
        a.append(("slider", { _ = LightSlider.make(tint: .white) }))
        a.append(("appearance", { _ = NSAppearance(named: .darkAqua) }))
        a.append(("pop-up cell", { _ = NSPopUpButtonCell(textCell: "", pullsDown: true) }))
        a.append(("pop-up make", { warmPopUp = LPopUp.make() }))
        a.append(("pop-up menu", { warmPopUp?.menu?.addItem(NSMenuItem()) }))
        a.append(("pop-up title", { if let p = warmPopUp { LPopUp.update(p, title: "None") { [] } } }))
        a.append(("pop-up size", { if let p = warmPopUp { _ = LPopUp.size(p) } }))
        a.append(("pop-up draw", {
            guard let p = warmPopUp else { return }
            p.frame = CGRect(origin: .zero, size: LPopUp.size(p))
            if let r = p.bitmapImageRepForCachingDisplay(in: p.bounds) { p.cacheDisplay(in: p.bounds, to: r) }
            warmPopUp = nil
        }))
        a.append(("pop-up width", { _ = LPopUp.width(title: "Set clock"); _ = LPopUp.width(symbol: "clock") }))
        a.append(("segmented", { _ = LSegmented(["Off", "Lounge", "Peak"]).idealWidth }))
        a.append(("menu label", { let l = LMenuLabel(); l.title = "Scheme"; _ = l.idealWidth }))
        a.append(("live label", { _ = PerformLiveLabel(font: LiveFont.mono(12), align: .left) }))
        a.append(("key", { _ = PKKey() }))
        a.append(("wave", { _ = PerformWaveView(kind: .overview, deck: 0) }))
        a.append(("rig strip", { _ = LightRigStripView(frame: .zero) }))
        a.append(("menu", { _ = LMenu.item("x") {}; _ = NSMenu() }))
        a.append(("drag types", { NSView().registerForDraggedTypes([TrackDrag.pasteboardType]) }))
        a.append(("fader draw", { draw(LightSlider.make(tint: .white), CGSize(width: 80, height: 15)) }))
        a.append(("key draw", { let k = PKKey(); var f = k.face; f.title = "CUE"; f.heroKey = true; k.face = f; draw(k, CGSize(width: 36, height: 22)) }))
        a.append(("live label draw", { let l = PerformLiveLabel(font: LiveFont.mono(12), align: .left); l.stringValue = "120.0"; draw(l, CGSize(width: 40, height: 16)) }))
        a.append(("label draw", { draw(PKLabel("TEMPO", font: PKFont.label(8.5), color: PKColor.muted, kern: 1.4), CGSize(width: 40, height: 12)) }))
        a.append(("role tag", { draw(LightRoleTagView(deck: 0), CGSize(width: 30, height: 12)) }))
        a.append(("strip button", { draw(LightStripButton(), CGSize(width: 60, height: 12)) }))
        a.append(("title hit", { _ = LightTitleHit() }))
        return a
    }()

    private static func draw(_ v: NSView, _ size: CGSize) {
        v.frame = CGRect(origin: .zero, size: size)
        v.layoutSubtreeIfNeeded()
        if let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) { v.cacheDisplay(in: v.bounds, to: r) }
    }
    /// Realizes (and +initializes) the bar's and the deck row's view classes without making any.
    static func classes() {
        let all: [NSView.Type] = [LEnergyBox.self, LViewSwitch.self, LColourSetBox.self, LOutputBox.self, LPadsBox.self, LMixBox.self,
                                  LFollowChips.self, LFlatButton.self, LPadButton.self, LBuildButton.self, LMenuLabel.self, LSwatchStrip.self,
                                  LPaletteBarButton.self, LNewPairBarButton.self, LMoreButton.self, LSegmented.self, LightFaderView.self, LightMiniDeckView.self,
                                  LightDeckStripView.self, LightRoleTagView.self, LightStripButton.self, LightTitleHit.self,
                                  LightDeckRowView.self, LightControlBarView.self, LPopUpButton.self]
        for c in all { _ = c.instancesRespond(to: #selector(NSView.layout)) }
    }

    /// The fonts (and sizes) the bar and the deck row draw with.
    static func fonts() -> [NSFont] {
        var f: [NSFont] = []
        for sz: CGFloat in [8, 8.5, 9, 10, 10.5, 11] { f.append(PKFont.label(sz)) }
        for sz: CGFloat in [11, 12] { f.append(PKFont.body(sz)); f.append(PKFont.body(sz, .semibold)) }
        f.append(PKFont.display(13)); f.append(LiveFont.mono(10.5)); f.append(LiveFont.mono(12))
        f.append(.systemFont(ofSize: NSFont.systemFontSize))
        return f
    }
    /// Rasterizes every glyph the bar and deck row show, in each of their fonts, into a throwaway bitmap: CoreText's
    /// glyph caches are process-wide, so the first draw on the main thread finds them warm. Thread-safe (CoreGraphics
    /// only); the app runs it off the main thread at launch.
    nonisolated static func rasterize(_ fonts: [NSFont]) {
        let text = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 .,:;·%-+−±()'’/…⋯✓"
        guard let ctx = CGContext(data: nil, width: 1600, height: 40, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
        ctx.scaleBy(x: 2, y: 2)
        for f in fonts {
            for k: CGFloat in [0, 1, 1.2, 1.4] {
                let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: f, .kern: k, .foregroundColor: NSColor.white]))
                ctx.textPosition = CGPoint(x: 0, y: 4)
                CTLineDraw(line, ctx)
            }
        }
    }
    /// At launch: the glyphs off the main thread (nothing on it but making the font objects, already cached).
    static func atLaunch() {
        nonisolated(unsafe) let f = fonts()
        DispatchQueue.global(qos: .utility).async { rasterize(f) }
    }

    /// Runs the next atom; false when all have run.
    static func step() -> Bool {
        guard next < atoms.count else { return false }
        let t0 = CACurrentMediaTime()
        atoms[next].1()
        log.append((atoms[next].0, (CACurrentMediaTime() - t0) * 1000))
        next += 1
        return true
    }
}
