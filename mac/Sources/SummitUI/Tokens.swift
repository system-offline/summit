import AppKit
import SwiftUI

/// Carbon Graphite design tokens (neutral matte dark greys & carbon blacks for Space Black / Dark Grey MacBook Pro,
/// tuned to ease eye strain in dark booths while letting RGB waveforms and hot cues carry color).
/// Use these, never literal colours. Areas are divided by `Tokens.line` hairlines or whitespace: no cards.
public enum Tokens {
    // MARK: colours
    /// Window background: soft carbon black (zero blue cast).
    public static let bg = Color(hex: 0x0E0E10)
    /// Side areas (sidebar, header strips): matte dark graphite.
    public static let panel = Color(hex: 0x151518)
    /// Popovers, menus, sheets (solid surface + hairline edge are allowed there).
    public static let raised = Color(hex: 0x1E1E22)
    public static let raised2 = Color(hex: 0x27272C)
    public static let surface = Color(red: 24 / 255, green: 24 / 255, blue: 28 / 255, opacity: 0.90)
    public static let menuBg = Color(red: 20 / 255, green: 20 / 255, blue: 24 / 255, opacity: 0.97)
    public static let mapBg = Color(hex: 0x0A0A0C)
    public static let labelBg = Color(red: 15 / 255, green: 15 / 255, blue: 18 / 255, opacity: 0.88)

    /// Body text: soft neutral off-white (eases contrast fatigue vs glaring pure white).
    public static let text = Color(hex: 0xD4D4D8)
    /// Secondary text, labels, inactive icons: neutral mid-grey.
    public static let muted = Color(hex: 0x94949D)
    /// Tertiary text, disabled, placeholders: neutral dark-grey (readable in dark rooms without glare).
    public static let faint = Color(hex: 0x6E6E77)
    /// Brightest text: titles, the playing track (soft off-white rather than blinding #FFFFFF).
    public static let hi = Color(hex: 0xECECEF)

    /// 1 px dividers: neutral graphite hairline.
    public static let line = Color.white.opacity(0.13)
    /// Fainter dividers (row separators): white 6 %.
    public static let lineSoft = Color.white.opacity(0.06)

    /// Crisp silver-white "tube": outline button text/borders, focus, active text.
    public static let tube = Color(hex: 0xE2E2E6)
    /// Primary interactive accent: refined neutral titanium-silver (replaces distracting electric blue).
    public static let sign = Color(hex: 0xA8ABB4)
    public static let accent = sign
    public static let cyan = Color(hex: 0x7EB4CE)
    public static let green = Color(hex: 0x52C98A)
    public static let violet = Color(hex: 0x9B8CE0)
    public static let danger = Color(hex: 0xE05A6D)
    /// Needs a look (amber): not an error, not fine.
    public static let caution = Color(hex: 0xE5A84B)
    /// Text on a bright / light fill.
    public static let ink = Color(hex: 0x0E0E10)
    /// Like heart: subtle warm rose.
    public static let like = Color(hex: 0xE06C7A)
    /// Overlays (hovers, fills): neutral white at small opacities.
    public static func tint(_ opacity: Double) -> Color { Color.white.opacity(opacity) }
    public static let hover = tint(0.05)
    public static let selection = Color.white.opacity(0.14)

    /// Map cluster palette (16), Ice Wire.
    public static let palette: [Color] = [0x2F7BFF, 0x7CC8FF, 0x6FFFE0, 0xA48BFF, 0xD8F6FF, 0x38B6FF, 0x5CE1E6, 0x6E8BFF,
                                          0x9FE8FF, 0x4F6DFF, 0x3DFFC0, 0xC6D8FF, 0x00D2FF, 0x8EF0FF, 0x7A7DFF, 0xB8F2FF].map { Color(hex: $0) }
    public static func paletteColor(_ i: Int) -> Color { palette[((i % palette.count) + palette.count) % palette.count] }

    // MARK: spacing (4/8/12/16 grid)
    public static let s1: CGFloat = 4
    public static let s2: CGFloat = 8
    public static let s3: CGFloat = 12
    public static let s4: CGFloat = 16
    public static let s6: CGFloat = 24
    public static let s8: CGFloat = 32

    /// Corner radius for controls (Ice Wire is nearly square).
    public static let radius: CGFloat = 3
    public static let radiusLarge: CGFloat = 4

    // MARK: sizes
    public static let rowHeight: CGFloat = 26
    public static let sidebarWidth: CGFloat = 200
    public static let playerBarHeight: CGFloat = 64
    public static let topBarHeight: CGFloat = 44

    // MARK: motion
    public static let quick = Animation.easeOut(duration: 0.12)
    public static let smooth = Animation.spring(response: 0.28, dampingFraction: 0.9)
}

public extension Color {
    init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255, opacity: opacity)
    }
}

/// AppKit versions of the tokens (NSTableView cells, AppKit drawing).
public enum NSTokens {
    public static let bg = NSColor(Tokens.bg)
    public static let panel = NSColor(Tokens.panel)
    public static let raised = NSColor(Tokens.raised)
    public static let text = NSColor(Tokens.text)
    public static let muted = NSColor(Tokens.muted)
    public static let faint = NSColor(Tokens.faint)
    public static let hi = NSColor(Tokens.hi)
    public static let line = NSColor(Tokens.line)
    /// `line` as it looks on `bg`, without transparency (for a line with something behind it).
    public static let solidLine: NSColor = {
        let l = line.usingColorSpace(.sRGB)!, b = bg.usingColorSpace(.sRGB)!, a = l.alphaComponent
        func m(_ x: CGFloat, _ y: CGFloat) -> CGFloat { x * a + y * (1 - a) }
        return NSColor(srgbRed: m(l.redComponent, b.redComponent), green: m(l.greenComponent, b.greenComponent), blue: m(l.blueComponent, b.blueComponent), alpha: 1)
    }()
    public static let lineSoft = NSColor(Tokens.lineSoft)
    public static let sign = NSColor(Tokens.sign)
    public static let tube = NSColor(Tokens.tube)
    public static let selection = NSColor(Tokens.selection)
    public static let hover = NSColor(Tokens.tint(0.05))
}
