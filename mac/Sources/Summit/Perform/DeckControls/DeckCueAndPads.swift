import SummitUI
import SwiftUI

/// CUE: hold to preview from the cue point, release to go back. Lit at the cue point; blinks (CDJ) while paused
/// somewhere else, i.e. "press me to set / go back to cue". Used by Perform's decks and Lighting's compact decks.
struct PerformCueKey: View {
    let d: Int
    let model: PerformModel
    var reason: String?
    var help: String = PerfS.cueHelp
    var width: CGFloat = 40
    var height: CGFloat = 26
    var onRefuse: (String) -> Void = { _ in }
    @State private var down = false
    @State private var hover = false

    var body: some View {
        let deck = model.decks[d]
        let at = deck.atCue
        let enabled = reason == nil
        let blink = enabled && deck.loaded && !deck.playing && !at
        PerformBlink(active: blink) { on in face(at: at, blink: blink, blinkOn: on, enabled: enabled) }
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    guard !down else { return }
                    down = true
                    if let reason { onRefuse(reason) } else { model.cue(d, down: true) }
                }
                .onEnded { _ in
                    if down, reason == nil { model.cue(d, down: false) }
                    down = false
                })
            .help(reason.map { "\(help)\n\($0)" } ?? help)
            .accessibilityLabel(PerfS.cueTitle)
            .accessibilityAddTraits(.isButton)
    }

    @ViewBuilder private func face(at: Bool, blink: Bool, blinkOn: Bool, enabled: Bool) -> some View {
        let cue = PerformDeckInk.cue
        let live = hover && enabled
        let text = Text(PerfS.cueTitle).font(Typo.label(height < 24 ? 9.5 : 10)).tracking(1)
        switch PerformDeckStyle.current {
        case .classic:
            text
                .foregroundStyle(at ? Tokens.ink : Tokens.tube)
                .frame(width: width, height: height)
                .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(at ? cue : .clear))
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(at ? cue : Tokens.tube.opacity(0.28)))
                .opacity(enabled ? 1 : 0.38)
        case .a:
            PerformRingKey(content: AnyView(text), color: cue, lit: at, blink: blink, blinkOn: blinkOn, filled: down && enabled,
                           enabled: enabled, hover: live, pressed: down, size: height + 6)
        case .b:
            let barOn = at || down || (blink && blinkOn)
            text
                .foregroundStyle(down ? Tokens.ink : at ? cue : !enabled ? Tokens.faint : live ? Tokens.hi : Tokens.tube.opacity(0.78))
                .offset(y: down ? 1 : 0)
                .frame(width: max(width, 46), height: height)
                .background {
                    if down { cue } else {
                        LinearGradient(colors: [cue.opacity(at ? 0.3 : 0), .clear], startPoint: .bottom, endPoint: .top)
                            .overlay(live ? Tokens.tint(0.04) : .clear)
                    }
                }
                .overlay(alignment: .bottom) {
                    Group {
                        if enabled {
                            Capsule().fill(at || down ? cue : barOn ? cue.opacity(0.7) : blink ? cue.opacity(0.22) : Tokens.tint(live ? 0.38 : 0.2))
                                .shadow(color: at || down ? cue.opacity(0.9) : .clear, radius: 4)
                        } else {
                            Capsule().stroke(Tokens.faint, style: StrokeStyle(lineWidth: 1, dash: [1.5, 2.5])).frame(height: 1)
                        }
                    }
                    .frame(height: down ? 4 : 3)
                    .padding(.horizontal, 3)
                }
        case .c:
            PerformLEDKey(content: AnyView(text), color: cue, lit: at, blink: blink, blinkOn: blinkOn, filled: down && enabled,
                          enabled: enabled, hover: live, pressed: down, width: max(width, 44), height: height + 4)
        }
    }
}

/// A hot-cue pad. Filled = a cue is set there (solid colour, like a lit pad); empty = only the colour's outline / edge.
/// Click sets or jumps; ⇧/⌥-click or the × clears.
struct PerformHotCuePad: View {
    let d: Int
    let i: Int
    let model: PerformModel
    let reason: String?
    @State private var hover = false

    var body: some View {
        let at = model.decks[d].hotcues[i]
        Button {
            if let reason { model.refuse(d, reason); return }
            let mods = NSEvent.modifierFlags
            if at != nil && (mods.contains(.shift) || mods.contains(.option)) { model.clearHotcue(d, i) } else { model.hotcue(d, i) }
        } label: { EmptyView() }
        .buttonStyle(PerformPadStyle(i: i, at: at, enabled: reason == nil, hover: hover))
        .onHover { hover = $0 }
        .overlay(alignment: .topTrailing) {
            if hover, at != nil {
                Image(systemName: "xmark").font(.system(size: 7, weight: .bold))
                    .foregroundStyle(PerformDeckStyle.current == .b ? Tokens.muted : Tokens.ink)
                    .padding(3).contentShape(Rectangle())
                    .onTapGesture { model.clearHotcue(d, i) }
                    .help(PerfS.clearPadHelp)
            }
        }
        .contextMenu {
            if at != nil { Button(PerfS.clearPad(i + 1)) { model.clearHotcue(d, i) } }
        }
        .uiAnchor("perf.pad.\(d).\(i)")
        .help(at.map { PerfS.padSetHelp(i + 1, PerformTimeText.precise($0)) } ?? PerfS.padEmptyHelp(i + 1))
        .accessibilityLabel(PerfS.padA11y(i + 1))
    }
}

private struct PerformPadStyle: ButtonStyle {
    let i: Int
    let at: Double?
    let enabled: Bool
    let hover: Bool

    func makeBody(configuration: Configuration) -> some View {
        let pressed = configuration.isPressed
        let c = Color(hex: PerformColors.pads[i])
        let set = at != nil
        let live = hover && enabled
        let num = Text("\(i + 1)").font(Typo.label(10))
        let time = Text(at.map(PerformTimeText.short) ?? "—").font(Typo.mono(9)).lineLimit(1)
        return Group {
            switch PerformDeckStyle.current {
            case .classic:
                HStack(spacing: 3) { num.foregroundStyle(set ? Tokens.ink : c); time.foregroundStyle(set ? Tokens.ink.opacity(0.8) : Tokens.faint) }
                    .frame(maxWidth: .infinity, minHeight: 24)
                    .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(set ? c.opacity(live ? 1 : 0.85) : live ? c.opacity(0.12) : .clear))
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(c.opacity(set ? 1 : 0.45)))
            case .a:   // glossy rubber pad: solid + top sheen + glow when set; a soft ring when empty
                HStack(spacing: 3) { num.foregroundStyle(set ? Tokens.ink : c.opacity(0.9)); time.foregroundStyle(set ? Tokens.ink.opacity(0.75) : Tokens.faint) }
                    .frame(maxWidth: .infinity, minHeight: 24)
                    .background {
                        RoundedRectangle(cornerRadius: 6)
                            .fill(set ? AnyShapeStyle(LinearGradient(colors: [c.opacity(live ? 1 : 0.95), c.opacity(live ? 0.85 : 0.72)], startPoint: .top, endPoint: .bottom))
                                      : AnyShapeStyle(c.opacity(pressed ? 0.3 : live ? 0.1 : 0)))
                    }
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(set ? Color.white.opacity(0.35) : c.opacity(live ? 0.7 : 0.38), lineWidth: set ? 0.5 : 1))
                    .shadow(color: set ? c.opacity(pressed ? 0.9 : 0.45) : .clear, radius: pressed ? 8 : 5)
                    .performPress(pressed, scale: 0.92)
            case .b:   // a colour strip on the left; set = strip lit + a wash of the colour
                HStack(spacing: 4) { num.foregroundStyle(set ? c : Tokens.faint); time.foregroundStyle(set ? Tokens.text : Tokens.faint) }
                    .padding(.leading, 5)
                    .offset(y: pressed ? 1 : 0)
                    .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
                    .background(LinearGradient(colors: [c.opacity(set ? (pressed ? 0.38 : live ? 0.26 : 0.16) : live ? 0.08 : 0), .clear], startPoint: .leading, endPoint: .trailing))
                    .overlay(alignment: .leading) {
                        Rectangle().fill(set ? c : c.opacity(live ? 0.5 : 0.25)).frame(width: 3)
                            .shadow(color: set ? c.opacity(0.9) : .clear, radius: 3)
                    }
            case .c:   // one rail of 8 pads; set = solid, empty = a colour LED edge on top
                HStack(spacing: 3) { num.foregroundStyle(set ? Tokens.ink : c); time.foregroundStyle(set ? Tokens.ink.opacity(0.75) : Tokens.faint) }
                    .frame(maxWidth: .infinity, minHeight: 24)
                    .background(set ? c.opacity(pressed ? 1 : live ? 0.95 : 0.82) : pressed ? c.opacity(0.3) : live ? c.opacity(0.1) : .clear)
                    .overlay(alignment: .top) { if !set { Rectangle().fill(c.opacity(0.55)).frame(height: 2) } }
                    .overlay(alignment: .leading) { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) }
            }
        }
        .opacity(enabled ? 1 : 0.38)
        .contentShape(Rectangle())
    }
}

/// The tempo range picker (±8 / ±16 / ±50).
struct PerformRangePicker: View {
    let d: Int
    let model: PerformModel
    var onRefuse: (String) -> Void = { _ in }

    var body: some View {
        let range = model.decks[d].pitchRange
        HStack(spacing: 5) {
            Text(PerfS.rangeTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).fixedSize()
            switch PerformDeckStyle.current {
            case .classic:
                HStack(spacing: 0) { ForEach(opts, id: \.self) { p in option(p, on: abs(range - p) < 0.5) } }
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
            case .a:
                HStack(spacing: 0) { ForEach(opts, id: \.self) { p in option(p, on: abs(range - p) < 0.5) } }
                    .clipShape(Capsule())
                    .overlay(Capsule().strokeBorder(Tokens.tube.opacity(0.22)))
            case .b:
                HStack(spacing: 2) { ForEach(opts, id: \.self) { p in option(p, on: abs(range - p) < 0.5) } }
            case .c:
                HStack(spacing: 0) { ForEach(opts, id: \.self) { p in option(p, on: abs(range - p) < 0.5) } }
                    .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder))
            }
        }
        .help(PerfS.rangeHelp)
    }

    private let opts: [Double] = [8, 16, 50]

    @ViewBuilder private func option(_ p: Double, on: Bool) -> some View {
        let t = Text("±\(Int(p))").font(Typo.mono(9.5)).foregroundStyle(on ? Tokens.hi : Tokens.muted)
        Group {
            switch PerformDeckStyle.current {
            case .classic, .a:
                t.frame(width: 30, height: 20).background(on ? Tokens.sign.opacity(PerformDeckStyle.current == .a ? 0.3 : 0.24) : .clear)
            case .b:
                t.frame(width: 28, height: 20)
                    .overlay(alignment: .bottom) {
                        Capsule().fill(on ? Tokens.sign : Tokens.tint(0.1)).frame(height: on ? 2 : 1).padding(.horizontal, 4)
                            .shadow(color: on ? Tokens.sign : .clear, radius: 3)
                    }
            case .c:
                t.frame(width: 30, height: 20)
                    .background(on ? Tokens.sign.opacity(0.2) : .clear)
                    .overlay(alignment: .top) { if on { Rectangle().fill(Tokens.sign).frame(height: 2).shadow(color: Tokens.sign, radius: 3) } }
                    .overlay(alignment: .leading) { if p != opts[0] { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) } }
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if model.audioOn { model.setPitchRange(d, p) } else { onRefuse(PerfS.audioOffHint) } }
    }
}
