import SummitKit
import SwiftUI

/// Bottom-centre toast for `ToastCenter` (solid surface + hairline edge; that's allowed for floating UI).
/// Esc or × dismisses; the action button (Undo) runs the toast's action.
public struct ToastOverlay: View {
    let center: ToastCenter
    public init(center: ToastCenter) { self.center = center }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack {
            Spacer()
            if let t = center.current {
                HStack(spacing: Tokens.s3) {
                    Image(systemName: t.isError ? "exclamationmark.triangle.fill" : "checkmark")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(t.isError ? Tokens.danger : Tokens.green)
                    Text(t.message).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(3)
                        .fixedSize(horizontal: false, vertical: true)
                    if let a = t.actionTitle {
                        FlatButton(a, compact: true) { center.runAction() }
                            .tip(a, key: t.shortcut)
                    }
                    Button { center.dismiss() } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }
                        .buttonStyle(.plain).foregroundStyle(Tokens.muted).tip("Dismiss", key: "Esc")
                        // (Esc is handled by the app's key monitor, after text fields: a toast must not take Esc from
                        // a focused field.)
                }
                .padding(.horizontal, Tokens.s4).padding(.vertical, 10)
                .frame(maxWidth: 560)
                .background(Tokens.menuBg)
                .overlay(Rectangle().strokeBorder(t.isError ? Tokens.danger.opacity(0.5) : Tokens.line, lineWidth: 1))
                .overlay(alignment: .top) { Rectangle().fill(t.isError ? Tokens.danger : Tokens.sign).frame(height: 1) }
                .shadow(color: .black.opacity(0.5), radius: 16, y: 6)
                .padding(.bottom, Tokens.s4)
                .transition(.move(edge: .bottom).combined(with: .opacity))
                .id(t.id)
            }
        }
        .animation(Tokens.smooth, value: center.current?.id)
        .allowsHitTesting(center.current != nil)
    }
}
