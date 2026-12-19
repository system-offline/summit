import AppKit
import SwiftUI

/// Small per-track marks drawn after the title in track tables (Lighting agent: "has a light show").
/// The app sets `hasLights`; post `changed` when the answer changes so visible rows redraw.
@MainActor
public enum TrackBadges {
    public static var hasLights: (String) -> Bool = { _ in false }
    public static let changed = Notification.Name("summit.trackBadges.changed")
    /// Stems (StemsQueue): cached stems, or queued / separating now. nil = nothing to show.
    public static var stems: (String) -> TrackStemsBadge? = { _ in nil }

    /// Small waveform after the title: waveform (faint) when the stems are cached, hourglass (accent) while queued or separating.
    public static func stemsSuffix(_ b: TrackStemsBadge, size: CGFloat = 9.5) -> NSAttributedString {
        let a = NSMutableAttributedString(string: "  ")
        let color = b == .ready ? NSColor(Tokens.faint) : NSColor(Tokens.tube)
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .medium).applying(.init(paletteColors: [color]))
        let name = b == .ready ? "waveform" : "hourglass"
        if let img = (NSImage(systemSymbolName: name, accessibilityDescription: b == .ready ? "Stems ready" : "Preparing stems")
                      ?? NSImage(systemSymbolName: "waveform", accessibilityDescription: nil))?.withSymbolConfiguration(cfg) {
            let att = NSTextAttachment()
            att.image = img
            att.bounds = CGRect(x: 0, y: -1.5, width: img.size.width, height: img.size.height)
            a.append(NSAttributedString(attachment: att))
        }
        return a
    }

    /// [library] Pairs ("Mixes well with"): `.partner` = pairs with a track on a deck now, `.paired` = has pairs.
    public static var pair: (String) -> TrackPairBadge? = { _ in nil }

    /// [library] A small link after the title: cyan when it pairs with a loaded track, faint when it has pairs.
    public static func pairSuffix(_ b: TrackPairBadge, size: CGFloat = 9.5) -> NSAttributedString {
        let a = NSMutableAttributedString(string: "  ")
        let color = b == .partner ? NSColor(Tokens.cyan) : NSColor(Tokens.faint)
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .semibold).applying(.init(paletteColors: [color]))
        if let img = NSImage(systemSymbolName: "link", accessibilityDescription: b == .partner ? "Pairs with a loaded track" : "Has pairs")?
            .withSymbolConfiguration(cfg) {
            let att = NSTextAttachment()
            att.image = img
            att.bounds = CGRect(x: 0, y: -1.5, width: img.size.width, height: img.size.height)
            a.append(NSAttributedString(attachment: att))
        }
        return a
    }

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

/// A track's stems state for the row glyph.
public enum TrackStemsBadge: Sendable { case ready, working }

/// [library] A track's pair mark.
public enum TrackPairBadge: Sendable { case partner, paired }
