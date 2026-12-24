import AppKit
import SwiftUI

// MARK: - Knob

/// A rotary knob: drag up or right to raise, down or left to lower (Shift = fine) or scroll to turn, double-click to reset, value readout below.
/// `Knob("Low", value: $eq, range: -1...1, defaultValue: 0, format: { String(format: "%+.1f", $0) })`
public struct Knob: View {
    let label: String
    @Binding var value: Double
    let range: ClosedRange<Double>
    let defaultValue: Double
    let size: CGFloat
    let color: Color
    let format: (Double) -> String
    let help: String?
    @State private var dragStart: Double?
    @State private var hover = false

    public init(_ label: String, value: Binding<Double>, range: ClosedRange<Double> = 0...1, defaultValue: Double? = nil,
                size: CGFloat = 40, color: Color = Tokens.sign, help: String? = nil,
                format: @escaping (Double) -> String = { String(format: "%.2f", $0) }) {
        self.label = label; _value = value; self.range = range
        self.defaultValue = defaultValue ?? (range.lowerBound + range.upperBound) / 2
        self.size = size; self.color = color; self.help = help; self.format = format
    }

    private var frac: Double { (value - range.lowerBound) / (range.upperBound - range.lowerBound) }
    private func set(frac f: Double) { value = range.lowerBound + min(max(f, 0), 1) * (range.upperBound - range.lowerBound) }


    private var dial: some View {
        let f = frac
        let d = (defaultValue - range.lowerBound) / (range.upperBound - range.lowerBound)
        let lit = hover || dragStart != nil
        let col = color
        return Canvas { ctx, sz in
            Knob.draw(ctx, sz, frac: f, def: d, lit: lit, color: col)
        }
    }

    static func draw(_ ctx: GraphicsContext, _ sz: CGSize, frac: Double, def d: Double, lit: Bool, color: Color) {
        let c = CGPoint(x: sz.width / 2, y: sz.height / 2)
        let r: CGFloat = min(sz.width, sz.height) / 2 - 3
        let start = Angle.degrees(135)
        let sweep = 270.0
        func arc(_ a: Double, _ b: Double) -> Path {
            Path { p in p.addArc(center: c, radius: r, startAngle: start + .degrees(sweep * a), endAngle: start + .degrees(sweep * b), clockwise: false) }
        }
        let style = StrokeStyle(lineWidth: 2.5, lineCap: .round)
        ctx.stroke(arc(0, 1), with: .color(Tokens.tint(0.12)), style: style)
        let lo = min(frac, d), hi = max(frac, d)
        ctx.stroke(arc(lo, hi), with: .color(color), style: style)
        let ang: Double = (start + .degrees(sweep * frac)).radians
        let inner: CGFloat = r * 0.35, outer: CGFloat = r - 4
        var tick = Path()
        tick.move(to: CGPoint(x: c.x + CGFloat(cos(ang)) * inner, y: c.y + CGFloat(sin(ang)) * inner))
        tick.addLine(to: CGPoint(x: c.x + CGFloat(cos(ang)) * outer, y: c.y + CGFloat(sin(ang)) * outer))
        ctx.stroke(tick, with: .color(lit ? Tokens.hi : Tokens.tube), style: StrokeStyle(lineWidth: 2, lineCap: .round))
    }

    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 3) {
            if !label.isEmpty { Text(label).labelStyle(9, tracking: 1).lineLimit(1).fixedSize(horizontal: true, vertical: false) }   // never wraps ("MASTE / R" in the 4-deck mixer)
            dial
            .frame(width: size, height: size)
            .contentShape(Circle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { g in
                    if dragStart == nil { dragStart = frac }
                    let fine = NSEvent.modifierFlags.contains(.shift) ? 0.2 : 1
                    set(frac: (dragStart ?? frac) - Double(g.translation.height - g.translation.width) / 160 * fine)
                }
                .onEnded { _ in dragStart = nil })
            // Simultaneous: the drag (minimumDistance 0) claims every press, so a plain tap gesture never sees a double-click.
            .simultaneousGesture(TapGesture(count: 2).onEnded { value = defaultValue })
            .onScrollWheel { dy in set(frac: frac + dy / 300) }
            .onHover { hover = $0 }
            Text(format(value)).font(Typo.mono(10)).foregroundStyle(hover || dragStart != nil ? Tokens.hi : Tokens.muted)
        }
        .tip(help ?? (label.isEmpty ? nil : "\(label): drag or scroll; double-click resets"))
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue(format(value))
        .accessibilityAdjustableAction { dir in set(frac: frac + (dir == .increment ? 0.05 : -0.05)) }
    }
}

// MARK: - Fader

/// A fader (vertical by default): drag the cap or the track, scroll, double-click resets.
public struct Fader: View {
    let label: String
    @Binding var value: Double
    let range: ClosedRange<Double>
    let defaultValue: Double
    let vertical: Bool
    let length: CGFloat
    let color: Color
    let help: String?
    @State private var hover = false

    public init(_ label: String = "", value: Binding<Double>, range: ClosedRange<Double> = 0...1, defaultValue: Double? = nil,
                vertical: Bool = true, length: CGFloat = 120, color: Color = Tokens.sign, help: String? = nil) {
        self.label = label; _value = value; self.range = range; self.defaultValue = defaultValue ?? range.upperBound
        self.vertical = vertical; self.length = length; self.color = color; self.help = help
    }
    private var frac: Double { (value - range.lowerBound) / (range.upperBound - range.lowerBound) }
    private func set(frac f: Double) { value = range.lowerBound + min(max(f, 0), 1) * (range.upperBound - range.lowerBound) }

    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let stack = vertical ? AnyLayout(VStackLayout(spacing: 4)) : AnyLayout(HStackLayout(spacing: 8))
        stack {
            if !label.isEmpty { Text(label).labelStyle(9, tracking: 1).lineLimit(1).fixedSize(horizontal: true, vertical: false) }   // never wraps ("MASTE / R" in the 4-deck mixer)
            GeometryReader { g in
                let len = vertical ? g.size.height : g.size.width
                let pos = vertical ? (1 - frac) * len : frac * len
                ZStack(alignment: vertical ? .bottom : .leading) {
                    Rectangle().fill(Tokens.tint(0.1)).frame(width: vertical ? 2 : nil, height: vertical ? nil : 2)
                    Rectangle().fill(color).frame(width: vertical ? 2 : frac * len, height: vertical ? frac * len : 2)
                    Rectangle().fill(hover ? Tokens.hi : Tokens.tube)
                        .frame(width: vertical ? 22 : 6, height: vertical ? 6 : 18)
                        .position(x: vertical ? g.size.width / 2 : pos, y: vertical ? pos : g.size.height / 2)
                }
                .frame(width: g.size.width, height: g.size.height)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { d in
                    set(frac: vertical ? 1 - Double(d.location.y / len) : Double(d.location.x / len))
                })
                .simultaneousGesture(TapGesture(count: 2).onEnded { value = defaultValue })   // (see Knob)
                .onScrollWheel { dy in set(frac: frac + dy / 300) }
            }
            .frame(width: vertical ? 26 : length, height: vertical ? length : 20)
            .onHover { hover = $0 }
        }
        .tip(help ?? (label.isEmpty ? nil : "\(label): drag or scroll; double-click resets"))
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue(String(format: "%.0f%%", frac * 100))
        .accessibilityAdjustableAction { dir in set(frac: frac + (dir == .increment ? 0.05 : -0.05)) }
    }
}

// MARK: - Meter

/// A level meter (0…1) with an optional peak hold; segmented, sign-blue → tube → danger at the top.
public struct Meter: View {
    let level: Double
    let peak: Double?
    let vertical: Bool
    let segments: Int
    public init(level: Double, peak: Double? = nil, vertical: Bool = true, segments: Int = 16) {
        self.level = level; self.peak = peak; self.vertical = vertical; self.segments = segments
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Canvas { ctx, sz in
            let n = segments, gap: CGFloat = 1.5
            let len = vertical ? sz.height : sz.width
            let seg = (len - gap * CGFloat(n - 1)) / CGFloat(n)
            let lit = Int((min(max(level, 0), 1) * Double(n)).rounded())
            let pk = peak.map { min(Int(($0 * Double(n)).rounded()), n) - 1 } ?? -1
            for k in 0..<n {
                let f = Double(k) / Double(n - 1)
                let col: Color = f > 0.9 ? Tokens.danger : f > 0.7 ? Tokens.tube : Tokens.sign
                let on = k < lit || k == pk
                let o = CGFloat(k) * (seg + gap)
                let r = vertical ? CGRect(x: 0, y: sz.height - o - seg, width: sz.width, height: seg) : CGRect(x: o, y: 0, width: seg, height: sz.height)
                ctx.fill(Path(r), with: .color(on ? col : Tokens.tint(0.07)))
            }
        }
        .frame(width: vertical ? 6 : nil, height: vertical ? nil : 6)
        .accessibilityHidden(true)
    }
}

// MARK: - Scrubber

/// A thin seek bar: click or drag anywhere to seek; grows on hover. `progress` 0…1; `onSeek` gets 0…1.
public struct Scrubber: View {
    let progress: Double
    let onSeek: (Double) -> Void
    @State private var hover = false
    @State private var dragging: Double?
    public init(progress: Double, onSeek: @escaping (Double) -> Void) { self.progress = progress; self.onSeek = onSeek }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { g in
            let p = dragging ?? progress
            ZStack(alignment: .leading) {
                Rectangle().fill(Tokens.tint(0.1))
                Rectangle().fill(LinearGradient(colors: [Tokens.sign, Tokens.tube], startPoint: .leading, endPoint: .trailing))
                    .frame(width: max(0, p * g.size.width))
                    .shadow(color: Tokens.sign.opacity(0.8), radius: hover ? 6 : 3)
                if hover || dragging != nil {
                    Rectangle().fill(Tokens.hi).frame(width: 2, height: 10).offset(x: p * g.size.width - 1)
                }
            }
            .frame(height: hover || dragging != nil ? 4 : 2)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { dragging = min(max($0.location.x / g.size.width, 0), 1) }
                .onEnded { _ in if let d = dragging { onSeek(d) }; dragging = nil })
        }
        .frame(height: 14)
        .onHover { hover = $0 }
        .animation(Tokens.quick, value: hover)
    }
}

// MARK: - Scroll wheel helper

extension View {
    /// Scroll-wheel deltas (positive = up / away), for knobs and faders.
    func onScrollWheel(_ handler: @escaping (Double) -> Void) -> some View {
        overlay(ScrollWheelCatcher(handler: handler))
    }
}

private struct ScrollWheelCatcher: NSViewRepresentable {
    let handler: (Double) -> Void
    func makeNSView(context: Context) -> CatcherView { let v = CatcherView(); v.handler = handler; return v }
    func updateNSView(_ v: CatcherView, context: Context) { v.handler = handler }
    final class CatcherView: NSView {
        var handler: ((Double) -> Void)?
        override func scrollWheel(with e: NSEvent) {
            let d = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
            handler?(Double(e.isDirectionInvertedFromDevice ? -d : d))
        }
        override func hitTest(_ point: NSPoint) -> NSView? {
            // Only take scroll events; clicks fall through to the SwiftUI view underneath.
            guard let e = NSApp.currentEvent, e.type == .scrollWheel else { return nil }
            return super.hitTest(point)
        }
    }
}
