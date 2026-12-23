import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Pixel bars (Pixel Bars agent; perform/LIGHTING_PIXELS.md): the "Pixel bars" side panel of the Lighting screen.
// Rig: use the bars as 16-cell pixel bars ("MAIN (pixel bars)", 53-ch) or as one colour each (8-ch, as SoundSwitch).
// Gallery: every pattern, auditioned on a flat preview of the rig (offline: nothing is sent to any output).
// Live: fire signature patterns over whatever is playing (shockwave, waterfall, bounce, lightning, sparks).

/// Which venue Lighting turns on with. UserDefaults "light.pixelBars".
enum LightPixelPrefs {
    static let venueName = "MAIN (pixel bars)"
    static var on: Bool {
        get { UserDefaults.standard.bool(forKey: "light.pixelBars") }
        set { UserDefaults.standard.set(newValue, forKey: "light.pixelBars") }
    }
    /// The `enable(venue:)` argument: nil = MAIN.
    static var venueArg: String? { LightRigPrefs.custom ?? (on ? venueName : nil) }   // [rig]
}

@MainActor @Observable
final class LightPixelModel {
    static let shared = LightPixelModel()
    var catalog: [Lighting.PixelPattern] = []
    var plan: Lighting.PixelVenueInfo?
    var planError: String?
    var selected = "waterfall"
    var pixelBars = LightPixelPrefs.on
    var preview: Lighting.PixelPreview?
    var status: Lighting.PixelStatus?
    var lastFired: (name: String, at: Date)?
    /// Audition on the 3D stage while Lighting is off (LightScreen shows it on the Pixel bars tab).
    let stage = VizPixelSource()

    func load() {
        guard catalog.isEmpty else { return }
        take(Lighting.pixelInfo())
    }
    private func take(_ info: Lighting.PixelInfo?) {
        catalog = info?.catalog ?? []
        plan = info?.venue
        if plan == nil { planError = L("px.plan.err", en: "The MAIN venue isn't saved yet: turn Lighting on once to import it from SoundSwitch.") }
        select(selected)
    }

    /// [r33] `load`, the catalog read off the main thread.
    func loadSoon() {
        guard RowStage.live else { load(); return }
        guard catalog.isEmpty else { return }
        Task.detached(priority: .userInitiated) {
            let info = Lighting.pixelInfo()
            await MainActor.run {
                let m = LightPixelModel.shared
                if m.catalog.isEmpty { m.take(info) }
            }
        }
    }

    func select(_ p: String) {
        selected = p
        // the pixel venue's layout even while the rig is in 8-ch mode: the gallery shows what the bars can do
        preview = Lighting.PixelPreview(fx: p)
        stage.preview = preview
    }

    func setPixelBars(_ on: Bool) {
        if on, plan?.exists != true {
            guard let info = Lighting.pixelInfo(create: true), info.venue?.exists == true else {
                planError = L("px.create.err", en: "Couldn't make the pixel-bars venue from MAIN.")
                return
            }
            plan = info.venue
            select(selected)
        }
        pixelBars = on
        LightPixelPrefs.on = on
        LightRigPrefs.custom = nil   // [rig] the switch is about MAIN
        LightModel.shared.useRig()   // the running rig follows, without a restart (the output stays open)
        LightRigModel.shared.load()
    }

    /// [spatial] Bar `id` is mounted upside down (segment 1 at the top): saved in the pixel venue.
    func setFlip(_ id: UInt32, _ on: Bool) {
        do { try LightRigFile.keepOriginal(LightPixelPrefs.venueName); try Lighting.pixelFlip(id: id, on) } catch { planError = error.localizedDescription; return }
        plan = Lighting.pixelInfo()?.venue ?? plan
        select(selected)
        let m = LightModel.shared
        if pixelBars { m.useRig() }
    }

    var lighting: Lighting? {
        guard LightModel.shared.isOn, let e = PerformModel.shared.engine, e.lighting.isEnabled else { return nil }
        return e.lighting
    }

    func fire(_ p: String) {
        guard let l = lighting else { return }
        do {
            try l.pixelTrigger(p)
            lastFired = (p, Date())
        } catch { planError = error.localizedDescription }
    }

    func poll() { status = lighting?.pixelStatus() }
}

struct LightPixelPanel: View {
    /// [r33] Its parts come in one per frame (`LightPanelStage`); nil: all there.
    var stage: LightPanelStage?
    private func at(_ k: Int) -> Bool { (stage?.n ?? .max) >= k }
    @ScreenActive private var active   // [fixedlayout] timelines pause behind another screen
    @State private var model = LightPixelModel.shared
    @State private var showSetup = false
    private var m: LightModel { LightModel.shared }

    static let pads = ["shockwave", "waterfall", "bounce", "lightning", "sparks"]

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if at(1) {
                    rig
                    Hairline(color: Tokens.lineSoft)
                }
                if at(2) {
                    live
                    Hairline(color: Tokens.lineSoft)
                }
                if at(3) {
                    LightPixelPreviewView(model: model, shown: stage?.shown ?? true)
                        .frame(height: 190)
                        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
                    Hairline(color: Tokens.lineSoft)
                }
                if at(4) { gallery }
            }
        }
        .onAppear { model.loadSoon() }
    }

    private func label(_ p: Lighting.PixelPattern) -> String { L("px.name", en: p.label) }
    private func about(_ p: Lighting.PixelPattern) -> String { L("px.about", en: p.about) }

    // MARK: rig

    private var rig: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: Tokens.s2) {
                Text(L("px.rig", en: "Bars")).labelStyle(10)
                Segmented(selection: Binding(get: { model.pixelBars }, set: { model.setPixelBars($0) }),
                          options: [(false, L("px.rig.one", en: "One color (8-ch)")),
                                    (true, L("px.rig.px", en: "Pixel bars (53-ch)"))],
                          compact: true)
                    .fixedSize()
                Spacer(minLength: 0)
            }
            Text(model.pixelBars
                 ? L("px.rig.px.msg", en: "Each bar is 16 cells: patterns run along and across the bars. The bars must be set to 53CH at the addresses below.")
                 : L("px.rig.one.msg", en: "Each bar shows one color, as with SoundSwitch. Pixel patterns are shown as the bar's average."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Button { withAnimation(.easeOut(duration: 0.15)) { showSetup.toggle() } } label: {
                Label(L("px.setup", en: "Set up the bars"), systemImage: showSetup ? "chevron.down" : "chevron.right")
                    .font(Typo.small)
            }
            .buttonStyle(.plain).foregroundStyle(Tokens.cyan)
            if showSetup { setup }
            if let e = model.planError { Text(e).font(Typo.small).foregroundStyle(Tokens.danger) }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s3)
    }

    private var setup: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("px.setup.steps", en: "On each bar: MENU → Addr → 53CH → set the address → ENTER. Keep \"dir\" the same on all five (cell 1 at the bottom). A bar hung the other way up: flip it here (↕). Wedges stay as they are."))
                .font(Typo.small).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
            if let plan = model.plan {
                ForEach(plan.plan) { r in
                    HStack(spacing: Tokens.s2) {
                        Text(r.name ?? "\(r.id)").font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                        Spacer(minLength: Tokens.s2)
                        Text("DMX \(r.dmx)").font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                        Text(r.changed ? "\(r.from) → \(r.to)" : "\(r.to)")
                            .font(Typo.mono(10.5)).foregroundStyle(r.changed ? Tokens.green : Tokens.muted)
                            .frame(width: 86, alignment: .trailing)
                        Button { model.setFlip(r.id, !(r.flip ?? false)) } label: {
                            Image(systemName: "arrow.up.arrow.down").font(.system(size: 10, weight: .semibold))
                        }
                        .buttonStyle(FlatButtonStyle(.outline, active: r.flip ?? false, compact: true)).fixedSize()
                        .help(r.flip ?? false
                              ? L("px.flip.on", en: "Upside down: segment 1 is at the top. Click if this bar has segment 1 at the bottom.")
                              : L("px.flip.off", en: "Segment 1 at the bottom. Click if this bar is hung the other way up (waterfalls would run upwards)."))
                    }
                    Hairline(color: Tokens.lineSoft)
                }
            }
        }
        .padding(.leading, Tokens.s3)
    }

    // MARK: live pads

    private var live: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack {
                Text(L("px.live", en: "Fire on the rig")).labelStyle(10)
                Spacer()
                if model.lighting != nil {
                    Button(L("px.stop", en: "Stop all")) { model.lighting?.pixelReleaseAll() }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                }
            }
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: 3), spacing: 6) {
                ForEach(Self.pads, id: \.self) { p in
                    Button { model.fire(p) } label: {
                        Text(model.catalog.first { $0.pattern == p }.map(label) ?? p.capitalized)
                            .font(Typo.small).lineLimit(1).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(FlatButtonStyle(.outline, active: running(p), compact: true))
                    .help(model.catalog.first { $0.pattern == p }.map(about) ?? p)
                }
            }
            .disabled(model.lighting == nil)
            TimelineView(.animation(minimumInterval: 0.25, paused: !active || stage?.shown == false)) { _ in
                Text(statusLine).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    .onAppear { model.poll() }
                    .task(id: Date().timeIntervalSince1970.rounded()) { model.poll() }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s3)
    }

    private func running(_ p: String) -> Bool { model.status?.triggers.contains { $0.pattern == p } ?? false }

    private var statusLine: String {
        guard m.isOn else {
            return L("px.live.off", en: "Turn Lighting on to fire these over the show.")
        }
        if let t = model.status?.triggers, !t.isEmpty {
            return t.map { "\($0.pattern) \(Int($0.progress * 100))%" }.joined(separator: " · ")
        }
        if (model.status?.pixel_fixtures ?? 0) == 0 {
            return L("px.live.onecol", en: "Bars are one color each: patterns show as their average.")
        }
        return L("px.live.idle", en: "Click to layer a pattern over the show for a few beats.")
    }

    // MARK: gallery

    private var gallery: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach([("within", L("px.g.within", en: "Within a bar")),
                     ("across", L("px.g.across", en: "Between bars")),
                     ("audio", L("px.g.audio", en: "Follows the audio")),
                     ("section", L("px.g.section", en: "Sections and transitions"))].prefix(max(0, min(4, (stage?.n ?? 9) - 3))), id: \.0) { g in
                let items = model.catalog.filter { $0.group == g.0 }
                if !items.isEmpty {
                    Text(g.1).labelStyle(9.5, color: Tokens.faint)
                        .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s3).padding(.bottom, 4)
                    ForEach(items) { p in row(p) }
                }
            }
            Text(L("px.gallery.why", en: "Generated shows pick these per phrase; the timeline's \"why\" says which and why."))
                .font(Typo.small).foregroundStyle(Tokens.faint)
                .padding(Tokens.s3)
        }
    }

    private func row(_ p: Lighting.PixelPattern) -> some View {
        let sel = model.selected == p.pattern
        return Button { model.select(p.pattern) } label: {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                Text(label(p)).font(Typo.small).foregroundStyle(sel ? Tokens.hi : Tokens.text)
                    .frame(width: 110, alignment: .leading).lineLimit(1)
                Text(about(p)).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, Tokens.s3).padding(.vertical, 5)
            .background(sel ? Tokens.selection : Color.clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button(L("px.fire", en: "Fire on the rig")) { model.fire(p.pattern) }.disabled(model.lighting == nil)
        }
    }
}

/// A flat front view of the rig playing the selected pattern at 126 BPM (offline preview).
struct LightPixelPreviewView: View {
    @ScreenActive private var active   // [fixedlayout] timelines pause behind another screen
    var model: LightPixelModel
    var bpm: Double = 126
    var shown = true   // its tab is up
    @State private var buf: [LightCell] = []
    @State private var t0 = Date()

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: LightModel.isSnapshot || !active || !shown)) { ctx in
            Canvas { g, size in
                guard let pv = model.preview else { return }
                let beat = LightModel.isSnapshot ? 6.25 : ctx.date.timeIntervalSince(t0) * bpm / 60
                let len = 16.0
                var cells = buf
                let n = pv.render(beat: beat.truncatingRemainder(dividingBy: len), len: len, into: &cells)
                draw(g, size, pv.layout, cells, n)
            }
        }
        .background(Color.black)
        .overlay(alignment: .topLeading) {
            Text(L("px.preview", en: "Preview · not sent to the lights"))
                .font(Typo.small).foregroundStyle(Tokens.faint).padding(6)
        }
        .onChange(of: model.selected) { _, _ in t0 = Date() }
    }

    private func draw(_ g: GraphicsContext, _ size: CGSize, _ slots: [Lighting.PixelPreview.Slot], _ cells: [LightCell], _ n: Int) {
        guard !slots.isEmpty else { return }
        let xs = slots.map(\.x)
        let lo = xs.min() ?? 0, hi = xs.max() ?? 1
        let span = max(0.001, hi - lo)
        let pad: CGFloat = 26
        let w = size.width - pad * 2
        let top: CGFloat = 26, bottom = size.height - 10
        var k = 0
        for s in slots {
            let cx = pad + CGFloat((s.x - lo) / span) * w
            let isBar = s.cells > 1 || s.kind == "bar"
            for c in 0..<s.cells {
                defer { k += 1 }
                guard k < n, k < cells.count else { continue }
                let cell = cells[k]
                let a = Double(cell.intensity)
                let col = Color(red: Double(cell.r) / 255 * a, green: Double(cell.g) / 255 * a, blue: Double(cell.b) / 255 * a)
                if isBar {
                    // cell 0 at the bottom
                    let h = (bottom - top) / CGFloat(s.cells)
                    let y = bottom - CGFloat(c + 1) * h
                    let r = CGRect(x: cx - 5, y: y + 0.5, width: 10, height: h - 1)
                    g.fill(Path(r), with: .color(col))
                    if a > 0.05 { g.fill(Path(r.insetBy(dx: -4, dy: 0)), with: .color(col.opacity(0.25))) }
                } else {
                    // wedges: a floor wash under the bars
                    let r = CGRect(x: cx - 9, y: bottom + 2, width: 18, height: 6)
                    g.fill(Path(ellipseIn: r), with: .color(col))
                }
            }
            if !s.on && isBar {
                let r = CGRect(x: cx - 5, y: top, width: 10, height: bottom - top)
                g.stroke(Path(r), with: .color(Tokens.lineSoft))
            }
        }
    }
}

// MARK: - Generate sheet knobs

/// `GenParams.pixels`: negative = the style's default (pixels/gen.rs `PixelStyle::resolved`).
struct LightPixelStyle: Codable, Equatable, Sendable {
    var amount: Double = -1
    var variety: Double = -1

    static func defaults(_ style: String) -> (Double, Double) {
        switch style {
        case "chill": (0.45, 0.3)
        case "party": (0.9, 0.9)
        case "big_room": (0.8, 0.6)
        case "restraint": (0.3, 0.2)
        default: (0.65, 0.5)
        }
    }

    /// Slider bindings showing the style's default until moved.
    @MainActor static func amount(_ p: Binding<LightGenParams>) -> Binding<Double> {
        Binding(get: { p.wrappedValue.pixels.amount < 0 ? defaults(p.wrappedValue.style).0 : p.wrappedValue.pixels.amount },
                set: { p.wrappedValue.pixels.amount = $0 })
    }
    @MainActor static func variety(_ p: Binding<LightGenParams>) -> Binding<Double> {
        Binding(get: { p.wrappedValue.pixels.variety < 0 ? defaults(p.wrappedValue.style).1 : p.wrappedValue.pixels.variety },
                set: { p.wrappedValue.pixels.variety = $0 })
    }
}
