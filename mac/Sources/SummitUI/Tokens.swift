import AppKit
import SwiftUI

/// Ice Wire design tokens (from src/summit/web/shared.css `:root` Ice Wire block and android ui/Theme.kt).
/// Use these, never literal colours. Areas are divided by `Tokens.line` hairlines or whitespace: no cards.
public enum Tokens {
    // MARK: colours
    /// Window background: near-black navy.
    public static let bg = Color(hex: 0x03060F)
    /// Side areas (sidebar, header strips): slightly lifted navy.
    public static let panel = Color(hex: 0x060C1C)
    /// Popovers, menus, sheets (solid surface + hairline edge are allowed there).
    public static let raised = Color(hex: 0x0C1A3A)
    public static let raised2 = Color(hex: 0x12244A)
    public static let surface = Color(red: 10 / 255, green: 20 / 255, blue: 44 / 255, opacity: 0.84)
    public static let menuBg = Color(red: 6 / 255, green: 12 / 255, blue: 30 / 255, opacity: 0.97)
    public static let mapBg = Color(hex: 0x02040A)
    public static let labelBg = Color(red: 3 / 255, green: 7 / 255, blue: 18 / 255, opacity: 0.86)

    /// Body text.
    public static let text = Color(hex: 0xE2EFFF)
    /// Secondary text, labels, inactive icons.
    public static let muted = Color(hex: 0x8EA8D6)
    /// Tertiary text, disabled, placeholders. [swshell] 0x4C6290 was 3.3:1 on the background: small print (counts, hints,
    /// section heads at 9.5-11 pt) was hard to read, more so on a dimmed screen in a dark room. Now 4.6:1 (WCAG AA: 4.5).
    public static let faint = Color(hex: 0x6078AA)
    /// Brightest text: titles, the playing track.
    public static let hi = Color.white

    /// 1 px dividers: rgba(47,123,255,.26).
    public static let line = Color(red: 47 / 255, green: 123 / 255, blue: 1, opacity: 0.26)
    /// Fainter dividers (row separators): white 7 %.
    public static let lineSoft = Color.white.opacity(0.07)

    /// Ice white "tube": outline button text/borders, focus, active text.
    public static let tube = Color(hex: 0xD8F6FF)
    /// Electric blue "sign": primary / accent / selection / like.
    public static let sign = Color(hex: 0x2F7BFF)
    public static let accent = sign
    public static let cyan = Color(hex: 0x7CC8FF)
    public static let green = Color(hex: 0x6FFFE0)
    public static let violet = Color(hex: 0x6E8BFF)
    public static let danger = Color(hex: 0xFF5D7A)
    /// Needs a look (amber): not an error, not fine.
    public static let caution = Color(hex: 0xFFC46B)
    /// Text on a tube / light fill.
    public static let ink = Color(hex: 0x020814)
    /// Like heart (Ice Wire: the sign blue).
    public static let like = sign
    /// Overlays (hovers, fills): rgb(226 239 255) at small opacities.
    public static func tint(_ opacity: Double) -> Color { Color(red: 226 / 255, green: 239 / 255, blue: 1, opacity: opacity) }
    public static let hover = tint(0.05)
    public static let selection = sign.opacity(0.24)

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
    public static let hi = NSColor.white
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
    public static let selection = NSColor(Tokens.sign.opacity(0.24))
    public static let hover = NSColor(Tokens.tint(0.05))
}
