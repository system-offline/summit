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
            Typo.dropFontCache()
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

    // MARK: AppKit fonts that render like the SwiftUI styles above
    //
    // [akplaylists] Two things SwiftUI does that a plain NSFont doesn't:
    //  - `.custom(name, size:)` scales with Dynamic Type and lands on whole points: a fractional size rounds to the nearest
    //    point, a half up (10.25 -> 10, 10.5 -> 11, 10.75 -> 11). `NSFont(name:size:)` takes the size exactly (text ~4 % narrower).
    //  - `.weight(_)` on the bundled variable fonts (Inter, Exo 2) sets the `wght` axis. An NSFont weight *trait*
    //    doesn't move the axis (medium / semibold drew as regular). Optical size (`opsz`) follows the point size.
    // Every AppKit port should take its fonts from here (`nsBody`, `nsMono`, `nsLabel`, `nsDisplay`, `nsFont`).

    /// The point size SwiftUI's `.custom(_:size:)` renders `size` at.
    /// [akdecks] Measured against SwiftUI Text (`swiftUISizeMatchesSwiftUIText`, Inter and Exo 2, 8.25-15.75): the
    /// nearest whole point, a half going up (9.25 → 9, 9.5 → 10, 9.75 → 10).
    public static func swiftUISize(_ size: CGFloat) -> CGFloat { size.rounded(.toNearestOrAwayFromZero) }

    /// The `wght` axis value SwiftUI uses for a `Font.Weight` / `NSFont.Weight`.
    public static func wght(_ w: NSFont.Weight) -> CGFloat {
        switch w {
        case .ultraLight: 200
        case .thin: 100
        case .light: 300
        case .medium: 500
        case .semibold: 600
        case .bold: 700
        case .heavy: 800
        case .black: 900
        default: 400
        }
    }

    /// [aklib] Fonts by (family, size, weight, mono). Main thread: a plain dictionary, no lock (draw() calls this on
    /// every display; the string key + lock cost 7.7 µs a call). Off main: its own locked dictionary.
    /// Fonts were registered: lookups made before (system-font stand-ins) are made again.
    static func dropFontCache() {
        nsLock.withLock { nsCache.removeAll() }
        if Thread.isMainThread { mainCache.removeAll() } else { DispatchQueue.main.async { mainCache.removeAll() } }
    }
    struct NSFontKey: Hashable { let family: String; let size: CGFloat; let weight: CGFloat; let mono: Bool }
    nonisolated(unsafe) private static var mainCache: [NSFontKey: NSFont] = [:]
    nonisolated(unsafe) private static var nsCache: [NSFontKey: NSFont] = [:]
    private static let nsLock = NSLock()

    /// `family` as SwiftUI's `.custom(family, size: size).weight(weight)` (+ `.monospacedDigit()` with `mono`) draws it.
    public static func nsFont(_ family: String, _ size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false) -> NSFont {
        let sz = swiftUISize(size)
        let key = NSFontKey(family: family, size: sz, weight: weight.rawValue, mono: mono)
        let main = Thread.isMainThread
        if main { if let f = mainCache[key] { return f } }
        if let f = nsLock.withLock({ nsCache[key] }) { if main { mainCache[key] = f }; return f }
        // Not registered (yet): the system font, cached until fonts are registered (`dropFontCache`), so a family that
        // is missing doesn't make a new font on every draw.
        guard let base = NSFont(name: family, size: sz) else {
            let f = mono ? NSFont.monospacedDigitSystemFont(ofSize: sz, weight: weight) : NSFont.systemFont(ofSize: sz, weight: weight)
            nsLock.withLock { nsCache[key] = f }
            if main { mainCache[key] = f }
            return f
        }
        var attrs: [NSFontDescriptor.AttributeName: Any] = [:]
        let axes = (CTFontCopyVariationAxes(base as CTFont) as? [[String: Any]]) ?? []
        func has(_ tag: Int) -> Bool { axes.contains { ($0[kCTFontVariationAxisIdentifierKey as String] as? Int) == tag } }
        let wghtTag = 0x7767_6874, opszTag = 0x6F70_737A
        var v: [NSNumber: NSNumber] = [:]
        if has(wghtTag) { v[NSNumber(value: wghtTag)] = NSNumber(value: Double(wght(weight))) }
        if has(opszTag) { v[NSNumber(value: opszTag)] = NSNumber(value: Double(sz)) }
        if !v.isEmpty { attrs[.variation] = v }
        if mono {
            attrs[.featureSettings] = [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                        NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]
        }
        var f = attrs.isEmpty ? base : (NSFont(descriptor: base.fontDescriptor.addingAttributes(attrs), size: sz) ?? base)
        if !has(wghtTag), weight != .regular {   // a static font: the weight trait picks the instance
            let d = f.fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: weight]])
            f = NSFont(descriptor: d, size: sz) ?? f
        }
        nsLock.withLock { nsCache[key] = f }
        if main { mainCache[key] = f }
        return f
    }

    /// `Typo.body(size, weight)`.
    public static func nsBody(_ size: CGFloat = 12.5, weight: NSFont.Weight = .regular) -> NSFont { nsFont("Inter", size, weight: weight) }
    /// `Typo.mono(size)`.
    public static func nsMono(_ size: CGFloat = 11.5, weight: NSFont.Weight = .regular) -> NSFont { nsFont("Inter", size, weight: weight, mono: true) }
    /// `Typo.label(size, weight)`: Exo 2, semibold by default.
    public static func nsLabel(_ size: CGFloat = 11, weight: NSFont.Weight = .semibold) -> NSFont { nsFont("Exo 2", size, weight: weight) }
    /// `Typo.display(size)`: Michroma.
    public static func nsDisplay(_ size: CGFloat = 18) -> NSFont { nsFont("Michroma", size) }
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
