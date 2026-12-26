import SummitUI
import SwiftUI

/// Full-width 32 pt banner below the Lighting right-panel tabs showing active generation, listening pass,
/// or recent completion regardless of panel width or active tab.
struct LightJobsBanner: View {
    static let height: CGFloat = 32

    var open: () -> Void
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let banner = m.generateBanner {
            content(banner)
                .frame(maxWidth: .infinity)
                .frame(height: Self.height)
                .uiAnchor("light.jobs.badge")
        }
    }

    @ViewBuilder private func content(_ banner: LightGenerateBanner) -> some View {
        switch banner.phase {
        case .running(let done, let total, let fraction, let stage, let trackTitle):
            let summary: String = if total > 1 {
                "\(done)/\(total) · \(stage)"
            } else if let trackTitle, !trackTitle.isEmpty {
                "\(stage) · \(trackTitle)"
            } else {
                stage
            }
            activeRow(summary: summary, fraction: fraction, spinning: true,
                      helpText: summary + " · " + L("light.jobs.help", en: "click to see them in Light shows"),
                      onTap: {
                          if let id = m.activeGenerateID { m.selectedID = id }
                          open()
                      })

        case .listening(_, _, let fraction, let line, let held):
            activeRow(summary: line, fraction: fraction, spinning: !held,
                      helpText: line + " · " + L("light.jobs.help", en: "click to see them in Light shows"),
                      onTap: open)

        case .completed(let done):
            let accent = done.isError ? Tokens.danger : Tokens.green
            HStack(spacing: Tokens.s2) {
                Button {
                    if let id = done.trackID { m.selectedID = id }
                    open()
                } label: {
                    HStack(spacing: Tokens.s2) {
                        Image(systemName: done.isError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                            .font(.system(size: 11.5))
                            .foregroundStyle(accent)
                        Text(done.message)
                            .font(Typo.small.weight(.medium))
                            .foregroundStyle(Tokens.hi)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(done.message)
                IconButton("xmark", size: 9, help: L("light.jobs.dismiss", en: "Dismiss")) { m.dismissGenerateDone() }
            }
            .padding(.leading, Tokens.s3)
            .padding(.trailing, Tokens.s2)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(accent.opacity(0.11))
            .overlay(alignment: .bottom) {
                Rectangle().fill(accent).frame(height: 2)
            }
        }
    }

    private func activeRow(summary: String, fraction: Double, spinning: Bool, helpText: String, onTap: @escaping () -> Void) -> some View {
        let clamped = min(1, max(0, fraction))
        return HStack(spacing: Tokens.s2) {
            Button(action: onTap) {
                HStack(spacing: Tokens.s2) {
                    if spinning {
                        WhenScreenActive { ProgressView().controlSize(.mini).tint(Tokens.violet) }
                            .frame(width: 12, height: 12)
                    } else {
                        Image(systemName: "pause.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(Tokens.violet)
                            .frame(width: 12, height: 12)
                    }
                    Text(summary)
                        .font(Typo.small.weight(.medium))
                        .foregroundStyle(Tokens.hi)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 0)
                    Text("\(Int((clamped * 100).rounded()))%")
                        .font(Typo.mono(10.5))
                        .foregroundStyle(Tokens.violet)
                        .monospacedDigit()
                        .fixedSize()
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(helpText)
            IconButton("xmark", size: 9, help: L("light.jobs.stop", en: "Stop (shows already made stay)")) { m.cancelGenerating() }
        }
        .padding(.leading, Tokens.s3)
        .padding(.trailing, Tokens.s2)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Tokens.violet.opacity(0.11))
        .overlay(alignment: .bottom) {
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Rectangle().fill(Tokens.violet.opacity(0.18))
                    Rectangle().fill(Tokens.violet).frame(width: g.size.width * clamped)
                }
            }
            .frame(height: 2)
            .allowsHitTesting(false)
        }
    }
}
