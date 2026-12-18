import SummitUI
import SwiftUI

/// A deck button. Drawn by the current `PerformDeckStyle`; disabled ones stay hoverable and say why when clicked.
/// `role` lets a style give PLAY and on/off features their own shape; `blink` is the CDJ "waiting" blink;
/// `badge` is a small SF symbol after the title (the crown on a tempo-master SYNC).
struct PerformDeckButton: View {
    var title: String = ""
    var icon: String?
    var lit = false
    var blink = false
    var role: PerformDeckRole = .plain
    var badge: String?
    var color: Color = Tokens.sign
    var reason: String?
    var help: String
    var width: CGFloat?
    var height: CGFloat = 26
    var onRefuse: (String) -> Void = { _ in }
    let action: () -> Void

    var body: some View {
        Button {
            if let reason { onRefuse(reason) } else { action() }
        } label: {
            EmptyView()
        }
        .buttonStyle(PerformDeckKeyStyle(face: PerformDeckFace(title: title, icon: icon, lit: lit, blink: blink, role: role,
                                                               badge: badge, color: color, enabled: reason == nil,
                                                               width: width, height: height)))
        .help(reason.map { "\(help)\n\($0)" } ?? help)
        .accessibilityLabel(title.isEmpty ? help : title)
    }
}

/// Everything a style needs to draw one key.
struct PerformDeckFace {
    var title: String
    var icon: String?
    var lit: Bool
    var blink: Bool
    var role: PerformDeckRole
    var badge: String?
    var color: Color
    var enabled: Bool
    var width: CGFloat?
    var height: CGFloat
}

struct PerformDeckKeyStyle: ButtonStyle {
    let face: PerformDeckFace
    func makeBody(configuration: Configuration) -> some View {
        PerformDeckKey(face: face, pressed: configuration.isPressed)
    }
}

/// Draws a key in the current style, with hover / press / lit / blink / disabled states.
struct PerformDeckKey: View {
    let face: PerformDeckFace
    let pressed: Bool
    @State private var hover = false
    @Environment(\.performDeckRail) private var inRail

    var body: some View {
        PerformBlink(active: face.blink && !face.lit) { on in
            switch PerformDeckStyle.current {
            case .classic: classic
            case .a: rings(blinkOn: on)
            case .b: signal(blinkOn: on)
            case .c: rail(blinkOn: on)
            }
        }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .animation(Tokens.quick, value: hover)
        .animation(Tokens.quick, value: face.lit)
    }

    private var live: Bool { face.enabled && hover }

    private var label: some View {
        HStack(spacing: 4) {
            if let icon = face.icon {
                Image(systemName: icon).font(.system(size: face.role == .play ? (PerformDeckStyle.current == .b ? 14 : 12) : 11, weight: .semibold))
            }
            if !face.title.isEmpty { Text(face.title).font(Typo.label(10)).tracking(1).lineLimit(1).fixedSize() }
            if let badge = face.badge { Image(systemName: badge).font(.system(size: 8, weight: .bold)) }
        }
    }

    // MARK: classic (today's look)

    private var classic: some View {
        let f = face
        return label
            .foregroundStyle(f.lit ? Tokens.hi : live ? Tokens.hi : Tokens.tube)
            .padding(.horizontal, 7)
            .frame(width: f.width, height: f.height)
            .frame(minWidth: 28)
            .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(f.lit ? f.color.opacity(0.32) : live ? Tokens.tint(0.07) : .clear))
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(f.lit ? f.color : Tokens.tube.opacity(live ? 0.55 : 0.28), lineWidth: 1))
            .shadow(color: f.lit ? f.color.opacity(0.55) : .clear, radius: f.lit ? 5 : 0)
            .opacity(f.enabled ? 1 : 0.38)
    }

    // MARK: A · Rings

    @ViewBuilder private func rings(blinkOn: Bool) -> some View {
        let f = face
        if f.role == .play {
            PerformRingKey(content: AnyView(label), color: f.color, lit: f.lit, blink: f.blink, blinkOn: blinkOn,
                           filled: false, enabled: f.enabled, hover: live, pressed: pressed, size: f.height + 6)
        } else {
            let showLED = f.role == .toggle && f.title.count > 1   // worded features only (not 1 / 2 / 4 / 8 or icons)
            let ledOn = f.lit || (f.blink && blinkOn)
            HStack(spacing: 4) {
                if showLED {
                    Circle().fill(ledOn ? f.color : Tokens.tint(0.16))
                        .frame(width: 4, height: 4)
                        .shadow(color: ledOn ? f.color : .clear, radius: 3)
                }
                label
            }
            .foregroundStyle(f.lit ? Tokens.hi : live ? Tokens.hi : Tokens.tube.opacity(0.85))
            .padding(.horizontal, 6)
            .frame(width: f.width, height: f.height)
            .frame(minWidth: 28)
            .background(Capsule().fill(pressed ? f.color.opacity(0.26) : f.lit ? f.color.opacity(0.13) : live ? Tokens.tint(0.06) : .clear))
            .overlay(Capsule().strokeBorder(f.lit ? f.color.opacity(0.85) : Tokens.tube.opacity(live ? 0.5 : 0.22),
                                            style: StrokeStyle(lineWidth: 1, dash: f.enabled ? [] : [2.5, 2.5])))
            .shadow(color: f.lit ? f.color.opacity(0.18) : .clear, radius: 4)
            .opacity(f.enabled ? 1 : 0.42)
            .performPress(pressed)
        }
    }

    // MARK: B · Signal

    private func signal(blinkOn: Bool) -> some View {
        let f = face
        let hero = f.role == .play
        let barOn = f.lit || (f.blink && blinkOn)
        let barH: CGFloat = pressed ? (hero ? 4 : 3) : hero ? 3 : 2
        return label
            .foregroundStyle(f.lit ? Tokens.hi : !f.enabled ? Tokens.faint : live ? Tokens.hi : Tokens.tube.opacity(0.78))
            .offset(y: pressed ? 1 : 0)
            .padding(.horizontal, hero ? 12 : 6)
            .frame(width: f.width.map { hero ? max($0, 46) : $0 } ?? (hero ? 46 : nil), height: f.height)
            .frame(minWidth: 26)
            .background {
                // Light spilling up from the bar when lit; a faint wash on hover.
                LinearGradient(colors: [f.color.opacity(f.lit ? (hero ? 0.34 : 0.18) : 0), .clear], startPoint: .bottom, endPoint: .top)
                    .overlay(live && !f.lit ? Tokens.tint(0.04) : .clear)
            }
            .overlay(alignment: .bottom) {
                Group {
                    if f.enabled {
                        // blink "on" = the colour without glow or spill, so it never reads as lit
                        Capsule().fill(f.lit ? f.color : barOn ? f.color.opacity(0.7) : f.blink ? f.color.opacity(0.22) : Tokens.tint(live ? 0.38 : hero ? 0.2 : 0.13))
                            .shadow(color: f.lit ? f.color.opacity(0.9) : .clear, radius: 4)
                    } else {
                        Capsule().stroke(Tokens.faint, style: StrokeStyle(lineWidth: 1, dash: [1.5, 2.5])).frame(height: 1)
                    }
                }
                .frame(height: barH)
                .padding(.horizontal, 3)
            }
    }

    // MARK: C · Rail

    @ViewBuilder private func rail(blinkOn: Bool) -> some View {
        let f = face
        if f.role == .play {
            PerformLEDKey(content: AnyView(label), color: f.color, lit: f.lit, blink: f.blink, blinkOn: blinkOn,
                          filled: false, enabled: f.enabled, hover: live, pressed: pressed, width: f.width ?? 44, height: f.height + 4)
        } else {
            let ledOn = f.lit || (f.blink && blinkOn)
            label
                .foregroundStyle(f.lit ? Tokens.hi : live ? Tokens.hi : Tokens.tube.opacity(0.85))
                .padding(.horizontal, 8)
                .frame(width: f.width, height: f.height)
                .frame(minWidth: 28)
                .background(pressed ? f.color.opacity(0.34) : f.lit ? f.color.opacity(0.18) : live ? Tokens.tint(0.06) : .clear)
                .overlay(alignment: .top) {
                    if ledOn {
                        Rectangle().fill(f.color).frame(height: 2).shadow(color: f.color, radius: 3)
                    }
                }
                .overlay(alignment: .leading) { if inRail { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) } }
                .overlay {
                    if !inRail {
                        RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder, lineWidth: 1)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: inRail ? 0 : Tokens.radius))
                .opacity(f.enabled ? 1 : 0.4)
        }
    }
}

// MARK: - hero keys shared by PLAY and CUE

/// Style A hero: a round key with a lit ring (CDJ-3000 / XDJ-AZ). `filled` = held (CUE down).
struct PerformRingKey: View {
    let content: AnyView
    let color: Color
    let lit: Bool
    let blink: Bool
    let blinkOn: Bool
    let filled: Bool
    let enabled: Bool
    let hover: Bool
    let pressed: Bool
    let size: CGFloat

    var body: some View {
        let ringOn = lit || (blink && blinkOn)
        // Blink "on" is the colour at 70 % without glow, so a still never mistakes a waiting key for a lit one.
        let ring: Color = !enabled ? Tokens.tube.opacity(0.18) : lit ? color : ringOn ? color.opacity(0.7) : blink ? color.opacity(0.22) : Tokens.tube.opacity(hover ? 0.55 : 0.28)
        content
            .foregroundStyle(filled ? Tokens.ink : lit ? Tokens.hi : ringOn ? color : hover ? Tokens.hi : Tokens.tube)
            .frame(width: size, height: size)
            .background(Circle().fill(filled ? color : lit ? color.opacity(0.16) : hover && enabled ? Tokens.tint(0.06) : Tokens.bg))
            .overlay(Circle().strokeBorder(ring, lineWidth: lit ? 2 : 1.5))
            .overlay(Circle().strokeBorder(Color.white.opacity(lit ? 0.35 : 0), lineWidth: 0.5).padding(2.5))   // inner gloss
            .shadow(color: lit ? color.opacity(0.75) : .clear, radius: 7)
            .opacity(enabled ? 1 : 0.42)
            .performPress(pressed, scale: 0.9)
    }
}

/// Style C hero: a square key with an inset LED ring that lights / blinks.
struct PerformLEDKey: View {
    let content: AnyView
    let color: Color
    let lit: Bool
    let blink: Bool
    let blinkOn: Bool
    let filled: Bool
    let enabled: Bool
    let hover: Bool
    let pressed: Bool
    let width: CGFloat
    let height: CGFloat

    var body: some View {
        let ringOn = lit || (blink && blinkOn)
        content
            .foregroundStyle(filled ? Tokens.ink : lit ? Tokens.hi : ringOn ? color : hover ? Tokens.hi : Tokens.tube)
            .frame(width: width, height: height)
            .background(RoundedRectangle(cornerRadius: 4).fill(filled ? color : pressed ? color.opacity(0.3) : lit ? color.opacity(0.14) : hover && enabled ? Tokens.tint(0.06) : .clear))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(PerformDeckInk.railBorder, lineWidth: 1))
            .overlay(
                RoundedRectangle(cornerRadius: 2.5)
                    .strokeBorder(lit ? color : ringOn ? color.opacity(0.7) : blink ? color.opacity(0.22) : Tokens.tint(0.1), lineWidth: 1.5)
                    .shadow(color: lit ? color : .clear, radius: 4)
                    .padding(3)
            )
            .opacity(enabled ? 1 : 0.4)
            .performPress(pressed, scale: 0.93)
    }
}
