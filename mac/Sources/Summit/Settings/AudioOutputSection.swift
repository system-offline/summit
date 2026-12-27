import SummitUI
import SwiftUI

/// [audioout] Settings › Audio output: Perform's device and layout (the same native menu as Perform's
/// top bar), auto-switch to a plugged-in controller, and the normal player's device.
struct AudioOutputSection: View {
    private var m: AudioOutputModel { AudioOutputModel.shared }
    @State private var performAnchor = LMenuAnchor.Box()
    @State private var playerAnchor = LMenuAnchor.Box()
    @State private var bufferAnchor = LMenuAnchor.Box()
    @State private var safety = LiveSafety.shared
    @State private var testing = false
    @State private var diagnosticsOpen = false

    private var stressTestsBlocked: Bool {
        LiveMode.shared.isOn || PerformModel.shared.decks.contains(where: { $0.playing })
    }

    /// The output runs at another rate than the engine: said in plain words.
    private var converting: String? {
        let o = PerformModel.shared.output
        guard o.resampling, let d = o.deviceSampleRate, d != o.sampleRate, o.sampleRate > 0 else { return nil }
        let soon = AudioOutputLogic.betterRate(engine: o.sampleRate, device: d, resampling: true, fallback: o.fallback) != nil
        return AudioOutS.converting(engine: o.sampleRate, device: d, soon: soon)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(AudioOutS.title)
            Text(AudioOutS.help).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            row(L("audioOut.perform", en: "Perform"), current, performAnchor) { AudioOutputMenu.show(m, under: performAnchor.view) }
                .uiAnchor("settings.audioOutput.perform")
            if let c = converting {
                Text(c).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                    .uiAnchor("settings.audioOutput.converting")
            }
            row(AudioOutS.buffer, AudioOutputLogic.bufferLabel(m.buffer ?? 128, rate: PerformModel.shared.output.sampleRate), bufferAnchor) {
                AudioOutputMenu.pop(AudioOutputMenu.bufferMenu(m, rate: PerformModel.shared.output.sampleRate), under: bufferAnchor.view)
            }
            .uiAnchor("settings.audioOutput.buffer")
            Text(PerformModel.shared.output.bufferNote ?? AudioOutS.bufferHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            row(AudioOutS.playerTitle, player, playerAnchor) { AudioOutputMenu.show(m, player: true, under: playerAnchor.view) }
                .uiAnchor("settings.audioOutput.player")
            Text(AudioOutS.playerNote).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Toggle(AudioOutS.autoSwitch, isOn: Binding(get: { m.autoSwitch }, set: { m.autoSwitch = $0 }))
                .toggleStyle(.switch).controlSize(.small).font(Typo.body(12.5))
                .uiAnchor("settings.audioOutput.autoSwitch")
            Toggle(AudioOutS.autoGain, isOn: Binding(get: { m.autoGain }, set: { m.autoGain = $0 }))
                .toggleStyle(.switch).controlSize(.small).font(Typo.body(12.5)).help(AudioOutS.autoGainHelp)
                .uiAnchor("settings.audioOutput.autoGain")
            Toggle(AudioOutS.limiter, isOn: Binding(get: { m.limiter }, set: { m.limiter = $0 }))
                .toggleStyle(.switch).controlSize(.small).font(Typo.body(12.5))
                .uiAnchor("settings.audioOutput.limiter")
            HStack(spacing: 12) {
                Text(AudioOutS.eqTitle).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { m.eqIsolator }, set: { m.eqIsolator = $0 }), options: [(false, AudioOutS.eqMode), (true, AudioOutS.isolatorMode)], compact: true)
                    .uiAnchor("settings.audioOutput.eqMode")
            }
            Text(AudioOutS.eqModeHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Hairline().padding(.vertical, Tokens.s1)
            HStack(spacing: 12) {
                Text(AudioOutS.headroomTitle).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { m.headroomDb }, set: { m.headroomDb = $0 }),
                          options: AudioOutputModel.headroomOptions.map { ($0, AudioOutS.headroomLabel($0)) }, compact: true)
                    .uiAnchor("settings.audioOutput.headroom")
            }
            Text(AudioOutS.headroomHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 12) {
                Text(AudioOutS.xfCurveTitle).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { m.crossfaderCurve }, set: { m.crossfaderCurve = $0 }),
                          options: [("sharp", AudioOutS.xfSharp), ("constant", AudioOutS.xfConstant), ("smooth", AudioOutS.xfSmooth)], compact: true)
                    .uiAnchor("settings.audioOutput.xfCurve")
            }
            if m.crossfaderCurve == "sharp" {
                HStack(spacing: 12) {
                    Text(AudioOutS.xfCutLag).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
                    Segmented(selection: Binding(get: { m.crossfaderCutLag }, set: { m.crossfaderCutLag = $0 }),
                              options: AudioOutputModel.cutLagOptions.map { ($0, AudioOutS.cutLagLabel($0)) }, compact: true)
                        .uiAnchor("settings.audioOutput.xfCutLag")
                }
            }
            HStack(spacing: 20) {
                Toggle(AudioOutS.xfReverse, isOn: Binding(get: { m.crossfaderReverse }, set: { m.crossfaderReverse = $0 }))
                    .toggleStyle(.checkbox).font(Typo.body(12.5))
                    .uiAnchor("settings.audioOutput.xfReverse")
                Toggle(AudioOutS.xfDisable, isOn: Binding(get: { m.crossfaderDisable }, set: { m.crossfaderDisable = $0 }))
                    .toggleStyle(.checkbox).font(Typo.body(12.5))
                    .uiAnchor("settings.audioOutput.xfDisable")
            }
            Text(AudioOutS.xfCurveHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 12) {
                Text(AudioOutS.faderCurveTitle).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { m.faderCurve }, set: { m.faderCurve = $0 }),
                          options: [("fast", AudioOutS.faderFast), ("linear", AudioOutS.faderLinear), ("smooth", AudioOutS.faderSmooth)], compact: true)
                    .uiAnchor("settings.audioOutput.faderCurve")
            }
            Text(AudioOutS.faderCurveHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Hairline().padding(.vertical, 2)
            diagnosticsRow
        }
        .onAppear { m.startListening() }
    }

    private var diagnosticsRow: some View {
        let blocked = stressTestsBlocked
        return DisclosureGroup(isExpanded: $diagnosticsOpen) {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                Text(blocked ? RecS.diagnosticsBlocked : RecS.diagnosticsHelp)
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Tokens.s2) {
                    FlatButton(RecS.safetyTest, icon: "hourglass", compact: true) {
                        testing = true
                        Task { _ = await safety.runHang(seconds: 5); testing = false }
                    }
                    .help(RecS.safetyTestHelp)
                    FlatButton(RecS.deviceTest, icon: "cable.connector.slash", compact: true) {
                        testing = true
                        Task { _ = await safety.runDeviceLoss(); testing = false }
                    }
                    .help(RecS.deviceTestHelp)
                    .disabled(PerformModel.shared.engine == nil)
                    if testing { ProgressView().controlSize(.small) }
                }
                .disabled(testing || blocked)
                if let r = safety.lastHang {
                    Text(String(format: "UI frozen %.1f s · audio %lld callbacks, %d dropouts, clock +%.2f s (max stall %.0f ms) · lights %@",
                                r.mainThreadBlockedMs / 1000, r.audioCallbacks, r.audioDropouts + r.audioStarved, r.engineAdvance, r.maxEngineStallMs,
                                r.lightsMeasured ? String(format: "%lld/%d frames, max gap %.0f ms", r.dmxFrames, r.expectedDmxFrames, r.maxDmxGapMs) : "off"))
                        .font(Typo.mono(10)).foregroundStyle(r.passed ? Tokens.green : Tokens.danger).fixedSize(horizontal: false, vertical: true)
                }
                if let r = safety.lastRecovery {
                    Text(String(format: "Device loss → back on %@ in %@ · decks kept their place: %@", r.deviceAfter ?? "—",
                                r.recoveryMs.map { String(format: "%.0f ms", $0) } ?? "no recovery", r.decksKeptPosition ? "yes" : "no"))
                        .font(Typo.mono(10)).foregroundStyle(r.recoveryMs != nil ? Tokens.green : Tokens.danger).fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.top, Tokens.s2)
        } label: {
            Text(RecS.diagnosticsTitle).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
        }
        .uiAnchor("settings.audioOutput.diagnostics")
    }

    private var current: String {
        let c = m.choice
        let name = c.uid == nil ? AudioOutS.systemDefault : (m.pickedDevice?.name ?? AudioOutS.notConnected(c.name ?? c.uid ?? ""))
        guard let p = c.pairs else { return name }
        return name + " · " + AudioOutS.masterPair(AudioOutputLogic.pairLabel(p.master)) + " · " + AudioOutS.phonesPair(AudioOutputLogic.pairLabel(p.phones))
    }

    private var player: String {
        switch m.playerSetting {
        case "": return AudioOutS.systemDefault
        case AudioOutputModel.playerFollowsPerform: return AudioOutS.playerSame
        case let uid: return m.devices.first { $0.uid == uid }?.name ?? AudioOutS.notConnected(uid)
        }
    }

    private func row(_ title: String, _ value: String, _ anchor: LMenuAnchor.Box, _ open: @escaping () -> Void) -> some View {
        HStack(spacing: Tokens.s3) {
            Text(title).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).frame(width: 170, alignment: .leading)
            Button(action: open) {
                HStack(spacing: 6) {
                    Text(value).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.middle)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 9)).foregroundStyle(Tokens.faint)
                }
            }
            .buttonStyle(FlatButtonStyle(.outline, compact: true))
            .background(LMenuAnchor(box: anchor))
            .accessibilityLabel(title)
            .accessibilityValue(value)
            Spacer(minLength: 0)
        }
    }
}
