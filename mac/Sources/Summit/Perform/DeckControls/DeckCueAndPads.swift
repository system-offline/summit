import SummitUI
import SwiftUI

/// CUE: hold to preview from the cue point, release to go back. Lit at the cue point; blinks (CDJ) while paused
/// somewhere else, i.e. "press me to go back to / set the cue". Used by Perform's decks and Lighting's compact decks.
struct PerformCueKey: View {
    let d: Int
    let model: PerformModel
    var reason: String?
    var help: String = PerfS.cueHelp
    var width: CGFloat = 44
    var height: CGFloat = 26
    var onRefuse: (String) -> Void = { _ in }
    @State private var down = false
    @State private var hover = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = model.decks[d]
        let at = deck.atCue
        let enabled = reason == nil
        let blink = enabled && deck.loaded && !deck.playing && !at
        PerformBlink(active: blink) { on in
            PerformLEDKey(content: AnyView(Text(PerfS.cueTitle).font(Typo.label(height < 24 ? 9.5 : 10)).tracking(1)),
                          color: PerformDeckInk.cue, lit: at, blink: blink, blinkOn: on, filled: down && enabled,
                          enabled: enabled, hover: hover && enabled, pressed: down, width: width, height: height + 4)
        }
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
}

/// A hot-cue pad, a segment of the pads rail. Set = solid colour (a lit pad); empty = a colour LED edge on top.
/// Click sets or jumps; ⇧/⌥-click or the × clears. `compact`: the 4-deck rows (shorter, time only when it fits).
struct PerformHotCuePad: View {
    let d: Int
    let i: Int
    let model: PerformModel
    let reason: String?
    var compact = false
    @State private var hover = false
    @State private var down = false
    @State private var downAction = 0 // 0 none, 1 gate, 2 created (ADR-0006)

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let at = model.decks[d].hotcues[i]
        let c = Color(hex: PerformColors.pads[i])
        let set = at != nil
        let live = hover && reason == nil
        let number = Text("\(i + 1)").font(Typo.label(10)).foregroundStyle(set ? Tokens.ink : c)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 3) {
                number
                if let at {
                    Text(PerformTimeText.short(at)).font(Typo.mono(9)).lineLimit(1).fixedSize().foregroundStyle(Tokens.ink.opacity(0.75))
                }
            }
            number
        }
        .frame(maxWidth: .infinity, minHeight: compact ? 20 : 24)
        .background(set ? c.opacity(down ? 1 : live ? 0.95 : 0.82) : down ? c.opacity(0.3) : live ? c.opacity(0.1) : .clear)
        .overlay(alignment: .top) { if !set { Rectangle().fill(c.opacity(0.55)).frame(height: 2) } }
        .overlay(alignment: .leading) { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) }
        .opacity(reason == nil ? 1 : 0.38)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .gesture(DragGesture(minimumDistance: 0)
            .onChanged { _ in
                guard !down else { return }
                down = true
                if let reason { model.refuse(d, reason); return }
                let mods = NSEvent.modifierFlags
                if mods.isDisjoint(with: [.shift, .option, .control]) {
                    downAction = at != nil ? 1 : 2
                    model.hotcue(d, i)
                }
            }
            .onEnded { _ in
                let act = downAction
                down = false
                downAction = 0
                if act == 1 {
                    model.releaseHotcue(d, i)
                    return
                }
                if act == 2 { return }
                guard reason == nil else { return }
                let mods = NSEvent.modifierFlags
                if at != nil && (mods.contains(.shift) || mods.contains(.option)) { model.clearHotcue(d, i) } else { model.hotcue(d, i) }
            })
        .overlay(alignment: .topTrailing) {
            if hover, at != nil, !compact {
                Image(systemName: "xmark").font(.system(size: 7, weight: .bold)).foregroundStyle(Tokens.ink)
                    .padding(3).contentShape(Rectangle())
                    .onTapGesture { model.clearHotcue(d, i) }
                    .help(PerfS.clearPadHelp)
            }
        }
        .contextMenu {
            if at != nil { Button(PerfS.clearPad(performPadLetter(i))) { model.clearHotcue(d, i) } }
        }
        .uiAnchor("perf.pad.\(d).\(i)")
        .help(at.map { PerfS.padSetHelp(performPadLetter(i), PerformTimeText.precise($0)) } ?? PerfS.padEmptyHelp(performPadLetter(i)))
        .accessibilityLabel(PerfS.padA11y(performPadLetter(i)))
        .accessibilityAddTraits(.isButton)
    }
}

private struct PerformPadStyle: ButtonStyle {
    let i: Int
    let at: Double?
    let enabled: Bool
    let hover: Bool
    let compact: Bool

    func makeBody(configuration: Configuration) -> some View {
        let pressed = configuration.isPressed
        let c = Color(hex: PerformColors.pads[i])
        let set = at != nil
        let live = hover && enabled
        let number = Text(performPadLetter(i)).font(Typo.label(10)).foregroundStyle(set ? Tokens.ink : c)
        // Empty pads show just the number (the colour edge says "empty"); set pads add the time when it fits.
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 3) {
                number
                if let at {
                    Text(PerformTimeText.short(at)).font(Typo.mono(9)).lineLimit(1).fixedSize().foregroundStyle(Tokens.ink.opacity(0.75))
                }
            }
            number
        }
        .frame(maxWidth: .infinity, minHeight: compact ? 20 : 24)
        .background(set ? c.opacity(pressed ? 1 : live ? 0.95 : 0.82) : pressed ? c.opacity(0.3) : live ? c.opacity(0.1) : .clear)
        .overlay(alignment: .top) { if !set { Rectangle().fill(c.opacity(0.55)).frame(height: 2) } }
        .overlay(alignment: .leading) { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) }
        .opacity(enabled ? 1 : 0.38)
        .contentShape(Rectangle())
    }
}

/// The tempo range picker (±6 / ±10 / ±16 / WIDE) as a rail.
struct PerformRangePicker: View {
    let d: Int
    let model: PerformModel
    var onRefuse: (String) -> Void = { _ in }
    /// [fixperf] false on narrower decks: the rail alone (the tooltip names it).
    var label = true
    /// [fixperf] Narrower options on the narrowest full-size decks.
    var narrow = false
    private let opts: [Double] = [6, 10, 16, 100]

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let range = model.decks[d].pitchRange
        HStack(spacing: 5) {
            if label { Text(PerfS.rangeTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).fixedSize() }
            HStack(spacing: 0) { ForEach(opts, id: \.self) { p in option(p, on: abs(range - p) < 0.5) } }
                .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder))
        }
        .help(PerfS.rangeHelp)
    }

    private func option(_ p: Double, on: Bool) -> some View {
        Text(p >= 99.5 ? "WIDE" : "±\(Int(p))").font(Typo.mono(9.5)).foregroundStyle(on ? Tokens.hi : Tokens.muted)
            .frame(width: narrow ? 27 : 31, height: 20)
            .background(on ? Tokens.sign.opacity(0.2) : .clear)
            .overlay(alignment: .top) { if on { Rectangle().fill(Tokens.sign).frame(height: 2).shadow(color: Tokens.sign, radius: 3) } }
            .overlay(alignment: .leading) { if p != opts[0] { Rectangle().fill(PerformDeckInk.railDivider).frame(width: 1) } }
            .contentShape(Rectangle())
            .onTapGesture { if model.audioOn { model.setPitchRange(d, p) } else { onRefuse(PerfS.audioOffHint) } }
    }
}
