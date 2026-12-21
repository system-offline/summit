import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Status light: green = connected, ice = busy (blinks), dim = off.
/// [uifix] The busy blink is a stepped 2 Hz blink on the shared clock: a repeatForever animation re-rendered the
/// whole window every display frame.
struct SyncLED: View {
    var on: Bool
    var busy = false
    @Environment(\.screenActive) private var screenActive   // [aksearch] no blink while the screen is kept away (veiled)
    var body: some View {
        let c = busy ? Tokens.tube : on ? Tokens.green : Tokens.faint.opacity(0.6)
        PerformBlink(active: busy && screenActive) { lit in
            Circle().fill(c).frame(width: 7, height: 7)
                .shadow(color: on || busy ? c : .clear, radius: 3)
                .opacity(busy && !lit ? 0.35 : 1)
        }
    }
}

/// A thin progress line. `fraction == nil` and `running` → indeterminate sweep.
struct SyncProgress: View {
    var fraction: Double?
    var running = true
    @Environment(\.screenActive) private var screenActive   // [aksearch] no sweep while kept away (veiled)
    var color: Color = Tokens.sign
    var height: CGFloat = 3
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Rectangle().fill(Tokens.tint(0.08))
                if let f = fraction {
                    Rectangle().fill(color).frame(width: g.size.width * min(max(f, 0), 1))
                        .shadow(color: color.opacity(0.7), radius: 3)
                        .animation(Tokens.smooth, value: f)
                } else if running && screenActive {
                    // [uifix] Core Animation runs the sweep (no SwiftUI update per frame: a TimelineView(.animation)
                    // here re-laid out the whole window 120× a second while anything loaded)
                    SyncSweep(color: NSColor(color))
                } else {
                    Rectangle().fill(color)
                }
            }
            .clipped()
        }
        .frame(height: height)
    }
}

/// "88 GB free of 238 GB" with a used-space line.
struct SyncStorage: View {
    var free: Double?
    var capacity: Double?
    var body: some View {
        if let cap = capacity, cap > 0 {
            let free = self.free ?? 0
            VStack(alignment: .leading, spacing: 4) {
                SyncProgress(fraction: (cap - free) / cap, running: false, color: (cap - free) / cap > 0.92 ? Tokens.danger : Tokens.cyan, height: 3)
                Text(L("sy.free", ["f": SyncFmt.bytes(free), "c": SyncFmt.bytes(cap)])).font(Typo.small).foregroundStyle(Tokens.muted)
            }
        }
    }
}

/// A flat checkbox (no system bezel).
struct SyncCheck: View {
    var on: Bool
    var enabled = true
    var body: some View {
        Image(systemName: on ? "checkmark.square.fill" : "square")
            .font(.system(size: 13, weight: .regular))
            .foregroundStyle(on ? Tokens.sign : Tokens.muted)
            .opacity(enabled ? 1 : 0.35)
    }
}

/// A section title in the Ice Wire label style with an optional trailing control.
struct SyncHead<Trailing: View>: View {
    let title: String
    let trailing: Trailing
    init(_ title: String, @ViewBuilder trailing: () -> Trailing = { EmptyView() }) { self.title = title; self.trailing = trailing() }
    var body: some View {
        HStack(spacing: Tokens.s2) {
            Text(title).labelStyle(11, color: Tokens.tube, tracking: 1.8)
            Spacer(minLength: Tokens.s2)
            trailing
        }
        .frame(minHeight: 28)
    }
}

/// A key / value line in a table (preview, about).
struct SyncKV: View {
    let key: String
    let value: String
    var valueColor: Color = Tokens.text
    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(key).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
            Spacer(minLength: Tokens.s4)
            Text(value).font(Typo.mono(12.5)).foregroundStyle(valueColor).multilineTextAlignment(.trailing)
        }
        .padding(.vertical, 5)
        .overlay(alignment: .top) { Hairline(color: Tokens.lineSoft) }
    }
}

/// One settings-style option: title + explanation on the left, the control on the right, hairline above.
struct SyncOption<Control: View>: View {
    let title: String
    var subtitle: String? = nil
    let control: Control
    init(_ title: String, subtitle: String? = nil, @ViewBuilder control: () -> Control) {
        self.title = title; self.subtitle = subtitle; self.control = control()
    }
    var body: some View {
        HStack(alignment: .center, spacing: Tokens.s4) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Typo.body(13, .medium)).foregroundStyle(Tokens.text)
                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control
        }
        .padding(.vertical, 10)
        .overlay(alignment: .top) { Hairline(color: Tokens.lineSoft) }
    }
}

/// Plain-language notes and errors.
struct SyncNote: View {
    enum Kind { case info, error, ok, warn }
    let text: String
    var kind: Kind = .info
    var body: some View {
        // [akshell] AppKit selectable text: SwiftUI's `.textSelection` field invalidates its own size now and then,
        // which re-laid out an idle Settings screen about once a second.
        SelectableLabel(text: text, font: Typo.nsBody(12), color: NSColor(color), lines: 0, truncation: .byWordWrapping)
            .fixedSize(horizontal: false, vertical: true)
    }
    var color: Color {
        switch kind { case .info: return Tokens.muted; case .error: return Tokens.danger; case .ok: return Tokens.green; case .warn: return Color(syncHex: 0xFFC46B) }
    }
}

/// Scrollable job log with auto-scroll to the newest line and a Copy button.
struct SyncLog: View {
    let lines: [String]
    var height: CGFloat = 160
    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        ForEach(Array(lines.enumerated()), id: \.offset) { i, l in
                            Text(l).font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(l.hasPrefix("FAIL") || l.hasPrefix("Traceback") ? Tokens.danger : l.hasPrefix("-") ? Tokens.muted : Tokens.text)
                                .frame(maxWidth: .infinity, alignment: .leading).id(i)
                        }
                    }
                    .textSelection(.enabled)
                    .padding(6)
                }
                .frame(height: height)
                .background(Tokens.ink.opacity(0.6))
                .overlay(Rectangle().strokeBorder(Tokens.lineSoft, lineWidth: 1))
                .onChange(of: lines.count) { _, n in if n > 0 { proxy.scrollTo(n - 1, anchor: .bottom) } }
                .onAppear { if !lines.isEmpty { proxy.scrollTo(lines.count - 1, anchor: .bottom) } }
            }
            FlatButton(L("sync.copyLog", en: "Copy log"), icon: "doc.on.doc", kind: .ghost, compact: true) {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(lines.joined(separator: "\n"), forType: .string)
            }
            .disabled(lines.isEmpty)
        }
    }
}

extension Color {
    init(syncHex hex: UInt32) {
        self.init(red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }
}

/// The indeterminate sweep: a CALayer moved by a repeating CABasicAnimation (rendered by the window server).
struct SyncSweep: NSViewRepresentable {
    var color: NSColor
    func makeNSView(context: Context) -> SyncSweepView { let v = SyncSweepView(); v.color = color; return v }
    func updateNSView(_ v: SyncSweepView, context: Context) { v.color = color }
}

final class SyncSweepView: NSView {
    private let bar = CALayer()
    var color: NSColor = .white { didSet { bar.backgroundColor = color.cgColor } }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        layer?.masksToBounds = true
        layer?.addSublayer(bar)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func layout() {
        super.layout()
        let w = bounds.width * 0.3
        CATransaction.begin(); CATransaction.setDisableActions(true)
        bar.anchorPoint = CGPoint(x: 0, y: 0)
        bar.frame = CGRect(x: -w, y: 0, width: w, height: bounds.height)
        CATransaction.commit()
        bar.removeAnimation(forKey: "sweep")
        let a = CABasicAnimation(keyPath: "position.x")
        a.fromValue = -w
        a.toValue = bounds.width
        a.duration = 1.4
        a.repeatCount = .infinity
        bar.add(a, forKey: "sweep")
    }
}
