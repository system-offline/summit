import SummitUI
import SwiftUI

/// A deck button in the Rail style. Disabled ones stay hoverable and say why when clicked.
/// `role` gives PLAY its hero key; `blink` is the CDJ "waiting" blink; `badge` is a small SF symbol after the title
/// (the crown on a tempo-master SYNC). Inside a `PerformDeckGroup` it becomes a segment of the rail.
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
    /// [beatlab] A working choice that is a poor one right now (STATIC on a track whose tempo moves): the label is a
    /// dim amber, the key still acts.
    var dimmed = false
    let action: () -> Void

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        Button {
            if let reason { onRefuse(reason) } else { action() }
        } label: {
            EmptyView()
        }
        .buttonStyle(PerformDeckKeyStyle(face: PerformDeckFace(title: title, icon: icon, lit: lit, blink: blink, role: role,
                                                               badge: badge, color: color, enabled: reason == nil,
                                                               width: width, height: height, dimmed: dimmed)))
        .help(reason.map { "\(help)\n\($0)" } ?? help)
        .accessibilityLabel(title.isEmpty ? help : title)
    }
}

/// Everything needed to draw one key.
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
    /// [beatlab] see `PerformDeckButton.dimmed`
    var dimmed = false
}

struct PerformDeckKeyStyle: ButtonStyle {
    let face: PerformDeckFace
    func makeBody(configuration: Configuration) -> some View {
        PerformDeckKey(face: face, pressed: configuration.isPressed)
    }
}

/// Draws a key with hover / press / lit / blink / disabled states.
struct PerformDeckKey: View {
    let face: PerformDeckFace
    let pressed: Bool
    @State private var hover = false
    @Environment(\.performDeckRail) private var inRail

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        PerformBlink(active: face.blink && !face.lit) { on in key(blinkOn: on) }
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .animation(Tokens.quick, value: hover)
            .animation(Tokens.quick, value: face.lit)
    }

    private var live: Bool { face.enabled && hover }

    private var label: some View {
        HStack(spacing: 4) {
            if let icon = face.icon {
                Image(systemName: icon).font(.system(size: face.role == .play ? 12 : face.height < 22 ? 10 : 11, weight: .semibold))
            }
            if !face.title.isEmpty {
                Text(face.title).font(Typo.label(face.height < 22 ? 9.5 : 10)).tracking(1).lineLimit(1).fixedSize()
            }
            if let badge = face.badge { Image(systemName: badge).font(.system(size: 8, weight: .bold)) }
        }
    }

    @ViewBuilder private func key(blinkOn: Bool) -> some View {
        let f = face
        if f.role == .play {
            PerformLEDKey(content: AnyView(label), color: f.color, lit: f.lit, blink: f.blink, blinkOn: blinkOn,
                          filled: false, enabled: f.enabled, hover: live, pressed: pressed, width: f.width ?? 44, height: f.height + 4)
        } else {
            let ledOn = f.lit || (f.blink && blinkOn)
            label
                // dimmed: a dim amber, so it reads as "works, but think twice" and not as the grey of a refused key
                .foregroundStyle(f.dimmed && !f.lit ? PerformDeckInk.caution.opacity(live ? 0.9 : 0.6)
                                 : f.lit ? Tokens.hi : live ? Tokens.hi : Tokens.tube.opacity(0.85))
                .padding(.horizontal, f.height < 24 || f.title.count == 1 ? 6 : 8)
                .frame(width: f.width, height: f.height)
                .frame(minWidth: f.height < 24 ? 22 : 28)
                .background(pressed ? f.color.opacity(0.34) : f.lit ? f.color.opacity(0.18) : live ? Tokens.tint(0.06) : .clear)
                .overlay(alignment: .top) {
                    if ledOn {
                        Rectangle().fill(f.lit ? f.color : f.color.opacity(0.7)).frame(height: 2)
                            .shadow(color: f.lit ? f.color : .clear, radius: 3)
                    }
                }
                .overlay(alignment: .leading) { if inRail { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) } }
                .overlay {
                    if !inRail {
                        RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder, lineWidth: 1)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: inRail ? 0 : Tokens.radius))
                .fixedSize(horizontal: f.width == nil, vertical: false)
                .opacity(f.enabled ? 1 : 0.4)
        }
    }
}

/// The hero key (PLAY, CUE): square, with an inset LED ring that lights, or blinks while waiting. A blink's "on"
/// half is the colour at 70 % without glow, so a still never mistakes a waiting key for a lit one. `filled` = held.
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
        let _ = BodyProbe.hit(#fileID, #line)
        let ringOn = lit || (blink && blinkOn)
        content
            .foregroundStyle(filled ? Tokens.ink : lit ? Tokens.hi : ringOn ? color : hover ? Tokens.hi : Tokens.tube)
            .padding(.horizontal, 8)
            .frame(minWidth: width, minHeight: height, maxHeight: height)
            .fixedSize(horizontal: true, vertical: false)   // grows for a longer label (キュー), never clips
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

enum PerfDebug { static let on = ProcessInfo.processInfo.environment["PERF_PRINTCHANGES"] != nil }
