import SummitUI
import SwiftUI

/// [xdjaz] What a Beat FX unit has beside its row in the strip, as on the XDJ-AZ: the X-PAD, the frequency ranges, the
/// effect's second knob, quantize and a tapped tempo.
struct PKFXPanel: View {
    let u: Int
    private let fx = PerformFXModel.shared

    var body: some View {
        let s = fx.unit(u)
        VStack(alignment: .leading, spacing: 12) {
            Text("\(PerformFXS.unitName(u))  \(PerformFXS.name(s.kind))").labelStyle(10, tracking: 1.2)
            FXPad(u: u)
            HStack(alignment: .center, spacing: 14) {
                HStack(spacing: 4) {
                    key(PerformFXS.low, 1); key(PerformFXS.mid, 2); key(PerformFXS.hi, 4)
                }
                .tip(PerformFXS.bandsHelp)
                Spacer()
                if let p = PerformFXS.param(s.kind) {
                    PerformKnob(label: p.name, get: { fx.param(u) }, set: { fx.setParam(u, $0) }, size: 30, color: Tokens.sign, help: p.help,
                                format: { "\(Int((($0 - 0.5) * 200).rounded()))" })
                        .id(s.kind)
                }
                PerformKnob(label: PerformFXS.depth, get: { fx.unit(u).depth }, set: { fx.setDepth(u, $0) }, size: 30, color: Tokens.sign,
                            help: PerformFXS.depthHelp, format: { "\(Int(($0 * 100).rounded()))" })
            }
            if s.kind == "gate" {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 3) {
                        ForEach(0..<8, id: \.self) { i in
                            FlatButton("\(i + 1)", kind: fx.steps[u] >> i & 1 != 0 ? .primary : .ghost, compact: true) { fx.setSteps(u, fx.steps[u] ^ (1 << i)) }
                        }
                    }
                    HStack(spacing: 3) {
                        ForEach(PerformFXS.patterns, id: \.bits) { p in
                            FlatButton(p.name, kind: fx.steps[u] == p.bits ? .primary : .ghost, compact: true) { fx.setSteps(u, p.bits) }
                        }
                    }
                }
                .tip(PerformFXS.stepsHelp)
                .uiAnchor("fx.steps.\(u)")
            }
            if s.kind == "reverb" {
                Text(PerformFXS.freeze).labelStyle(10, tracking: 1.2)
                    .foregroundStyle(fx.frozen[u] ? Tokens.hi : Tokens.text)
                    .frame(maxWidth: .infinity, minHeight: 26)
                    .background(fx.frozen[u] ? Tokens.sign.opacity(0.45) : .clear)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 0).onChanged { _ in fx.freeze(u, true) }.onEnded { _ in fx.freeze(u, false) })
                    .tip(PerformFXS.freezeHelp)
                    .accessibilityLabel(PerformFXS.freeze)
                    .uiAnchor("fx.freeze.\(u)")
            }
            HStack(spacing: 6) {
                FlatButton(PerformFXS.quantize, kind: fx.quantize ? .primary : .ghost, compact: true) { fx.quantize.toggle() }.tip(PerformFXS.quantizeHelp)
                Spacer()
                Text(fx.tempo > 0 ? String(format: "%.1f BPM", fx.tempo) : "").font(Typo.mono(11)).foregroundStyle(Tokens.text)
                FlatButton(PerformFXS.tap, kind: .ghost, compact: true) { fx.tap() }.tip(PerformFXS.tapHelp)
                FlatButton(PerformFXS.auto, kind: fx.tempo == 0 ? .primary : .ghost, compact: true) { fx.tempo = 0 }.tip(PerformFXS.autoHelp)
            }
        }
        .padding(14)
    }

    private func key(_ name: String, _ bit: Int) -> some View {
        FlatButton(name, kind: fx.bands[u] & bit != 0 ? .primary : .ghost, compact: true) { fx.toggleBand(u, bit) }
    }
}

/// The X-PAD: press plays the effect, sliding picks the beat, letting go stops it (unless it was on before).
private struct FXPad: View {
    let u: Int
    private let fx = PerformFXModel.shared
    @State private var wasOn: Bool?

    var body: some View {
        let s = fx.unit(u), list = PerformFXS.beatList(s.kind)
        GeometryReader { g in
            HStack(spacing: 0) {
                ForEach(Array(list.enumerated()), id: \.offset) { i, b in
                    let here = s.ms == 0 && abs(s.beats - b) < 1e-6
                    Text(PerformFXS.beatLabel(b)).font(Typo.mono(9)).lineLimit(1).minimumScaleFactor(0.7)
                        .foregroundStyle(here ? Tokens.hi : Tokens.muted)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(here ? Tokens.sign.opacity(s.on ? 0.45 : 0.16) : .clear)
                        .overlay(alignment: .trailing) { if i < list.count - 1 { Rectangle().fill(Tokens.line).frame(width: 1) } }
                }
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { d in
                    let b = list[min(max(Int(d.location.x / max(g.size.width, 1) * CGFloat(list.count)), 0), list.count - 1)]
                    if s.ms > 0 || abs(fx.unit(u).beats - b) > 1e-6 { fx.setBeats(u, b) }
                    if wasOn == nil { wasOn = fx.unit(u).on; if !fx.unit(u).on { fx.toggle(u) } }
                }
                .onEnded { _ in
                    if wasOn == false, fx.unit(u).on { fx.toggle(u) }
                    wasOn = nil
                })
        }
        .frame(height: 46)
        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
        .tip(PerformFXS.xpadHelp)
        .accessibilityLabel(PerformFXS.xpad)
        .uiAnchor("fx.xpad.\(u)")
    }
}
