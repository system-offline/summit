import PerformEngine
import SummitUI
import SwiftUI

struct PerformLED: View {
    let on: Bool
    var busy = false
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Circle().fill(busy ? Tokens.danger : on ? Tokens.green : Tokens.faint.opacity(0.6))
            .frame(width: 7, height: 7)
            .shadow(color: on ? Tokens.green.opacity(0.8) : .clear, radius: 4)
    }
}

@MainActor final class PerformTelemetryPanel {
    static let shared = PerformTelemetryPanel()
    static var menu: String { "Perform Telemetry…" }
    let host = ShellPanelHost()

    func open(_ app: AppModel) {
        let model = PerformModel.shared
        host.open(
            PerformTelemetryView(model: model, close: { [weak self] in self?.host.close() }),
            size: PerformTelemetryView.size,
            over: NSApp.keyWindow ?? app.window,
            onClose: { model.telemetryVisible = false }
        )
        model.telemetryVisible = true
    }
}

struct PerformTelemetryView: View {
    static let size = CGSize(width: 460, height: 520)
    let model: PerformModel
    let close: () -> Void
    @State private var showRecent = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text("Perform Telemetry").font(Typo.body(15, .semibold)).foregroundStyle(Tokens.hi)
                Spacer()
                IconButton("xmark", help: "Close  (Esc)") { close() }
            }
            .padding(.horizontal, Tokens.s4)
            .frame(height: 52)
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    azSection
                    Hairline(color: Tokens.lineSoft)
                    outputSection
                    Hairline(color: Tokens.lineSoft)
                    displaySection
                    Hairline(color: Tokens.lineSoft)
                    DisclosureGroup("Recent Controller MIDI", isExpanded: $showRecent) {
                        recentMidiContent
                            .padding(.top, Tokens.s2)
                    }
                    .font(Typo.body(12, .medium))
                    .foregroundStyle(Tokens.text)
                }
                .padding(Tokens.s4)
            }
        }
        .frame(width: Self.size.width, height: Self.size.height, alignment: .top)
        .background(Tokens.menuBg).background(Tokens.bg)
        .overlay(RoundedRectangle(cornerRadius: Tokens.radiusLarge).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radiusLarge))
        .uiAnchor("perform.telemetry")
    }

    private var azSection: some View {
        let az = model.az
        return VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                PerformLED(on: az?.live == true, busy: az?.error != nil)
                Text(PerfS.azTitle).labelStyle(9.5, tracking: 1.4)
                Spacer()
                if model.audioOn, let az {
                    FlatButton(az.enabled ? PerfS.azRelease : PerfS.azUse, kind: .ghost, compact: true) {
                        model.engine?.setXdjAz(enabled: !az.enabled, autoAudio: true)
                    }
                }
            }
            Text(azStatusLine(az))
                .font(Typo.body(11.5))
                .foregroundStyle(az?.live == true ? Tokens.hi : Tokens.muted)
                .fixedSize(horizontal: false, vertical: true)
            if let az, az.live {
                Text(PerfS.azAudio(az.audio)).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                if let hz = az.stateHz, hz > 0 {
                    Text(PerfS.azTiming(hz, az.stateJitterMs ?? 0)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                }
            }
            if let e = az?.error {
                Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger).lineLimit(3).textSelection(.enabled)
            }
        }
    }

    private var outputSection: some View {
        let o = model.output
        return VStack(alignment: .leading, spacing: 3) {
            Text(PerfS.outputTitle).labelStyle(9.5, tracking: 1.4)
            row(PerfS.device, model.audioOn ? PerfS.deviceName(o.device) ?? PerfS.noSoundOutput : "—")
            row(PerfS.sampleRate, o.sampleRate > 0 ? "\(o.sampleRate / 1000).\(o.sampleRate % 1000 / 100) kHz" : "—")
            row(PerfS.buffer, o.bufferFrames.map { "\($0) fr · \(String(format: "%.1f", Double($0) / Double(max(o.sampleRate, 1)) * 1000)) ms" } ?? "—")
            if let n = o.bufferNote {
                Text(n).font(Typo.body(11)).foregroundStyle(.secondary).lineLimit(2).help(n)
            }
            row(PerfS.audioLoad, String(format: "%.0f%% (%@ %.0f%%)", o.load * 100, PerfS.worst, o.loadMax * 100))
            if o.resampling { row(PerfS.resampling, PerfS.yes) }
            row(PerfS.switches, "\(o.switches)")
            if let e = o.lastEvent { row(PerfS.lastEvent, e) }
            if let e = o.error { Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger).textSelection(.enabled) }
        }
    }

    private var displaySection: some View {
        let p = model.perf
        return VStack(alignment: .leading, spacing: 3) {
            Text(PerfS.displayTitle).labelStyle(9.5, tracking: 1.4)
            row(PerfS.frameRate, String(format: "%.0f fps · %.0f Hz", p.fps, p.refreshHz) + (p.refreshHz > 0 && p.refreshHz <= Double(FrameDriver.idleHz) + 0.5 ? PerfS.idleNote : ""))
            row(PerfS.drawTime, String(format: "%.2f ms (max %.2f)", p.avgMs, p.maxMs))
            row(PerfS.hitches, "\(p.hitches) / \(p.frames)")
        }
        .help(PerfS.perfHelp)
    }

    @ViewBuilder private var recentMidiContent: some View {
        let entries = model.az?.recent ?? []
        if entries.isEmpty {
            Text("No recent controller MIDI messages.")
                .font(Typo.body(11))
                .foregroundStyle(Tokens.faint)
        } else {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(entries.suffix(30).reversed().enumerated()), id: \.offset) { _, e in
                    VStack(alignment: .leading, spacing: 1) {
                        HStack(spacing: 6) {
                            Text(e.bytes).font(Typo.mono(10)).foregroundStyle(Tokens.tube)
                            Image(systemName: "arrow.right").font(.system(size: 8)).foregroundStyle(Tokens.faint)
                            Text(e.command ?? PerfS.noCommand).font(Typo.mono(10))
                                .foregroundStyle(e.command == nil ? Tokens.faint : Tokens.green).lineLimit(1)
                        }
                        if let note = e.note {
                            Text(note).font(Typo.body(10)).foregroundStyle(Tokens.muted).lineLimit(2)
                        }
                    }
                    .textSelection(.enabled)
                }
            }
        }
    }

    private func azStatusLine(_ az: XdjAzState?) -> String {
        guard model.audioOn else { return PerfS.audioIsOff }
        guard let az, az.enabled else { return PerfS.azSearching }
        if az.live { return PerfS.azLive }
        if az.connected { return PerfS.azNotLive }
        return PerfS.azSearching
    }

    private func row(_ k: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(k).font(Typo.body(11)).foregroundStyle(Tokens.muted).frame(width: 96, alignment: .leading)
            Text(v).font(Typo.body(11)).foregroundStyle(Tokens.text).lineLimit(2).textSelection(.enabled)
        }
    }
}
