import Observation
import SwiftUI

/// The help layer (PARITY 1.12): hints on every screen, off by default. Toggle in Settings or with ⌃⌥⇧D.
/// Screens show hints with `HelpHint("Drag pans · scroll zooms …")`; each hint's × turns the whole layer off.
@MainActor @Observable
public final class HelpLayer {
    public static let shared = HelpLayer()
    public var isOn: Bool = UserDefaults.standard.bool(forKey: "summit.help") {
        didSet { UserDefaults.standard.set(isOn, forKey: "summit.help") }
    }
    public func toggle() { isOn.toggle() }
}

/// A help hint: a quiet line of text with an info glyph and a × (hides every hint). Renders nothing when help is off.
public struct HelpHint: View {
    let text: String
    let onHide: (() -> Void)?
    public init(_ text: String, onHide: (() -> Void)? = nil) { self.text = text; self.onHide = onHide }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if HelpLayer.shared.isOn {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "info.circle").font(.system(size: 10)).foregroundStyle(Tokens.sign)
                Text(text).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                Button {
                    HelpLayer.shared.isOn = false
                    onHide?()
                } label: { Image(systemName: "xmark").font(.system(size: 8, weight: .bold)) }
                .buttonStyle(.plain).foregroundStyle(Tokens.faint).tip(L("helpHide"))
            }
            .transition(.opacity)
        }
    }
}
