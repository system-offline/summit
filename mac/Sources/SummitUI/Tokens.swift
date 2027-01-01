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
    public static let muted = Color(hex: 0xA5A5AD)
    /// Tertiary text, disabled, placeholders: neutral dark-grey (WCAG AA readable in dark rooms without glare).
    public static let faint = Color(hex: 0x7B7B83)
    /// Brightest text: titles, the playing track (soft off-white rather than blinding #FFFFFF).
    public static let hi = Color(hex: 0xECECEF)

    /// 1 px dividers: neutral graphite hairline.
    public static let line = Color.white.opacity(0.13)
    /// Fainter dividers (row separators): white 6 %.
    public static let lineSoft = Color.white.opacity(0.06)

    /// Crisp silver-white "tube": outline button text/borders, focus, active text.
    public static let tube = Color(hex: 0xE2E2E6)

    // MARK: Seiko 5 GMT dual-hue semantic accents (3-step tonal ramps on Carbon Graphite)
    /// Primary interactive role — Cobalt Blue (muted wash, solid fill, APCA-legible Oklch-matched text).
    public static let cobaltWash = Color(hex: 0x3D63D8, opacity: 0.16)
    public static let cobaltFill = Color(hex: 0x3B5FD4)
    public static let cobaltText = Color(hex: 0x6C8FF5)
    /// Secondary / creative / discovery role — Amethyst Purple (muted wash, solid fill, APCA-legible Oklch-matched text).
    public static let amethystWash = Color(hex: 0x8F4EC6, opacity: 0.18)
    public static let amethystFill = Color(hex: 0x8B4EC7)
    public static let amethystText = Color(hex: 0xB07CE8)

    /// Primary interactive accent (active nav, focus rings, links, sort indicators).
    public static let sign = cobaltText
    public static let accent = cobaltText
    /// Steel teal: restrained tempo / BPM / quantize supporting accent.
    public static let cyan = Color(hex: 0x72B6CC)
    /// Emerald: booth telemetry (PLAY, SYNC, DB Ready).
    public static let green = Color(hex: 0x4CC38A)
    /// Amethyst: discovery, smart tags, active filters, harmonic/analysis highlights.
    public static let violet = amethystText
    /// Seiko GMT crimson: REC, errors, destructive actions.
    public static let danger = Color(hex: 0xDC4C5E)
    /// Amber: CUE, warnings, needs attention.
    public static let caution = Color(hex: 0xE0A045)
    /// Text on a bright / light fill.
    public static let ink = Color(hex: 0x0E0E10)
    /// Liked heart: Seiko GMT crimson.
    public static let like = Color(hex: 0xDC4C5E)
    /// Overlays (hovers, fills): neutral white hover; muted cobalt selection wash.
    public static func tint(_ opacity: Double) -> Color { Color.white.opacity(opacity) }
    public static let hover = tint(0.05)
    public static let selection = Color(hex: 0x3D63D8, opacity: 0.18)

    /// Map cluster palette (16): jewel-toned Cobalt, Amethyst, Steel Teal, Emerald, Crimson & Amber on #0A0A0C.
    public static let palette: [Color] = [0x5B82F0, 0xA876E8, 0x5FB4CC, 0x4CC38A, 0x7F6BE8, 0xDC5E78, 0xE0A045, 0x4D73D9,
                                          0xC08CF0, 0x52C4B0, 0x8C9EF5, 0xD46AA8, 0x6AAED9, 0x9B72CF, 0x72C99A, 0xC98A55].map { Color(hex: $0) }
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
    public static let cobaltWash = NSColor(Tokens.cobaltWash)
    public static let cobaltFill = NSColor(Tokens.cobaltFill)
    public static let cobaltText = NSColor(Tokens.cobaltText)
    public static let amethystWash = NSColor(Tokens.amethystWash)
    public static let amethystFill = NSColor(Tokens.amethystFill)
    public static let amethystText = NSColor(Tokens.amethystText)
    public static let cyan = NSColor(Tokens.cyan)
    public static let like = NSColor(Tokens.like)
    public static let sign = NSColor(Tokens.sign)
    public static let tube = NSColor(Tokens.tube)
    public static let selection = NSColor(Tokens.selection)
    public static let hover = NSColor(Tokens.tint(0.05))
}
