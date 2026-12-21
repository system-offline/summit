import SummitKit
import SummitUI
import SwiftUI

/// Local colours (warnings / the median bar). Tokens has no yellow; Ice Wire's warning is a pale amber.
enum TagColor {
    static let warn = Color(hex: 0xFFD36E)
}

/// A thin flat progress bar (track + fill). `indeterminate` sweeps.
struct FlatBar: View {
    var value: Double
    var color: Color = Tokens.sign
    var height: CGFloat = 4
    var indeterminate = false
    @State private var phase: CGFloat = -0.3
    @Environment(\.screenActive) private var active
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Rectangle().fill(Tokens.tint(0.08))
                if indeterminate {
                    Rectangle().fill(color).frame(width: g.size.width * 0.3)
                        .offset(x: g.size.width * phase)
                        .onChange(of: active, initial: true) { _, on in   // [fixedlayout] no 120 Hz sweep behind another screen (kept alive)
                            if on { withAnimation(.linear(duration: 1.1).repeatForever(autoreverses: false)) { phase = 1 } }
                            else { var t = Transaction(); t.disablesAnimations = true; withTransaction(t) { phase = -0.3 } }
                        }
                } else {
                    Rectangle().fill(color).frame(width: g.size.width * max(0, min(1, value)))
                        .shadow(color: color.opacity(0.5), radius: height > 6 ? 6 : 0)
                        .animation(Tokens.smooth, value: value)
                }
            }
            .clipped()
        }
        .frame(height: height)
    }
}

/// "Files  ▬▬▬▬──  99 / 1,308 · 7.6%"
struct MeterRow: View {
    var label: String
    var n: Int
    var of: Int
    var tip: String?
    var color: Color = Tokens.green
    var body: some View {
        HStack(spacing: Tokens.s3) {
            Text(label).font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(1).frame(width: 110, alignment: .leading)
            FlatBar(value: frac(n, of), color: color, height: 5)
            // Fixed-width number column so every bar ends at the same x (QA P3-32).
            Text("\(n.grouped) / \(of.grouped) · \(pctText(n, of))").font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                .lineLimit(1).fixedSize().frame(width: 150, alignment: .trailing)
        }
        .padding(.vertical, 3)
        .contentShape(Rectangle())
        .tip(tip)
    }
}

/// Small uppercase heading inside a section.
struct SubHead: View {
    var text: String
    var trailing: String? = nil
    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(text).labelStyle(10, color: Tokens.sign, tracking: 1.8)
            if let trailing { Text(trailing).font(Typo.mono(11)).foregroundStyle(Tokens.muted) }
            Spacer(minLength: 0)
        }
        .padding(.top, Tokens.s3).padding(.bottom, Tokens.s1)
    }
}

/// A plain-language hint paragraph.
struct Hint: View {
    var text: String
    var color: Color = Tokens.faint
    var body: some View {
        Text(text).font(Typo.body(11.5)).foregroundStyle(color).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
    }
}

/// An outcome line (green ✓ / red !) with a ×.
struct InlineMessage: View {
    var text: String
    var ok: Bool
    var onClose: (() -> Void)?
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: ok ? "checkmark" : "exclamationmark.triangle").font(.system(size: 10.5, weight: .semibold))
            Text(text).font(Typo.body(12)).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            Spacer(minLength: 0)
            if let onClose {
                Button(action: onClose) { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }
                    .buttonStyle(.plain).foregroundStyle(Tokens.faint).tip(L("tagging.close", en: "Close"))
            }
        }
        .foregroundStyle(ok ? Tokens.green : Tokens.danger)
        .padding(.vertical, Tokens.s1)
    }
}

/// An expandable list head: "▸ Missing files (7)" with a hairline. Open state is the caller's.
struct Disclosure<Content: View>: View {
    var title: String
    var color: Color = Tokens.tube
    @Binding var open: Bool
    @ViewBuilder var content: () -> Content
    @State private var hover = false
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { withAnimation(Tokens.quick) { open.toggle() } } label: {
                HStack(spacing: 6) {
                    Image(systemName: "chevron.right").font(.system(size: 9, weight: .bold))
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(Tokens.muted)
                    Text(title).labelStyle(10.5, color: hover ? Tokens.hi : color, tracking: 1.4)
                    Spacer()
                }
                .padding(.vertical, 7)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hover = $0 }
            Hairline(color: Tokens.lineSoft)
            if open { content().padding(.top, Tokens.s1).padding(.bottom, Tokens.s2) }
        }
    }
}

/// A "↻ Check again" button with a spinner while busy.
struct CheckButton: View {
    var busy: Bool
    var title: String = TG.checkAgain
    var action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if busy { ProgressView().controlSize(.mini).tint(Tokens.tube) } else { Image(systemName: "arrow.clockwise").font(.system(size: 10, weight: .semibold)) }
                Text(title.replacingOccurrences(of: "↻ ", with: ""))
            }
        }
        .buttonStyle(FlatButtonStyle(.outline, compact: true))
        .disabled(busy)
    }
}

