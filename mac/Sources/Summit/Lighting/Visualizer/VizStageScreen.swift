import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Camera presets offered in the strip (and on keys 1–4, P).
enum VizPreset: String, CaseIterable, Sendable {
    case foh, top, dj, side, plan

    var pose: VizCameraPose {
        switch self {
        case .foh: .frontOfHouse
        case .top: .top
        case .dj: .dj
        case .side: .side
        case .plan: .planView
        }
    }

    init?(pose: VizCameraPose) {
        guard let p = VizPreset.allCases.first(where: { $0.pose == pose }) else { return nil }
        self = p
    }

    @MainActor var title: String {
        switch self {
        case .foh: L("viz.foh", en: "Front")
        case .top: L("viz.top", en: "Top")
        case .dj: L("viz.dj", en: "DJ")
        case .side: L("viz.side", en: "Side")
        case .plan: L("viz.plan", en: "Plan")
        }
    }
}

enum VizHaze: Float, CaseIterable, Sendable {
    case off = 0, light = 0.55, medium = 1, thick = 1.7

    @MainActor var title: String {
        switch self {
        case .off: L("viz.haze.off", en: "Off")
        case .light: L("viz.haze.light", en: "Light")
        case .medium: L("viz.haze.medium", en: "Medium")
        case .thick: L("viz.haze.thick", en: "Thick")
        }
    }
}

/// Lets SwiftUI reach the AppKit view (stats readout).
@MainActor
final class VizStageHandle {
    weak var view: VizStageView?
}

/// The 3D stage with its control strip: camera presets, plan view, haze, frame rate. Self-contained (no environment
/// needed), so it can live in the main window or in a detached window. `source: nil` shows the "Lighting is off" state
/// and holds no GPU resources.
struct VizStageScreen: View {
    let source: LightingFrameSource?
    var offscreen = false
    var snapshotTime: CFTimeInterval? = nil
    var initialPreset: VizPreset = .foh
    var showStats = true
    /// [uifix] Cap the stage's frame rate (nil = the display's). Lighting off: a slow demo preview.
    var maxFPS: Float? = nil

    @State private var preset: VizPreset? = nil
    @State private var haze: VizHaze = .medium
    @State private var handle = VizStageHandle()

    private var current: VizPreset { preset ?? initialPreset }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            strip
            Hairline()
            if let source {
                VizStageCanvas(source: source, preset: current, haze: haze, offscreen: offscreen,
                               snapshotTime: snapshotTime, handle: handle, maxFPS: maxFPS) { p in preset = p }
            } else {
                EmptyState(L("viz.off.title", en: "Lighting is off"), symbol: "light.beacon.max",
                           message: L("viz.off.msg", en: "Turn Lighting on to see the stage. Nothing runs while it's off."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Color.black)
    }

    private var strip: some View {
        ViewThatFits(in: .horizontal) {
            stripContent(compact: false)
            stripContent(compact: true)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 38)
        .frame(maxWidth: .infinity)
        .background(Tokens.bg)
    }

    @ViewBuilder
    private func stripContent(compact: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            if let v = source?.venue {
                Text(v.name).labelStyle(11, color: Tokens.text).fixedSize()
                if !compact {
                    Text(L("viz.fixtures", en: "{n} fixtures", ["n": v.fixtures.count]))
                        .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize()
                }
            }
            Spacer(minLength: Tokens.s2)
            Segmented(selection: Binding(get: { current == .plan ? VizPreset.foh : current },
                                         set: { preset = $0 }),
                      options: [VizPreset.foh, .top, .dj, .side].map { ($0, $0.title) }, compact: true)
                .fixedSize()
                .opacity(current == .plan ? 0.45 : 1)
                .help(L("viz.cam.help", en: "Camera: drag to orbit, scroll to pan, pinch to zoom, double-click to reset (keys 1–4)"))
            Button { preset = current == .plan ? .foh : .plan } label: {
                Label(VizPreset.plan.title, systemImage: "square.grid.3x3")
            }
            .buttonStyle(FlatButtonStyle(.outline, active: current == .plan, compact: true))
            .fixedSize()
            .help(L("viz.plan.help", en: "Flat plan view for programming (P)"))
            Hairline(.vertical).frame(height: 16)
            if compact {
                Menu {
                    ForEach(VizHaze.allCases, id: \.self) { h in
                        Button { haze = h } label: { Text(h.title) + Text(h == haze ? "  ✓" : "") }
                    }
                } label: {
                    // [fixlight] Looks like a control, not a caption (QA lighting.md 7): outline + chevron.
                    HStack(spacing: 4) {
                        Text(L("viz.haze", en: "Haze") + " · " + haze.title).labelStyle(10)
                        Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.muted)
                    }
                    .padding(.horizontal, 8).frame(height: 22)
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.tube.opacity(0.32), lineWidth: 1))
                    .contentShape(Rectangle())
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .help(L("viz.haze.help", en: "Haze in the room (changes the preview only)"))
            } else {
                Text(L("viz.haze", en: "Haze")).labelStyle(10).fixedSize()
                Segmented(selection: $haze, options: VizHaze.allCases.map { ($0, $0.title) }, compact: true).fixedSize()
            }
            if showStats && !offscreen && !compact {
                // [perf] an AppKit text layer on its own 2 Hz timer: no SwiftUI update or layout per tick
                VizStatsLabel(handle: handle).frame(width: 92, height: 14)
            }
        }
    }

}

/// SwiftUI host for `VizStageView`.
struct VizStageCanvas: NSViewRepresentable {
    let source: LightingFrameSource
    var preset: VizPreset
    var haze: VizHaze
    var offscreen = false
    var snapshotTime: CFTimeInterval?
    var handle: VizStageHandle?
    var maxFPS: Float? = nil
    var onPresetKey: ((VizPreset) -> Void)?

    func makeNSView(context: Context) -> VizStageView {
        let v = VizStageView(source: source, offscreen: offscreen)
        v.snapshotTime = snapshotTime
        v.setHaze(haze.rawValue)
        v.setPreset(preset.pose, animated: false)
        v.frameRateCap = maxFPS
        v.onPresetKey = { p in onPresetKey?(VizPreset(pose: p) ?? .foh) }
        handle?.view = v
        return v
    }

    func updateNSView(_ v: VizStageView, context: Context) {
        if v.source !== source { v.source = source }
        if v.preset != preset.pose { v.setPreset(preset.pose) }
        if v.hazeLevel != haze.rawValue { v.setHaze(haze.rawValue) }
        if v.frameRateCap != maxFPS { v.frameRateCap = maxFPS }
        v.onPresetKey = { p in onPresetKey?(VizPreset(pose: p) ?? .foh) }
    }

    static func dismantleNSView(_ v: VizStageView, coordinator: ()) {
        v.source = nil   // releases the renderer and stops the display link
    }
}

/// [perf] The stage's "fps · ms" readout: a fixed-size layer-backed view whose text layer is updated by its own 2 Hz
/// timer (only when the string changes). Nothing in SwiftUI re-renders or re-lays out for it.
struct VizStatsLabel: NSViewRepresentable {
    let handle: VizStageHandle
    func makeNSView(context: Context) -> View { View(handle: handle) }
    func updateNSView(_ v: View, context: Context) { v.handle = handle }

    final class View: NSView {
        var handle: VizStageHandle
        private let text = CATextLayer()
        private var timer: Timer?
        init(handle: VizStageHandle) {
            self.handle = handle
            super.init(frame: .zero)
            wantsLayer = true
            text.font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .regular)
            text.fontSize = 10.5
            text.alignmentMode = .right
            text.foregroundColor = NSColor(Tokens.faint).cgColor
            text.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull()]
            layer?.addSublayer(text)
        }
        required init?(coder: NSCoder) { fatalError() }
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        override func layout() { super.layout(); text.frame = bounds }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            text.contentsScale = window?.backingScaleFactor ?? 2
            timer?.invalidate(); timer = nil
            guard window != nil else { return }
            tick()
            let t = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }
        private func tick() {
            var s = ""
            if let st = handle.view?.renderer?.stats.summary(), st.fps > 0 { s = String(format: "%.0f fps · %.1f ms", st.fps, st.gpu) }
            if (text.string as? String) != s { text.string = s }
        }
    }
}
