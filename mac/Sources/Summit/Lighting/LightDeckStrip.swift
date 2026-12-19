import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Perform deck header: what the lights do for this deck (SoundSwitch script / generated show / autoloop) and, while
/// Lighting is on, a compact live strip of the rig. Click opens the Lighting screen on this track.
struct LightDeckStrip: View {
    let deck: Int
    let trackID: String?
    var compact = false
    @Environment(Router.self) private var router
    private var m: LightModel { LightModel.shared }

    var body: some View {
        if let id = trackID, m.isOn || m.shows[id] != nil {
          HStack(alignment: .top, spacing: 4) {
            LightRoleTag(deck: deck)   // [mixlight] LEAD / BLEND / LAYER, role override, hold
            Button {
                m.selectedID = id
                router.go(.lighting)
            } label: {
                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 3) {
                        Image(systemName: "light.beacon.max.fill").font(.system(size: 8))
                        Text(label(id)).font(Typo.label(8.5)).tracking(0.8).lineLimit(1)
                    }
                    .foregroundStyle(color(id))
                    if m.isOn {
                        LightRigStrip(weight: m.deckWeight[safe: deck] ?? 0)
                            .frame(width: compact ? 44 : 60, height: 6)
                    }
                }
                .fixedSize()
            }
            .buttonStyle(.plain)
            .help(help(id))
          }
        }
    }

    private func label(_ id: String) -> String {
        if m.isOn, m.deckLight[safe: deck] == .autoloop {
            return L("light.deck.auto", en: "AUTOLOOP", ja: "自動ループ")
        }
        switch m.shows[id] {
        case .soundswitch: return L("light.deck.ss", en: "SCRIPT", ja: "スクリプト")
        case .generated, .other: return L("light.deck.gen", en: "GENERATED", ja: "生成")
        case nil: return L("light.deck.auto", en: "AUTOLOOP", ja: "自動ループ")
        }
    }

    private func color(_ id: String) -> Color {
        switch m.shows[id] {
        case .soundswitch: Tokens.cyan
        case .generated, .other: Tokens.violet
        case nil: Tokens.muted
        }
    }

    private func help(_ id: String) -> String {
        let s = LightNames.state(m.shows[id], available: m.ssAvailable.contains(id))
        return L("light.deck.help", en: "Lights for this deck: {s}. Click to open its show.", ja: "このデッキの照明：{s}。クリックでショーを開きます。", ["s": s])
    }
}

/// The rig's live colours, one cell per fixture (venue order), redrawn at 30 fps only while it's on screen.
struct LightRigStrip: View {
    var weight: Double
    @State private var buf = LightRigBuffer()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30)) { _ in
            Canvas { ctx, size in
                let n = LightModel.shared.fixtures(into: &buf.fixtures)
                guard n > 0 else { return }
                let w = size.width / CGFloat(n)
                for i in 0..<n {
                    let f = buf.fixtures[i]
                    let k = Double(f.intensity)
                    let r = min(1, (Double(f.r) + Double(f.w) * 0.8 + Double(f.a)) / 255 * k)
                    let g = min(1, (Double(f.g) + Double(f.w) * 0.8 + Double(f.a) * 0.5) / 255 * k)
                    let b = min(1, (Double(f.b) + Double(f.w) * 0.8 + Double(f.uv) * 0.6) / 255 * k)
                    ctx.fill(Path(CGRect(x: CGFloat(i) * w, y: 0, width: max(1, w - 1), height: size.height)),
                             with: .color(Color(red: r, green: g, blue: b)))
                }
            }
        }
        .background(Color.black)
        .opacity(0.45 + 0.55 * weight)
    }
}

/// Reused per-frame buffer (no allocation per frame).
final class LightRigBuffer {
    var fixtures: [LightFixture] = Array(repeating: LightFixture(), count: 16)
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
