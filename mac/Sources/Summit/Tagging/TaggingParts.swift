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
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Rectangle().fill(Tokens.tint(0.08))
                if indeterminate {
                    Rectangle().fill(color).frame(width: g.size.width * 0.3)
                        .offset(x: g.size.width * phase)
                        .onAppear { withAnimation(.linear(duration: 1.1).repeatForever(autoreverses: false)) { phase = 1 } }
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
                    .buttonStyle(.plain).foregroundStyle(Tokens.faint).tip(L("tagging.close", en: "Close", ja: "閉じる"))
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

// MARK: - Lock row (shared by Library health and Lock & backups)

/// The user's rekordbox lock: state, what it means, and the buttons. Only these buttons ever change it.
struct LockRow: View {
    @Bindable var m: TaggingModel
    var compact = false
    @Environment(ToastCenter.self) private var toasts
    @State private var askUnlock = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: Tokens.s3) {
                Image(systemName: locked ? "lock.fill" : "lock.open.fill")
                    .font(.system(size: compact ? 13 : 16, weight: .semibold))
                    .foregroundStyle(locked ? Tokens.tube : TagColor.warn)
                    .shadow(color: (locked ? Tokens.sign : TagColor.warn).opacity(0.6), radius: 6)
                Text(stateText).font(Typo.body(compact ? 12.5 : 13.5, .medium)).foregroundStyle(locked ? Tokens.text : TagColor.warn)
                    .lineLimit(2)
                Spacer(minLength: Tokens.s2)
                if m.lock == nil {
                    ProgressView().controlSize(.small)
                } else if locked {
                    FlatButton(TG.unlockOnce, icon: "lock.open", compact: true) {
                        Task { await m.userSetLock(locked: false, once: true, toasts: toasts) }
                    }
                    .tip(TG.unlockOnceTip).disabled(m.lockBusy)
                    FlatButton(L("rbl.unlock"), kind: .ghost, compact: true) { askUnlock = true }
                        .tip(TG.unlockTip).disabled(m.lockBusy)
                } else {
                    FlatButton(L("rbl.lock"), icon: "lock.fill", kind: .primary, compact: true) {
                        Task { await m.userSetLock(locked: true, once: false, toasts: toasts) }
                    }
                    .tip(TG.lockTip).disabled(m.lockBusy)
                }
            }
            if !compact { Hint(text: L("rbl.hint"), color: Tokens.muted) }
            if m.running {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "exclamationmark.triangle").font(.system(size: 10.5, weight: .semibold))
                    Text(TG.rbOpen).font(Typo.body(12)).fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(TagColor.warn)
            }
        }
        .alert(L("rbl.unlock"), isPresented: $askUnlock) {
            Button(L("rbl.unlock")) { Task { await m.userSetLock(locked: false, once: false, toasts: toasts) } }
            Button(L("cancel"), role: .cancel) {}
        } message: {
            Text(L("rbl.unlockQ"))
        }
    }

    private var locked: Bool { m.lock?.locked ?? true }
    private var stateText: String {
        guard let l = m.lock else { return L("tgs.checking") }
        if l.locked { return L("rbl.locked").replacingOccurrences(of: "🔒 ", with: "") }
        return l.once ? TG.onceState : L("rbl.open").replacingOccurrences(of: "🔓 ", with: "")
    }
}
