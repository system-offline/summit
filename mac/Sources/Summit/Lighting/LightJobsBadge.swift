import SummitUI
import SwiftUI

/// Light show generation and the listening pass, visible whichever side tab is open (the Light shows tab has
/// the full bars; from Tracks or Pixel bars this was invisible). Click opens Light shows; × stops.
struct LightJobsBadge: View {
    var open: () -> Void
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let line = text {
            HStack(spacing: Tokens.s2) {
                Button(action: open) {
                    ViewThatFits(in: .horizontal) {   // the label goes first when the panel is narrow; the bar stays
                        HStack(spacing: 6) {
                            Text(line).font(Typo.mono(10)).foregroundStyle(Tokens.muted).lineLimit(1).fixedSize()
                            ProgressView(value: fraction).controlSize(.small).tint(Tokens.violet).frame(width: 64)
                        }
                        ProgressView(value: fraction).controlSize(.small).tint(Tokens.violet).frame(width: 40)
                    }
                }
                .buttonStyle(.plain)
                .help((text ?? "") + " · " + L("light.jobs.help", en: "click to see them in Light shows"))
                IconButton("xmark", size: 9, help: L("light.jobs.stop", en: "Stop (shows already made stay)")) { m.cancelGenerating() }
            }
            .padding(.leading, Tokens.s2)
            .background(Tokens.bg)
            .uiAnchor("light.jobs.badge")
        }
    }

    private var text: String? {
        if let g = m.generateProgress {
            return L("light.jobs.making", en: "Making {d}/{t}", ["d": "\(g.done)", "t": "\(g.total)"])
        }
        if let l = m.listenProgress {
            return l.held ? L("light.jobs.held", en: "Listening {d}/{t} · waits for decks", ["d": "\(l.done)", "t": "\(l.total)"])
                          : L("light.jobs.listen", en: "Listening {d}/{t}", ["d": "\(l.done)", "t": "\(l.total)"])
        }
        return nil
    }

    private var fraction: Double {
        if let g = m.generateProgress { return Double(g.done) / Double(max(1, g.total)) }
        if let l = m.listenProgress { return Double(l.done) / Double(max(1, l.total)) }
        return 0
    }
}
