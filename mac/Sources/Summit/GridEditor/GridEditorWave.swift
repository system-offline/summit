import PerformEngine
import SummitUI
import SwiftUI

/// Colours for cues and sections (stored #rrggbb; fallbacks by kind).
enum GEColors {
    static func hex(_ s: String?) -> Color? {
        guard let s, s.hasPrefix("#"), s.count == 7, let v = UInt32(s.dropFirst(), radix: 16) else { return nil }
        return Color(red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255)
    }
    static func cue(_ c: CoreCue) -> Color {
        hex(c.color) ?? (c.kind == "load" ? Tokens.tube : c.kind == "hot" ? hex(GridEditorModel.slotColor(c.slot ?? 0))! : Tokens.cyan)
    }
    static func section(_ kind: String?) -> Color {
        switch kind {
        case "intro": return Color(hex: 0x28E214)
        case "build": return Color(hex: 0xFFD200)
        case "drop", "chorus": return Color(hex: 0xE62828)
        case "break", "bridge": return Color(hex: 0x305AFF)
        case "outro": return Color(hex: 0xFF8C00)
        default: return Tokens.faint
        }
    }
    static let downbeat = Color(hex: 0xFF5D7A)
}

/// Bands of an rgb3band waveform drawn into `rect` for track time [t0, t1).
func drawWave(_ ctx: inout GraphicsContext, _ w: GEWave, _ rect: CGRect, _ t0: Double, _ t1: Double, dim: Bool = false) {
    guard w.bins > 0, w.bps > 0, t1 > t0 else { return }
    let cols = max(1, Int(rect.width))
    let mid = rect.midY
    let half = rect.height / 2
    var low = Path(), midP = Path(), high = Path()
    for x in 0..<cols {
        let a = t0 + (t1 - t0) * Double(x) / Double(cols)
        let b = t0 + (t1 - t0) * Double(x + 1) / Double(cols)
        var i0 = Int(a * w.bps), i1 = Int(b * w.bps)
        if i1 <= i0 { i1 = i0 + 1 }
        i0 = max(0, i0); i1 = min(w.bins, i1)
        guard i1 > i0 else { continue }
        var l: UInt8 = 0, m: UInt8 = 0, h: UInt8 = 0
        for i in i0..<i1 {
            l = max(l, w.bytes[3 * i]); m = max(m, w.bytes[3 * i + 1]); h = max(h, w.bytes[3 * i + 2])
        }
        let xx = rect.minX + CGFloat(x)
        func bar(_ p: inout Path, _ v: UInt8) {
            let hh = CGFloat(v) / 255 * half
            if hh > 0.3 { p.addRect(CGRect(x: xx, y: mid - hh, width: 1, height: hh * 2)) }
        }
        bar(&low, l); bar(&midP, m); bar(&high, h)
    }
    let o = dim ? 0.55 : 1.0
    ctx.fill(low, with: .color(Tokens.sign.opacity(0.85 * o)))
    ctx.fill(midP, with: .color(Tokens.cyan.opacity(0.75 * o)))
    ctx.fill(high, with: .color(Color.white.opacity(0.8 * o)))
}

/// The zoomed waveform with beat / downbeat lines, the grid ruler (drag it to move the grid; drag a tempo marker's
/// handle to move it), cue flags, sections and the playhead. Click to place the playhead, drag the waveform to scroll.
struct GEZoomedWave: View {
    @Bindable var model: GridEditorModel
    /// [gridcues] Sections strip and vocal band (the analysis marks); cues always show.
    var showAnalysis = false
    @State private var vocals = VocalRegionStore.shared   // [vocals]
    @State private var dragStartView: Double?
    @State private var markerDrag: (Int, Double)?
    @State private var moving = false
    /// [gridcues] Where the pointer is over the waveform (track seconds): the right-click menu acts there.
    @State private var pointerT: Double?

    /// Cue flags in view, stacked where they meet (drawn and clicked with the same rects).
    static func flags(_ model: GridEditorModel, t0: Double, t1: Double, x: (Double) -> CGFloat) -> [(CoreCue, CGRect)] {
        var out: [(CoreCue, CGRect)] = []
        // hot cues on top of the stack (drawn first = top row)
        let order = model.state.cues.sorted { ($0.kind == "hot" ? 0 : 1, $0.startMs) < ($1.kind == "hot" ? 0 : 1, $1.startMs) }
        for c in order {
            let s = c.startMs / 1000
            guard s >= t0 - 0.5, s <= t1 else { continue }
            let label = GridEditorView.cueTag(c)
            var flag = CGRect(x: x(s), y: 0, width: CGFloat(label.count) * 7 + 8, height: 14)
            while out.contains(where: { $0.1.intersects(flag) }) { flag.origin.y += 15 }
            out.append((c, flag))
        }
        return out
    }

    private let rulerH: CGFloat = 24
    private let sectionH: CGFloat = 16

    var body: some View {
        GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let pxPerSec = w / model.span
            let t0 = model.viewStart
            let t1 = model.viewStart + model.span
            let x: (Double) -> CGFloat = { CGFloat(($0 - t0) * pxPerSec) }
            VStack(spacing: 0) {
                // ruler: bar numbers + tempo markers; drag = move the grid
                Canvas { ctx, size in
                    let shift = model.dragShift
                    for b in model.beats where b.b == 1 {
                        let t = b.t + shift
                        guard t >= t0 - 1, t <= t1 + 1 else { continue }
                        if let n = model.barNumber(b.t) {
                            ctx.draw(Text("\(n)").font(Typo.mono(10)).foregroundColor(Tokens.muted), at: CGPoint(x: x(t) + 3, y: size.height / 2), anchor: .leading)
                        }
                        ctx.fill(Path(CGRect(x: x(t), y: size.height - 6, width: 1, height: 6)), with: .color(GEColors.downbeat))
                    }
                    if let pm = model.pendingMarker, pm >= t0, pm <= t1 {
                        var p = Path()
                        p.move(to: CGPoint(x: x(pm) - 6, y: 2)); p.addLine(to: CGPoint(x: x(pm) + 6, y: 2)); p.addLine(to: CGPoint(x: x(pm), y: 12)); p.closeSubpath()
                        ctx.stroke(p, with: .color(Tokens.green), lineWidth: 1)
                    }
                    if model.markers.count > 1 {
                        // [onebar] a grid that follows every beat has a marker per beat: small ticks, the BPM on the picked one only
                        let everyBeat = model.markers.count * 2 > model.beats.count
                        for (i, m) in model.markers.enumerated() {
                            let t = (markerDrag?.0 == i ? markerDrag!.1 : m.t) + shift
                            guard t >= t0 - 1, t <= t1 + 1 else { continue }
                            let small = everyBeat && model.selectedMarker != i, r: CGFloat = small ? 2.5 : 6
                            var p = Path()
                            p.move(to: CGPoint(x: x(t) - r, y: 2)); p.addLine(to: CGPoint(x: x(t) + r, y: 2)); p.addLine(to: CGPoint(x: x(t), y: small ? 6 : 12)); p.closeSubpath()
                            ctx.fill(p, with: .color(model.selectedMarker == i ? Tokens.hi : Tokens.green.opacity(small ? 0.6 : 1)))
                            if small { continue }
                            ctx.draw(Text(String(format: "%.2f", m.bpm)).font(Typo.mono(9.5)).foregroundColor(Tokens.green), at: CGPoint(x: x(t) + 8, y: 7), anchor: .leading)
                        }
                    }
                }
                .frame(height: rulerH)
                .background(Tokens.panel)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { g in
                    if markerDrag == nil && dragStartView == nil, model.markers.count > 1,
                       let i = model.markers.firstIndex(where: { abs(x($0.t) - g.startLocation.x) < 8 }) {
                        markerDrag = (i, model.markers[i].t)
                        model.selectedMarker = i
                    }
                    // [swperf] A click isn't a drag: one pixel of hand movement shifted the grid ~6 ms and locked the track.
                    guard moving || GridEditorModel.isDrag(g.translation.width) else { return }
                    moving = true
                    if let md = markerDrag {
                        // [crashaudit] the marker list can shrink mid-drag (⌘Z, a grid refresh): drop the drag
                        guard model.markers.indices.contains(md.0) else { markerDrag = nil; return }
                        markerDrag = (md.0, model.markers[md.0].t + Double(g.translation.width) / pxPerSec)
                    } else {
                        dragStartView = 0
                        model.dragShift = Double(g.translation.width) / pxPerSec
                    }
                }.onEnded { _ in
                    defer { moving = false }
                    if let md = markerDrag {
                        markerDrag = nil
                        if model.markers.indices.contains(md.0), abs(md.1 - model.markers[md.0].t) > 0.0005 { model.moveMarker(md.0, to: md.1) }
                    } else {
                        model.commitDrag()
                    }
                    dragStartView = nil
                })
                .help(GES.rulerHelp)
                .onHover { inside in if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }

                // waveform + lines + cues + playhead
                Canvas { ctx, size in
                    let rect = CGRect(origin: .zero, size: size)
                    if showAnalysis { VRDraw.band(&ctx, vocals.vocals(uid: model.uid), rect, t0, t1) }   // [vocals] under the waveform
                    if let d = model.detail { drawWave(&ctx, d, rect.insetBy(dx: 0, dy: 14), t0, t1) }
                    let shift = model.dragShift
                    for b in model.beats {
                        let t = b.t + shift
                        guard t >= t0, t <= t1 else { continue }
                        let down = b.b == 1
                        ctx.fill(Path(CGRect(x: x(t), y: 0, width: down ? 1.5 : 1, height: size.height)),
                                 with: .color(down ? GEColors.downbeat.opacity(0.9) : Color.white.opacity(0.28)))
                    }
                    for c in model.state.cues {
                        let s = c.startMs / 1000
                        let col = GEColors.cue(c)
                        if let e = c.endMs.map({ $0 / 1000 }), e > t0, s < t1 {
                            ctx.fill(Path(CGRect(x: x(s), y: size.height - 6, width: x(e) - x(s), height: 6)), with: .color(col.opacity(0.5)))
                        }
                        guard s >= t0 - 0.5, s <= t1 else { continue }
                        let auto = c.source == "analyzed"
                        ctx.stroke(Path { p in p.move(to: CGPoint(x: x(s), y: 0)); p.addLine(to: CGPoint(x: x(s), y: size.height)) },
                                   with: .color(col), style: StrokeStyle(lineWidth: c.kind == "hot" ? 1.5 : 1, dash: auto ? [3, 3] : []))
                    }
                    for (c, flag) in Self.flags(model, t0: t0, t1: t1, x: x) {
                        let col = GEColors.cue(c)
                        let auto = c.source == "analyzed"
                        ctx.fill(Path(flag), with: .color(auto ? col.opacity(0.35) : col))
                        if auto { ctx.stroke(Path(flag.insetBy(dx: 0.5, dy: 0.5)), with: .color(col), style: StrokeStyle(lineWidth: 1, dash: [2, 2])) }
                        ctx.draw(Text(GridEditorView.cueTag(c)).font(Typo.label(9.5)).foregroundColor(auto ? Tokens.hi : Tokens.ink), at: CGPoint(x: flag.minX + 4, y: flag.midY), anchor: .leading)
                    }
                    let px = x(model.playhead)
                    if px >= 0, px <= size.width {
                        ctx.fill(Path(CGRect(x: px - 0.75, y: 0, width: 1.5, height: size.height)), with: .color(Tokens.hi))
                    }
                }
                .background(Tokens.bg)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { g in
                    if dragStartView == nil { dragStartView = model.viewStart }
                    if abs(g.translation.width) > 3, let v0 = dragStartView {
                        model.viewStart = max(0, min(v0 - Double(g.translation.width) / pxPerSec, max(0, model.duration - model.span * 0.5)))
                    }
                }.onEnded { g in
                    if abs(g.translation.width) <= 3 {
                        // a click on a cue's flag jumps to the cue; anywhere else places the playhead
                        if let hit = Self.flags(model, t0: t0, t1: t1, x: x).first(where: { $0.1.insetBy(dx: -2, dy: -2).contains(g.location) }) {
                            model.jump(to: hit.0)
                        } else {
                            model.seek(t0 + Double(g.location.x) / pxPerSec)
                        }
                    }
                    dragStartView = nil
                })
                .onContinuousHover { ph in
                    if case .active(let p) = ph { pointerT = t0 + Double(p.x) / pxPerSec }
                }
                .contextMenu { waveMenu(pxPerSec: pxPerSec) }
                .help(GES.waveHelp)

                // sections (the "why": what the analysis heard)
                if showAnalysis {
                Canvas { ctx, size in
                    for s in model.sections {
                        let a = s.startMs / 1000, b = s.endMs / 1000
                        guard b > t0, a < t1 else { continue }
                        let r = CGRect(x: max(0, x(a)), y: 2, width: min(size.width, x(b)) - max(0, x(a)) - 1, height: size.height - 4)
                        ctx.fill(Path(r), with: .color(GEColors.section(s.kind).opacity(0.28)))
                        // [fuse] the section's name, and who decided it and how sure when there is room ("Chorus · Model 84%")
                        let tag = SecfuseWhy.parse(s.label)
                        let name = GES.section(s.kind)
                        let long = tag.map { name + " · " + SecfuseWhy.short($0) } ?? name
                        let fits = CGFloat(long.count) * 5.6 + 8 < r.width
                        ctx.draw(Text(fits ? long : name).font(Typo.label(9)).foregroundColor(Tokens.tube), at: CGPoint(x: r.minX + 4, y: size.height / 2), anchor: .leading)
                    }
                }
                .frame(height: sectionH)
                .background(Tokens.panel)
                // [fuse] hover a section: who decided it, the votes, and what the analysis heard
                .overlay(alignment: .topLeading) {
                    ForEach(Array(model.sections.enumerated()), id: \.offset) { _, s in
                        let a = max(t0, s.startMs / 1000), b = min(t1, s.endMs / 1000)
                        if b > a {
                            Color.clear.contentShape(Rectangle())
                                .frame(width: max(1, x(b) - x(a) - 1), height: sectionH)
                                .offset(x: x(a))
                                .help(SecfuseSectionHelp.text(s, track: model.sectionsWhy))
                        }
                    }
                }
                .overlay(alignment: .trailing) { GEVocalLegend(uid: model.uid, core: model.core) }   // [vocals] toggle + why
                .uiAnchor("ge.sections")
                }
            }
        }
    }

    /// Right-click on the waveform: place cues (or the downbeat) where the pointer is.
    @ViewBuilder private func waveMenu(pxPerSec: Double) -> some View {
        if let t = pointerT {
            Menu(GES.setHotHere) {
                ForEach(0..<8, id: \.self) { i in
                    Button(GES.setPadAt(i, model.hotCue(i).map { $0.name ?? GES.time($0.startMs / 1000) })) { model.setHotCue(i, at: t) }
                }
            }
            Button(GES.memoryHere) { model.addMemoryCue(at: t) }
            Button(GES.loadHere) { model.setLoadCue(at: t) }
            Divider()
            Button(GES.downbeatAtPointer) { model.seek(model.nearestBeat(t)?.t ?? t); model.setDownbeatHere() }
                .disabled(model.state.grid == nil)
            if let c = model.cue(near: t, tolerance: 8 / max(pxPerSec, 1)) {
                Divider()
                Button(GES.deleteNamed(GridEditorView.cueTag(c) + (c.name.map { " · \($0)" } ?? ""))) { model.deleteCue(c) }
            }
        }
    }
}

/// The whole track: waveform, sections and cues, the zoomed window as a frame. Click or drag to move there.
struct GEOverview: View {
    @Bindable var model: GridEditorModel
    @State private var vocals = VocalRegionStore.shared   // [vocals]

    var body: some View {
        GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let dur = max(model.duration, 1)
            let x: (Double) -> CGFloat = { CGFloat($0 / dur) * w }
            Canvas { ctx, size in
                VRDraw.band(&ctx, vocals.vocals(uid: model.uid), CGRect(origin: .zero, size: size), 0, dur, overview: true)   // [vocals]
                if let o = model.overview ?? model.detail { drawWave(&ctx, o, CGRect(x: 0, y: 4, width: size.width, height: size.height - 8), 0, dur, dim: true) }
                for s in model.sections {
                    ctx.fill(Path(CGRect(x: x(s.startMs / 1000), y: size.height - 3, width: x(s.endMs / 1000) - x(s.startMs / 1000) - 1, height: 3)),
                             with: .color(GEColors.section(s.kind)))
                }
                for c in model.state.cues {
                    ctx.fill(Path(CGRect(x: x(c.startMs / 1000), y: 0, width: 1.5, height: size.height)), with: .color(GEColors.cue(c)))
                }
                let r = CGRect(x: x(model.viewStart), y: 0.5, width: max(2, x(model.viewStart + model.span) - x(model.viewStart)), height: size.height - 1)
                ctx.stroke(Path(r), with: .color(Tokens.tube.opacity(0.7)), lineWidth: 1)
                ctx.fill(Path(CGRect(x: x(model.playhead) - 0.5, y: 0, width: 1, height: size.height)), with: .color(Tokens.hi))
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { g in
                let t = Double(g.location.x / w) * dur
                model.viewStart = max(0, t - model.span / 2)
            }.onEnded { g in
                if abs(g.translation.width) <= 3 { model.seek(Double(g.location.x / w) * dur) }
            })
            .help(GES.overviewHelp)
        }
        .background(Tokens.bg)
    }
}
