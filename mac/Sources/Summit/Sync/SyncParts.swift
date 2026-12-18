import SummitKit
import SummitUI
import SwiftUI

/// Status light: green = connected, ice = busy (pulses), dim = off.
struct SyncLED: View {
    var on: Bool
    var busy = false
    @State private var pulse = false
    var body: some View {
        let c = busy ? Tokens.tube : on ? Tokens.green : Tokens.faint.opacity(0.6)
        Circle().fill(c).frame(width: 7, height: 7)
            .shadow(color: on || busy ? c : .clear, radius: 3)
            .opacity(busy && pulse ? 0.35 : 1)
            .onAppear { if busy { withAnimation(.easeInOut(duration: 0.7).repeatForever()) { pulse = true } } }
            .onChange(of: busy) { _, b in
                if b { withAnimation(.easeInOut(duration: 0.7).repeatForever()) { pulse = true } }
                else { withAnimation(.default) { pulse = false } }
            }
    }
}

/// A thin progress line. `fraction == nil` and `running` → indeterminate sweep.
struct SyncProgress: View {
    var fraction: Double?
    var running = true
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
                } else if running {
                    TimelineView(.animation) { t in
                        let p = t.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.4) / 1.4
                        Rectangle().fill(color).frame(width: g.size.width * 0.3)
                            .offset(x: (g.size.width * 1.3) * p - g.size.width * 0.3)
                    }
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
        Text(text).font(Typo.body(12)).foregroundStyle(color)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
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
            FlatButton(L("sync.copyLog", en: "Copy log", ja: "ログをコピー"), icon: "doc.on.doc", kind: .ghost, compact: true) {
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
