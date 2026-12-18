import AppKit
import CoreText
import SwiftUI

/// Bundled fonts: Inter (text), Exo 2 (labels, buttons), Michroma (display titles). Registered once at launch
/// with CTFontManager from the app bundle's Resources/Fonts (or the source tree when run with `swift run`).
public enum SummitFonts {
    nonisolated(unsafe) private static var done = false
    public private(set) nonisolated(unsafe) static var registered: [String] = []

    /// Call once at launch (idempotent).
    public static func register() {
        guard !done else { return }
        done = true
        for dir in candidates() {
            guard let files = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else { continue }
            let ttfs = files.filter { ["ttf", "otf"].contains($0.pathExtension.lowercased()) }
            guard !ttfs.isEmpty else { continue }
            for f in ttfs {
                var err: Unmanaged<CFError>?
                if CTFontManagerRegisterFontsForURL(f as CFURL, .process, &err) { registered.append(f.lastPathComponent) }
            }
            return
        }
    }

    static func candidates() -> [URL] {
        var out: [URL] = []
        if let r = Bundle.main.resourceURL { out.append(r.appendingPathComponent("Fonts")) }
        // swift run / swift build: the source tree next to this file.
        out.append(URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("Fonts"))
        return out
    }
}

/// Type scale. Text in Inter; labels/buttons in Exo 2 (uppercase, tracked); titles in Michroma.
public enum Typo {
    /// Body text, table rows: Inter 12.5.
    public static func body(_ size: CGFloat = 12.5, _ weight: Font.Weight = .regular) -> Font { .custom("Inter", size: size).weight(weight) }
    /// Small secondary text: Inter 11.
    public static let small = body(11)
    /// Monospaced digits (times, BPM).
    public static func mono(_ size: CGFloat = 11.5) -> Font { .custom("Inter", size: size).monospacedDigit() }
    /// Labels, buttons, section heads: Exo 2 semibold; use with `.textCase(.uppercase).tracking(…)` via `.label()`.
    public static func label(_ size: CGFloat = 11, _ weight: Font.Weight = .semibold) -> Font { .custom("Exo 2", size: size).weight(weight) }
    /// Display titles (screen titles): Michroma.
    public static func display(_ size: CGFloat = 18) -> Font { .custom("Michroma", size: size) }

    public static func nsBody(_ size: CGFloat = 12.5, weight: NSFont.Weight = .regular) -> NSFont {
        let base = NSFont(name: "Inter", size: size) ?? .systemFont(ofSize: size)
        guard weight != .regular else { return base }
        let d = base.fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: weight]])
        return NSFont(descriptor: d, size: size) ?? base
    }
    public static func nsMono(_ size: CGFloat = 11.5) -> NSFont {
        let f = nsBody(size)
        let d = f.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                       NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        return NSFont(descriptor: d, size: size) ?? f
    }
    public static func nsLabel(_ size: CGFloat = 11) -> NSFont {
        let base = NSFont(name: "Exo 2", size: size) ?? .systemFont(ofSize: size, weight: .semibold)
        let d = base.fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.semibold]])
        return NSFont(descriptor: d, size: size) ?? base
    }
}

public extension View {
    /// Section/label style: Exo 2, uppercase, tracked, muted.
    func labelStyle(_ size: CGFloat = 10.5, color: Color = Tokens.muted, tracking: CGFloat = 1.4) -> some View {
        font(Typo.label(size)).textCase(.uppercase).tracking(tracking).foregroundStyle(color)
    }
    /// Screen title style: Michroma, uppercase, bright, with the faint sign-blue glow of the web titles.
    func titleStyle(_ size: CGFloat = 17) -> some View {
        font(Typo.display(size)).textCase(.uppercase).tracking(1.2).foregroundStyle(Tokens.hi)
            .shadow(color: Tokens.sign.opacity(0.55), radius: 8)
    }
}
