import AppKit
import SwiftUI

/// Small per-track marks drawn after the title in track tables (Lighting agent: "has a light show").
/// The app sets `hasLights`; post `changed` when the answer changes so visible rows redraw.
@MainActor
public enum TrackBadges {
    public static var hasLights: (String) -> Bool = { _ in false }
    public static let changed = Notification.Name("summit.trackBadges.changed")

    /// "  ⚑"-style suffix: a small light symbol in the accent colour.
    public static func lightsSuffix(size: CGFloat = 10) -> NSAttributedString {
        let a = NSMutableAttributedString(string: "  ")
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .medium)
            .applying(.init(paletteColors: [NSColor(Tokens.violet)]))
        if let img = NSImage(systemSymbolName: "light.beacon.max.fill", accessibilityDescription: "Light show")?
            .withSymbolConfiguration(cfg) {
            let att = NSTextAttachment()
            att.image = img
            att.bounds = CGRect(x: 0, y: -1.5, width: img.size.width, height: img.size.height)
            a.append(NSAttributedString(attachment: att))
        }
        return a
    }
}
