import AppKit
import SummitUI
import SwiftUI

/// [aklight] The Lighting screen's stage in AppKit: the Metal stage view (`VizStageView`) placed directly, the control
/// strip and the overlays as small SwiftUI leaves at their own (intrinsic) size, positioned by frames. Resizing the
/// stage (the side panel's divider, the window) moves frames and resizes the Metal layer; no SwiftUI layout runs.
/// Same look and behaviour as `LightStageArea` + `VizStageScreen` (the SwiftUI composition, still used by
/// `LightScreen` and the pop-out window).
@MainActor final class LightStageView: NSView {
    private let wrap: (AnyView) -> AnyView
    let controls = LightStageControls()
    private var m: LightModel { LightModel.shared }

    private let strip = LFlippedView()
    private let stripLine = ShellLine()
    private let canvas = LFlippedView()
    private var stage: VizStageView?
    private var stageKey: String?
    private lazy var demo = VizDemoSource(venue: .active)   // made with the canvas (its own pass)
    private var demoRig = LightModel.shared.rigRevision

    // The strip's venue and controls (AppKit).
    private var stripView: LStageStripView?
    // Overlays.
    private var empty: KeptHostingView?
    private var dark: LLeafHost?
    private var countdown: LLeafHost?
    private let dim = LDimView()
    private var offCard: LOffCardView?
    private var hint: LLeafHost?
    private var popOut: LLeafHost?
    private var poppedOut: KeptHostingView?

    private var observation: ShellObservation?
    private var defaultsToken: NSObjectProtocol?

    override var isFlipped: Bool { true }

    init(wrap: @escaping (AnyView) -> AnyView) {
        self.wrap = wrap
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        strip.wantsLayer = true
        strip.layer?.backgroundColor = NSTokens.bg.cgColor
        canvas.wantsLayer = true
        canvas.layer?.backgroundColor = NSColor.black.cgColor
        addSubview(canvas)
        addSubview(strip)
        addSubview(stripLine)
        addSubview(dim)
        dim.isHidden = true
    }

    /// The stage's parts, one per main-thread pass (each a few ms; the screen's prebuild runs while decks may play).
    /// Until the last ("stage canvas") the stage shows black.
    var buildSteps: [(String, @MainActor (LightStageView) -> Void)] {
        let c = controls
        var a: [(String, @MainActor (LightStageView) -> Void)] = [
            ("stage strip", { s in let v = LStageStripView(controls: c); s.strip.addSubview(v); s.stripView = v; s.needsLayout = true }),
            ("stage dark", { s in s.dark = s.leaf(LStageDarkText(), in: s); s.dark?.passThrough = true }),
            ("stage countdown", { s in s.countdown = s.leaf(LightBuildCountdown(), in: s); s.countdown?.passThrough = true }),
            ("stage off card", { s in
                let v = LOffCardView(); s.addSubview(v); s.offCard = v; s.needsLayout = true
                s.offCard?.isHidden = s.m.isOn
                s.dim.isHidden = s.m.isOn
            }),
            ("stage hint", { s in s.hint = s.leaf(LSpatialBarsHint(), in: s) }),
        ]
        if !LightModel.isSnapshot { a.append(("stage pop-out", { s in s.popOut = s.leaf(ShellPopOutButton(kind: .visualizer), in: s) })) }
        a.append(("stage demo", { s in _ = s.demo }))   // the demo venue's scene (its own pass)
        a.append(("stage canvas", { s in s.startObserving() }))
        return a
    }

    /// [aklight] The screen left / came back: the 3D canvas stops (hidden) while the screen is away, also when the
    /// screen is only veiled (SUMMIT_SOFT_HIDE: alpha 0, its Metal view would otherwise keep rendering).
    func setActive(_ on: Bool) {
        guard KeptScreensHost.Container.softHide, canvas.isHidden == on else { return }
        canvas.isHidden = !on
    }

    /// Builds everything at once (the SwiftUI-free callers and tests that need the stage now).
    func buildAll() { for (_, f) in buildSteps { f(self) } }

    private func startObserving() {
        guard observation == nil else { return }
        let t0 = CACurrentMediaTime()
        observation = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.m.isOn; _ = self.m.liveSource
            _ = self.m.rigRevision   // [rig]
            _ = ShellWindows.shared?.entry(kind: .visualizer)
            _ = self.controls.preset; _ = self.controls.haze
        }, apply: { [weak self] in
            let tu = CACurrentMediaTime()
            self?.update()
            if LightScreenView.diag { LightScreenView.buildMs.append(("stage canvas: update", (CACurrentMediaTime() - tu) * 1000)) }
        })
        if LightScreenView.diag { LightScreenView.buildMs.append(("stage canvas: observe", (CACurrentMediaTime() - t0) * 1000)) }
        defaultsToken = MainDefaults.observe { [weak self] in self?.sideChanged() }   // [int] any thread may write defaults
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { if let defaultsToken { NotificationCenter.default.removeObserver(defaultsToken) } }

    private func leaf(_ v: some View, in parent: NSView) -> LLeafHost {
        let h = LLeafHost(rootView: wrap(AnyView(v)))
        h.sizingOptions = [.intrinsicContentSize]
        h.safeAreaRegions = []
        h.autoresizingMask = []
        h.onSize = { [weak self] in self?.needsLayout = true }
        parent.addSubview(h)
        return h
    }

    private var side: String { UserDefaults.standard.string(forKey: "light.side") ?? "tracks" }
    private var lastSide: String?
    private func sideChanged() {
        let s = side
        guard s != lastSide else { return }
        lastSide = s
        update()
    }

    // MARK: state → views

    private var onShown: Bool?
    private func update() {
        // [r33] Lighting switched on or off: the bar's buttons answer first, the stage (a new canvas) a frame later.
        if RowStage.live, window != nil, let was = onShown, was != m.isOn {
            onShown = m.isOn
            ShellRunLoop.after(0.012) { [weak self] in self?.update() }
            return
        }
        onShown = m.isOn
        lastSide = side
        let popped = ShellWindows.shared?.isOpen(.visualizer) == true
        let px = LightPixelModel.shared
        if m.rigRevision != demoRig { demoRig = m.rigRevision; demo = VizDemoSource(venue: .active) }   // [spatial][rig] demo on the rig's venue
        let source: LightingFrameSource? = popped ? nil : (m.liveSource ?? (side == "pixels" ? px.stage : demo))
        let key = m.isOn ? "live" : side == "pixels" ? "pixels" : "demo\(m.rigRevision)"
        let maxFPS: Float? = m.isOn || side == "pixels" ? nil : 12   // [uifix] lighting off: a slow demo, not 120 fps

        if let source {
            // [r34] Demo ↔ live ↔ pixels: the same canvas with another source. A new one had AppKit build the window's layer
            // tree again, and made a Metal layer, in the frame that switched lighting on.
            if let v = stage, key != stageKey {
                stageKey = key
                v.source = source
                v.setPreset(controls.current.pose, animated: false)
            }
            if stage == nil {
                let tv = CACurrentMediaTime()
                let v = VizStageView(source: source, offscreen: LightModel.isSnapshot)
                if LightScreenView.diag { LightScreenView.buildMs.append(("stage canvas: view init", (CACurrentMediaTime() - tv) * 1000)) }
                v.snapshotTime = LightModel.isSnapshot ? 12 : nil
                v.setHaze(controls.haze.rawValue)
                v.setPreset(controls.current.pose, animated: false)
                v.frameRateCap = maxFPS
                v.onPresetKey = { [weak self] p in self?.controls.preset = VizPreset(pose: p) ?? .foh }
                v.frame = canvas.bounds
                let ta = CACurrentMediaTime()
                canvas.addSubview(v)
                if LightScreenView.diag { LightScreenView.buildMs.append(("stage canvas: add", (CACurrentMediaTime() - ta) * 1000)) }
                controls.handle.view = v
                stage = v
                stageKey = key
            }
            if let v = stage {
                if v.source !== source { v.source = source }
                if v.preset != controls.current.pose { v.setPreset(controls.current.pose) }
                if v.hazeLevel != controls.haze.rawValue { v.setHaze(controls.haze.rawValue) }
                if v.frameRateCap != maxFPS { v.frameRateCap = maxFPS }
            }
            empty?.isHidden = true
        } else {
            if let old = stage { old.source = nil; old.removeFromSuperview(); stage = nil; stageKey = nil }
            if empty == nil {
                let h = KeptHostingView(rootView: wrap(AnyView(
                    EmptyState(L("viz.off.title", en: "Lighting is off"), symbol: "light.beacon.max",
                               message: L("viz.off.msg", en: "Turn Lighting on to see the stage. Nothing runs while it's off."))
                        .frame(maxWidth: .infinity, maxHeight: .infinity))))
                h.sizingOptions = []; h.safeAreaRegions = []
                canvas.addSubview(h)
                empty = h
            }
            empty?.isHidden = false
        }
        let venue = source?.venue
        if controls.venueName != venue?.name { controls.venueName = venue?.name }
        if controls.fixtures != (venue?.fixtures.count ?? 0) { controls.fixtures = venue?.fixtures.count ?? 0 }
        controls.showStats = m.isOn
        controls.offscreen = LightModel.isSnapshot

        // [r33] A frame after the bar's buttons: showing or hiding a view has AppKit build the window's layer tree again.
        let notice = { [weak self] in
            guard let self else { return }
            let hide = self.m.isOn
            if self.dim.isHidden != (hide || self.offCard == nil) { self.dim.isHidden = hide || self.offCard == nil }
            if let c = self.offCard, c.isHidden != hide { c.isHidden = hide }
        }
        if RowStage.live, window != nil, offCard.map({ $0.isHidden != m.isOn }) == true { ShellRunLoop.after(0.012) { notice() } } else { notice() }
        if popped {
            if poppedOut == nil {
                let h = KeptHostingView(rootView: wrap(AnyView(ShellPoppedOut(kind: .visualizer))))
                h.sizingOptions = []; h.safeAreaRegions = []
                addSubview(h)
                poppedOut = h
            }
            poppedOut?.isHidden = false
        } else { poppedOut?.isHidden = true }
        needsLayout = true
    }

    // MARK: layout

    /// [rig] "No signal to the lights": over the bottom of the picture, so nothing moves when it comes and goes.
    private lazy var notice: LightOutputNotice = {
        let n = LightOutputNotice(frame: .zero)
        n.uiAnchor("light.notice", fit: false)
        addSubview(n)
        return n
    }()

    static let stripHeight: CGFloat = 38

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height
        func set(_ v: NSView?, _ r: CGRect) { if let v, v.frame != r { v.frame = r } }
        let sh = Self.stripHeight
        set(strip, CGRect(x: 0, y: 0, width: W, height: sh))
        set(stripLine, CGRect(x: 0, y: sh, width: W, height: 1))
        set(canvas, CGRect(x: 0, y: sh + 1, width: W, height: max(0, H - sh - 1)))
        set(stage, canvas.bounds)
        set(empty, canvas.bounds)

        set(stripView, strip.bounds)
        layoutOverlays(W, H)
        set(notice, CGRect(x: 0, y: H - LightOutputNotice.height, width: W, height: LightOutputNotice.height))
    }

    private func layoutOverlays(_ W: CGFloat, _ H: CGFloat) {
        func set(_ v: NSView?, _ r: CGRect) { if let v, v.frame != r { v.frame = r } }
        let sh = Self.stripHeight
        // Overlays (over the strip too, as the SwiftUI ZStack was).
        let top = sh + Tokens.s2
        let ds = dark?.intrinsicContentSize ?? .zero
        set(dark, CGRect(x: Tokens.s3, y: top, width: ds.width, height: ds.height))
        if let p = popOut {
            let ps = p.intrinsicContentSize
            set(p, CGRect(x: W - Tokens.s3 - ps.width, y: top, width: ps.width, height: ps.height))
        }
        let cs = countdown?.intrinsicContentSize ?? .zero
        set(countdown, CGRect(x: ((W - cs.width) / 2).rounded(), y: H - cs.height, width: cs.width, height: cs.height))
        set(dim, bounds)
        let os = offCard?.intrinsicContentSize ?? .zero
        set(offCard, CGRect(x: ((W - os.width) / 2).rounded(), y: ((H - os.height) / 2).rounded(), width: os.width, height: os.height))
        let hs = hint?.intrinsicContentSize ?? .zero
        set(hint, CGRect(x: 0, y: H - hs.height, width: min(hs.width, W), height: hs.height))
        set(poppedOut, bounds)
    }
}

/// [aklight] A SwiftUI leaf at its own size: tells its owner when that size changes (the owner places it).
final class LLeafHost: NSHostingView<AnyView> {
    var onSize: (() -> Void)?
    /// Never takes a click (a label over the stage).
    var passThrough = false
    override func hitTest(_ point: NSPoint) -> NSView? { passThrough ? nil : super.hitTest(point) }
    override func invalidateIntrinsicContentSize() {
        super.invalidateIntrinsicContentSize()
        onSize?()
        // Also on the next pass: an invalidation inside the window's layout pass can miss that pass.
        ShellRunLoop.next { [weak self] in self?.onSize?() }
    }
    /// The content's size and the frame disagree after a layout (a change the owner didn't hear of): ask again.
    override func layout() {
        super.layout()
        let s = intrinsicContentSize
        if s.width >= 0, s.height >= 0, abs(s.width - frame.width) > 0.5 || abs(s.height - frame.height) > 0.5, frame.minX > -10000 {
            ShellRunLoop.next { [weak self] in self?.onSize?() }
        }
    }
}

/// The off overlay's dimming: takes the clicks it covers (the SwiftUI overlay did).
final class LDimView: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
    }
    required init?(coder: NSCoder) { fatalError() }
    override func mouseDown(with event: NSEvent) {}
    override func rightMouseDown(with event: NSEvent) {}
    override func scrollWheel(with event: NSEvent) {}
}

/// [aklight] The stage strip's state, shared by its SwiftUI leaves and the AppKit stage.
@MainActor @Observable final class LightStageControls {
    var preset: VizPreset? = nil
    var haze: VizHaze = .medium
    var venueName: String?
    var fixtures = 0
    var showStats = true
    var offscreen = false
    @ObservationIgnored let handle = VizStageHandle()
    var current: VizPreset { preset ?? .foh }
}

/// Why the rig is dark (lighting on): under the strip, top left.
struct LStageDarkText: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if m.isOn, let why = m.darkText {
            Label(why, systemImage: "moon.zzz").font(Typo.small).foregroundStyle(Tokens.muted)
                .fixedSize()
                .allowsHitTesting(false)
        }
    }
}

// MARK: - the strip in AppKit

/// [aklight] The stage strip (was `LStageVenue` + `LStageStripControls`, two SwiftUI pairs: full and compact): the
/// venue's name and fixture count on the left; camera presets, Plan, haze and the frame stats on the right. The
/// compact form (no fixture count, haze as a menu, no stats) when the full one doesn't fit inside the 16 pt margins,
/// as ViewThatFits chose. Same fonts, colours, spacing and controls (aklight2's LSegmented / LFlatButton).
@MainActor final class LStageStripView: PKView {
    private let controls: LightStageControls
    private let name = PKLabel("", font: PKFont.label(11), color: PKColor.text, kern: 1.4)
    private let fixtures = PKLabel("", font: PKFont.body(11), color: PKColor.muted)
    private let camera = LSegmented([VizPreset.foh, .top, .dj, .side].map(\.title))
    private let plan = LFlatButton()
    private let rule = PKHairline()
    private let hazeLabel = PKLabel(L("viz.haze", en: "Haze").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.4)
    private let haze = LSegmented(VizHaze.allCases.map(\.title))
    private let hazeMenu = LHazeMenuButton()
    private let stats: VizStatsLabel.View
    private var obs: PKObservation?
    /// The compact form is shown (UI QA).
    private(set) var compact = false

    init(controls: LightStageControls) {
        self.controls = controls
        stats = VizStatsLabel.View(handle: controls.handle)
        super.init(frame: .zero)
        camera.toolTip = L("viz.cam.help", en: "Camera: drag to orbit, scroll to pan, pinch to zoom, double-click to reset (keys 1–4)")
        camera.setAccessibilityLabel(L("viz.cam", en: "Camera"))
        camera.onPick = { [weak self] k in self?.controls.preset = [VizPreset.foh, .top, .dj, .side][k] }
        plan.help = L("viz.plan.help", en: "Flat plan view for programming (P)")
        plan.action = { [weak self] in guard let c = self?.controls else { return }; c.preset = c.current == .plan ? .foh : .plan }
        haze.setAccessibilityLabel(L("viz.haze", en: "Haze"))
        haze.onPick = { [weak self] k in self?.controls.haze = VizHaze.allCases[k] }
        hazeMenu.toolTip = L("viz.haze.help", en: "Haze in the room (changes the preview only)")
        hazeMenu.items = { [weak self] in
            guard let c = self?.controls else { return [] }
            return VizHaze.allCases.map { h in LMenu.item(h.title, checked: h == c.haze) { c.haze = h } }
        }
        name.passThrough = true
        camera.trailing = 0; haze.trailing = -0.5   // measured against the SwiftUI strip (built at its final size, 100 % crops)
        plan.widthAdjust = -1.5; plan.gapAdjust = 1.5
        for v in [name, fixtures, camera, plan, rule, hazeLabel, haze, hazeMenu, stats] as [NSView] { addSubview(v) }
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let c = controls
        let cur = c.current
        name.set((c.venueName ?? "").uppercased())
        fixtures.set(L("viz.fixtures", en: "{n} fixtures", ["n": c.fixtures]))
        camera.selected = [VizPreset.foh, .top, .dj, .side].firstIndex(of: cur == .plan ? .foh : cur) ?? 0
        camera.alphaValue = cur == .plan ? 0.45 : 1
        plan.face = LFlatButton.Face(title: VizPreset.plan.title, icon: "square.grid.3x3", kind: .outline, active: cur == .plan)
        haze.selected = VizHaze.allCases.firstIndex(of: c.haze) ?? 0
        hazeMenu.title = L("viz.haze", en: "Haze") + " · " + c.haze.title
        hazeMenu.setAccessibilityLabel(L("viz.haze", en: "Haze"))
        needsLayout = true
    }

    private var hasVenue: Bool { controls.venueName != nil }
    private var statsOn: Bool { controls.showStats && !controls.offscreen }
    private func tracked(_ l: PKLabel) -> CGFloat { l.ideal.width }
    /// "HAZE" and its gap, 0.5 pt less than its label's ideal (measured against the SwiftUI strip).
    private var hazeLabelW: CGFloat { tracked(hazeLabel) - 0.5 }
    /// The venue's width (full: name and fixture count).
    private func venueWidth(_ compact: Bool) -> CGFloat {
        guard hasVenue else { return 0 }
        return tracked(name) + (compact ? 0 : Tokens.s3 + fixtures.ideal.width)
    }
    /// The controls' width.
    private func rightWidth(_ compact: Bool) -> CGFloat {
        let sp = Tokens.s3
        var w = camera.idealWidth + sp + plan.idealWidth + sp + 1 + sp
        w += compact ? hazeMenu.idealWidth : hazeLabelW + sp + haze.idealWidth
        if statsOn && !compact { w += sp + 92 }
        return w
    }

    override func layout() {
        super.layout()
        let W = bounds.width, mid = bounds.height / 2
        let room = W - 2 * Tokens.s4
        // [aklight] Each x on the device-pixel grid from the width alone (as SwiftUI places views): the same at any
        // size history (built at its final size, or resized into it).
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        func r(_ x: CGFloat) -> CGFloat { (x * scale).rounded() / scale }
        let vf = venueWidth(false), rf = rightWidth(false)
        compact = !(vf + (vf > 0 ? Tokens.s3 + Tokens.s2 + Tokens.s3 : Tokens.s2) + rf <= room)
        let sp = Tokens.s3
        // Venue.
        show(name, hasVenue); show(fixtures, hasVenue && !compact)
        var x = Tokens.s4
        if hasVenue {
            name.place(in: CGRect(x: r(x), y: 0, width: tracked(name), height: bounds.height)); x += tracked(name) + sp
            if !compact { fixtures.place(in: CGRect(x: r(x - 0.5), y: 0, width: fixtures.ideal.width, height: bounds.height)) }
        }
        // Controls, right-aligned.
        x = W - Tokens.s4 - rightWidth(compact)
        place(camera, CGRect(x: r(x), y: (mid - 11).rounded(), width: camera.idealWidth, height: 22)); x += camera.idealWidth + sp
        place(plan, CGRect(x: r(x), y: (mid - 11).rounded(), width: plan.idealWidth, height: 22)); x += plan.idealWidth + sp
        place(rule, CGRect(x: r(x), y: (mid - 8).rounded(), width: 1, height: 16)); x += 1 + sp
        show(hazeMenu, compact); show(hazeLabel, !compact); show(haze, !compact)
        if compact {
            place(hazeMenu, CGRect(x: r(x), y: (mid - 11).rounded(), width: hazeMenu.idealWidth, height: 22)); x += hazeMenu.idealWidth
        } else {
            hazeLabel.place(in: CGRect(x: r(x), y: 0, width: hazeLabelW, height: bounds.height)); x += hazeLabelW + sp
            place(haze, CGRect(x: r(x), y: (mid - 11).rounded(), width: haze.idealWidth, height: 22)); x += haze.idealWidth
        }
        show(stats, statsOn && !compact)
        if statsOn && !compact { place(stats, CGRect(x: r(x + sp), y: (mid - 7).rounded(), width: 92, height: 14)) }
    }
}

/// The compact haze control: "HAZE · MEDIUM ⌄" in a 1 pt tube outline (the SwiftUI Menu label's look), a native
/// menu under it on click.
@MainActor final class LHazeMenuButton: PKView {
    var title = "" { didSet { if title != oldValue { needsDisplay = true; setAccessibilityValue(title) } } }
    var items: () -> [NSMenuItem] = { [] }
    private let font = PKFont.label(10)

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var chevronW: CGFloat { PKFont.symbol("chevron.down", 8, .semibold)?.size.width ?? 8 }
    var idealWidth: CGFloat { ceil(PKFont.width(title.uppercased(), font, kern: 1.4) + 1.4 + 4 + chevronW) + 16 }

    override func draw(_ r: NSRect) {
        let b = bounds
        PKColor.tube.withAlphaComponent(0.32).setStroke()
        let o = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5); o.lineWidth = 1; o.stroke()
        let tw = PKFont.width(title.uppercased(), font, kern: 1.4) + 1.4
        PKDraw.text(title.uppercased(), font, color: PKColor.muted, kern: 1.4, x: 8, midY: b.midY)
        PKDraw.symbol("chevron.down", 8, .semibold, color: PKColor.muted, center: CGPoint(x: 8 + tw + 4 + chevronW / 2, y: b.midY))
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    private func open() {
        let m = NSMenu(); m.autoenablesItems = false
        for i in items() { m.addItem(i) }
        m.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 2), in: self)
    }
}

// MARK: - the Off card in AppKit

/// [aklight] `LightOffCard` in AppKit (one view, drawn): the slashed bulb, "Lighting is off · this is a demo preview",
/// the two-line explanation (centred, up to 420 pt) and the primary "Turn Lighting On" button; 452 pt wide, 16 pt
/// padding, 12 pt between the parts, as the SwiftUI card. Its first show costs no SwiftUI layout (5–9 ms before).
@MainActor final class LOffCardView: PKView {
    static let width: CGFloat = 452
    private let titleText = L("light.offOverlay", en: "Lighting is off · this is a demo preview")
    private var subText: String {
        LightModel.keptOff ? L("light.offOverlay.kept", en: "You turned it off, so it stays off until you turn it on. Then your tracks' shows, builds and colors follow the decks.")
            : L("light.offOverlay.sub", en: "Turn it on to see your tracks' shows, builds and colors follow the decks. Playing a track here turns it on too.")
    }
    private let buttonText = L("light.turnOn", en: "Turn Lighting On")
    private let titleFont = PKFont.body(15, .medium), subFont = PKFont.body(11), buttonFont = PKFont.label(11)
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var pressed = false { didSet { if pressed != oldValue { needsDisplay = true } } }
    private var obs: PKObservation?
    private var starting = false { didSet { if starting != oldValue { needsDisplay = true } } }
    /// Vertical nudges matched against the SwiftUI card (pixel diff).
    static var tune = (icon: CGFloat(0), title: CGFloat(0), sub: CGFloat(0), button: CGFloat(0), gap: CGFloat(8))

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(false)
        obs = PKObservation { [weak self] in self?.starting = LightModel.shared.starting }
    }
    required init?(coder: NSCoder) { fatalError() }

    private var icon: NSImage? { PKFont.symbol("lightbulb.slash", 26, .light) }
    private var subAttr: NSAttributedString {
        let p = NSMutableParagraphStyle(); p.alignment = .center
        return NSAttributedString(string: subText, attributes: [.font: subFont, .foregroundColor: PKColor.text, .paragraphStyle: p])
    }
    private var subSize: CGSize {
        let r = subAttr.boundingRect(with: CGSize(width: 420, height: 1000), options: [.usesLineFragmentOrigin])
        return CGSize(width: ceil(r.width), height: ceil(r.height))
    }
    private var buttonLabelWidth: CGFloat {
        (PKFont.symbol("power", 11, .semibold)?.size.width ?? 11) + Self.tune.gap + PKFont.width(buttonText.uppercased(), buttonFont, kern: 1.6)
    }
    private var buttonSize: CGSize { CGSize(width: ceil(buttonLabelWidth) + 24 - 1, height: 28) }   // -1: measured against the SwiftUI card
    private var parts: [CGFloat] {
        [icon?.size.height ?? 26, PKFont.lineHeight(titleFont), subSize.height, buttonSize.height]
    }
    override var intrinsicContentSize: NSSize {
        NSSize(width: Self.width, height: ceil(parts.reduce(0, +) + 3 * Tokens.s3 + 2 * Tokens.s4))
    }
    private var buttonRect: CGRect {
        let b = buttonSize
        let y = Tokens.s4 + parts[0] + parts[1] + parts[2] + 3 * Tokens.s3 + Self.tune.button
        return CGRect(x: ((bounds.width - b.width) / 2).rounded(), y: y, width: b.width, height: b.height)
    }
    override var isFlipped: Bool { true }

    override func draw(_ r: NSRect) {
        let W = bounds.width
        var y = Tokens.s4
        if let i = icon {
            PKDraw.symbol("lightbulb.slash", 26, .light, color: PKColor.muted, center: CGPoint(x: W / 2, y: y + i.size.height / 2 + Self.tune.icon))
            y += i.size.height + Tokens.s3
        }
        let tw = PKFont.width(titleText, titleFont), th = PKFont.lineHeight(titleFont)
        PKDraw.text(titleText, titleFont, color: PKColor.hi, x: ((W - tw) / 2).rounded(), midY: y + th / 2 + Self.tune.title)
        y += th + Tokens.s3
        let ss = subSize
        subAttr.draw(with: CGRect(x: ((W - 420) / 2).rounded(), y: y + Self.tune.sub, width: 420, height: ss.height), options: [.usesLineFragmentOrigin])
        // The primary button.
        let b = buttonRect
        let fill = pressed ? PKColor.sign.withAlphaComponent(0.7) : hover ? PKColor.sign.withAlphaComponent(0.85) : PKColor.sign
        NSGraphicsContext.saveGraphicsState()
        if starting { NSGraphicsContext.current?.cgContext.setAlpha(0.4) }
        fill.setFill(); NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius).fill()
        var x = b.minX + 12
        if let p = PKFont.symbol("power", 11, .semibold) {
            PKDraw.symbol("power", 11, .semibold, color: .white, center: CGPoint(x: x + p.size.width / 2, y: b.midY))
            x += p.size.width + Self.tune.gap
        }
        PKDraw.text(buttonText.uppercased(), buttonFont, color: .white, kern: 1.6, x: x, midY: b.midY)
        NSGraphicsContext.restoreGraphicsState()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let p = convert(point, from: superview)
        return buttonRect.contains(p) ? self : nil
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { if !starting { pressed = true } }
    override func mouseDragged(with e: NSEvent) { if !starting { pressed = buttonRect.contains(convert(e.locationInWindow, from: nil)) } }
    override func mouseUp(with e: NSEvent) {
        let inside = buttonRect.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if inside, !starting { LightModel.shared.turnOn() }
    }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseMoved(with e: NSEvent) { hover = buttonRect.contains(convert(e.locationInWindow, from: nil)) }
    override func mouseEntered(with e: NSEvent) { hover = buttonRect.contains(convert(e.locationInWindow, from: nil)) }
    override func mouseExited(with e: NSEvent) { hover = false }

    // Accessibility: the button is the one element.
    override func accessibilityChildren() -> [Any]? { [button] }
    private lazy var button: NSAccessibilityElement = {
        let e = NSAccessibilityElement()
        e.setAccessibilityRole(.button)
        e.setAccessibilityLabel(buttonText)
        e.setAccessibilityParent(self)
        return e
    }()
    override func layout() {
        super.layout()
        button.setAccessibilityFrameInParentSpace(buttonRect)
    }
}
