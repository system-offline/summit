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
    private var demoBars = LightPixelModel.shared.pixelBars

    // Strip leaves (both variants; the one that fits is placed, the other hidden).
    private var venueFull: LLeafHost?
    private var venueCompact: LLeafHost?
    private var rightFull: LLeafHost?
    private var rightCompact: LLeafHost?
    // Overlays.
    private var empty: KeptHostingView?
    private var dark: LLeafHost?
    private var countdown: LLeafHost?
    private let dim = LDimView()
    private var offCard: LLeafHost?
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
            ("stage venue", { s in s.venueFull = s.leaf(LStageVenue(controls: c, compact: false), in: s.strip) }),
            ("stage venue·", { s in s.venueCompact = s.leaf(LStageVenue(controls: c, compact: true), in: s.strip); s.venueCompact?.isHidden = true }),
            ("stage strip", { s in s.rightFull = s.leaf(LStageStripControls(controls: c, compact: false), in: s.strip) }),
            ("stage strip·", { s in s.rightCompact = s.leaf(LStageStripControls(controls: c, compact: true), in: s.strip); s.rightCompact?.isHidden = true }),
            ("stage dark", { s in s.dark = s.leaf(LStageDarkText(), in: s); s.dark?.passThrough = true }),
            ("stage countdown", { s in s.countdown = s.leaf(LightBuildCountdown(), in: s); s.countdown?.passThrough = true }),
            ("stage off card", { s in
                s.offCard = s.leaf(LightOffCard().frame(width: 452), in: s)
                s.offCard?.isHidden = s.m.isOn
                s.dim.isHidden = s.m.isOn
            }),
            ("stage hint", { s in s.hint = s.leaf(LSpatialBarsHint(), in: s) }),
        ]
        if !LightModel.isSnapshot { a.append(("stage pop-out", { s in s.popOut = s.leaf(ShellPopOutButton(kind: .visualizer), in: s) })) }
        a.append(("stage canvas", { s in s.startObserving() }))
        return a
    }

    /// Builds everything at once (the SwiftUI-free callers and tests that need the stage now).
    func buildAll() { for (_, f) in buildSteps { f(self) } }

    private func startObserving() {
        guard observation == nil else { return }
        observation = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.m.isOn; _ = self.m.liveSource
            _ = LightPixelModel.shared.pixelBars
            _ = ShellWindows.shared?.entry(kind: .visualizer)
            _ = self.controls.preset; _ = self.controls.haze
        }, apply: { [weak self] in self?.update() })
        defaultsToken = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil, queue: nil) { [weak self] _ in
            MainActor.assumeIsolated { self?.sideChanged() }
        }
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

    private func update() {
        lastSide = side
        let popped = ShellWindows.shared?.isOpen(.visualizer) == true
        let px = LightPixelModel.shared
        if px.pixelBars != demoBars { demoBars = px.pixelBars; demo = VizDemoSource(venue: .active) }   // [spatial] demo on the rig's venue
        let source: LightingFrameSource? = popped ? nil : (m.liveSource ?? (side == "pixels" ? px.stage : demo))
        let key = m.isOn ? "live" : side == "pixels" ? "pixels" : "demo\(px.pixelBars)"
        let maxFPS: Float? = m.isOn || side == "pixels" ? nil : 12   // [uifix] lighting off: a slow demo, not 120 fps

        if let source {
            if stage == nil || key != stageKey {
                // a new canvas when switching demo ↔ live ↔ pixels (as the SwiftUI stage's `.id`)
                if let old = stage { old.source = nil; old.removeFromSuperview() }
                let v = VizStageView(source: source, offscreen: LightModel.isSnapshot)
                v.snapshotTime = LightModel.isSnapshot ? 12 : nil
                v.setHaze(controls.haze.rawValue)
                v.setPreset(controls.current.pose, animated: false)
                v.frameRateCap = maxFPS
                v.onPresetKey = { [weak self] p in self?.controls.preset = VizPreset(pose: p) ?? .foh }
                v.frame = canvas.bounds
                canvas.addSubview(v)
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

        dim.isHidden = m.isOn || offCard == nil
        offCard?.isHidden = m.isOn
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

        // The strip: venue on the left, controls on the right; the compact pair when the full one doesn't fit (what
        // ViewThatFits chose: the row's ideal width ≤ the room inside the 16 pt margins).
        guard let venueFull, let venueCompact, let rightFull, let rightCompact else { layoutOverlays(W, H); return }
        let room = W - 2 * Tokens.s4
        // The unused pair is hidden (no frames, controls or anchors off the window); the full pair, hidden, is brought
        // up to date for this measurement (a hidden hosting view doesn't update) and hidden again.
        if venueFull.isHidden {
            venueFull.isHidden = false; rightFull.isHidden = false
            venueFull.layoutSubtreeIfNeeded(); rightFull.layoutSubtreeIfNeeded()
        }
        let vf = venueFull.intrinsicContentSize, rf = rightFull.intrinsicContentSize
        let gap = Tokens.s3 + Tokens.s2 + Tokens.s3   // spacing, the spacer's minimum, spacing
        let full = vf.width + (vf.width > 0 ? gap : Tokens.s2) + rf.width <= room
        let (vOn, vOff) = full ? (venueFull, venueCompact) : (venueCompact, venueFull)
        let (rOn, rOff) = full ? (rightFull, rightCompact) : (rightCompact, rightFull)
        let vs = vOn.intrinsicContentSize, rs = rOn.intrinsicContentSize
        set(vOn, CGRect(x: Tokens.s4, y: ((sh - vs.height) / 2).rounded(), width: vs.width, height: vs.height))
        set(rOn, CGRect(x: W - Tokens.s4 - rs.width, y: ((sh - rs.height) / 2).rounded(), width: rs.width, height: rs.height))
        for v in [vOn, rOn] where v.isHidden { v.isHidden = false }
        for v in [vOff, rOff] where !v.isHidden { v.isHidden = true }
        layoutOverlays(W, H)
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

/// The venue's name (and fixture count unless compact).
struct LStageVenue: View {
    let controls: LightStageControls
    let compact: Bool
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s3) {
            if let n = controls.venueName {
                Text(n).labelStyle(11, color: Tokens.text).fixedSize()
                if !compact {
                    Text(L("viz.fixtures", en: "{n} fixtures", ["n": controls.fixtures]))
                        .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize()
                }
            }
        }
    }
}

/// Camera presets, plan view, haze, frame rate (the right half of `VizStageScreen`'s strip).
struct LStageStripControls: View {
    @Bindable var controls: LightStageControls
    let compact: Bool
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let current = controls.current
        HStack(spacing: Tokens.s3) {
            Segmented(selection: Binding(get: { current == .plan ? VizPreset.foh : current },
                                         set: { controls.preset = $0 }),
                      options: [VizPreset.foh, .top, .dj, .side].map { ($0, $0.title) }, compact: true)
                .fixedSize()
                .opacity(current == .plan ? 0.45 : 1)
                .help(L("viz.cam.help", en: "Camera: drag to orbit, scroll to pan, pinch to zoom, double-click to reset (keys 1–4)"))
            Button { controls.preset = current == .plan ? .foh : .plan } label: {
                Label(VizPreset.plan.title, systemImage: "square.grid.3x3")
            }
            .buttonStyle(FlatButtonStyle(.outline, active: current == .plan, compact: true))
            .fixedSize()
            .help(L("viz.plan.help", en: "Flat plan view for programming (P)"))
            Hairline(.vertical).frame(height: 16)
            if compact {
                // [aklight] the SwiftUI Menu's look (outline + chevron); the menu itself is native, built on click
                LMenuButton(items: { [controls] in
                    VizHaze.allCases.map { h in LMenu.item(h.title, checked: h == controls.haze) { controls.haze = h } }
                }) {
                    // [fixlight] Looks like a control, not a caption (QA lighting.md 7): outline + chevron.
                    HStack(spacing: 4) {
                        Text(L("viz.haze", en: "Haze") + " · " + controls.haze.title).labelStyle(10)
                        Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.muted)
                    }
                    .padding(.horizontal, 8).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.tube.opacity(0.32), lineWidth: 1))
                    .contentShape(Rectangle())
                }
                .fixedSize()
                .help(L("viz.haze.help", en: "Haze in the room (changes the preview only)"))
                .accessibilityLabel(L("viz.haze", en: "Haze"))
            } else {
                Text(L("viz.haze", en: "Haze")).labelStyle(10).fixedSize()
                Segmented(selection: $controls.haze, options: VizHaze.allCases.map { ($0, $0.title) }, compact: true).fixedSize()
            }
            if controls.showStats && !controls.offscreen && !compact {
                // [perf] an AppKit text layer on its own 2 Hz timer: no SwiftUI update or layout per tick
                VizStatsLabel(handle: controls.handle).frame(width: 92, height: 14)
            }
        }
        .fixedSize()
    }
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
