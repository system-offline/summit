import PerformEngine
import SummitUI
import SwiftUI

/// Right column: the Hercules DJControl MIX (connection, pairing help, ports), the "why" log of controller message →
/// command, the sound output and the display loop's frame times.
struct PerformControllerPanel: View {
    let model: PerformModel
    let onClose: () -> Void

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(PerfS.controllerTitle).labelStyle(10, color: Tokens.sign, tracking: 2)
                Spacer()
                IconButton("xmark", size: 10, help: PerfS.hidePanel, action: onClose)
            }
            .padding(.leading, Tokens.s3).padding(.trailing, Tokens.s1)
            .frame(height: 38)
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    PerformAzSection(model: model)   // [xdjaz] XDJ-AZ status + controller check
                    Hairline(color: Tokens.lineSoft)
                    status
                    if !model.midi.connected { pairing }
                    Hairline(color: Tokens.lineSoft)
                    why
                    Hairline(color: Tokens.lineSoft)
                    outputInfo
                    Hairline(color: Tokens.lineSoft)
                    perfInfo
                }
                .padding(Tokens.s3)
            }
        }
        .background(ScreenActiveHook { on in model.controllerPanelVisible = on })   // [perfui] KeepAlive: hidden = not visible
    }

    private var status: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                PerformLED(on: model.midi.connected)
                Text(statusText).font(Typo.body(12.5, .medium)).foregroundStyle(model.midi.connected ? Tokens.hi : Tokens.muted)
                    .lineLimit(2)
            }
            if model.midi.connected {
                Text(PerfS.shiftVinyl(model.midi.shift, model.midi.vinyl)).font(Typo.body(11)).foregroundStyle(Tokens.muted)
            }
        }
    }

    private var statusText: String {
        if !model.audioOn { return PerfS.audioIsOff }
        if model.midi.connected { return PerfS.connectedTo(model.midi.port ?? "DJControl") }
        return PerfS.notConnected
    }

    private var pairing: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(PerfS.pairingHelp).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            if model.audioOn {
                if model.midi.ports.isEmpty {
                    Text(PerfS.noMidiYet).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                } else {
                    ForEach(model.midi.ports, id: \.self) { p in
                        HStack {
                            Text(p).font(Typo.body(11.5)).lineLimit(1)
                            Spacer()
                            FlatButton(PerfS.connect, compact: true) { model.connectMIDI(p) }
                        }
                    }
                }
            }
        }
    }

    private var why: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(PerfS.whyTitle).labelStyle(9.5, tracking: 1.4)
            Text(PerfS.whyHelp).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            if model.midi.recent.isEmpty {
                Text(model.midi.connected ? PerfS.whyEmptyConnected : PerfS.whyEmpty)
                    .font(Typo.body(11)).foregroundStyle(Tokens.faint).padding(.top, 2)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                ForEach(model.midi.recent) { e in PerformWhyRow(bytes: e.bytes, command: e.command, note: e.note) }
            }
        }
    }

    private var outputInfo: some View {
        let o = model.output
        return VStack(alignment: .leading, spacing: 3) {
            Text(PerfS.outputTitle).labelStyle(9.5, tracking: 1.4)
            row(PerfS.device, model.audioOn ? PerfS.deviceName(o.device) ?? PerfS.noSoundOutput : "—")
            row(PerfS.sampleRate, o.sampleRate > 0 ? "\(o.sampleRate / 1000).\(o.sampleRate % 1000 / 100) kHz" : "—")
            row(PerfS.buffer, o.bufferFrames.map { "\($0) fr · \(String(format: "%.1f", Double($0) / Double(max(o.sampleRate, 1)) * 1000)) ms" } ?? "—")
            // [perf] Why the buffer is larger than asked (96 kHz minimum): one plain line.
            if let n = o.bufferNote {
                Text(n).font(Typo.body(11)).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail).help(n)
            }
            row(PerfS.audioLoad, String(format: "%.0f%% (%@ %.0f%%)", o.load * 100, PerfS.worst, o.loadMax * 100))
            if o.resampling { row(PerfS.resampling, PerfS.yes) }
            row(PerfS.switches, "\(o.switches)")
            if let e = o.lastEvent { row(PerfS.lastEvent, e) }
            if let e = o.error { Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger) }
        }
    }

    private var perfInfo: some View {
        let p = model.perf
        return VStack(alignment: .leading, spacing: 3) {
            Text(PerfS.displayTitle).labelStyle(9.5, tracking: 1.4)
            row(PerfS.frameRate, String(format: "%.0f fps · %.0f Hz", p.fps, p.refreshHz) + (p.refreshHz > 0 && p.refreshHz <= Double(FrameDriver.idleHz) + 0.5 ? PerfS.idleNote : ""))
            row(PerfS.drawTime, String(format: "%.2f ms (max %.2f)", p.avgMs, p.maxMs))
            row(PerfS.hitches, "\(p.hitches) / \(p.frames)")
        }
        .help(PerfS.perfHelp)
    }

    private func row(_ k: String, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(k).font(Typo.body(11)).foregroundStyle(Tokens.muted).frame(width: 92, alignment: .leading)
            Text(v).font(Typo.body(11)).foregroundStyle(Tokens.text).lineLimit(2).textSelection(.enabled)
        }
    }
}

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

// [xdjaz] The XDJ-AZ: connection, audio routing, screen timing and the controller check (press a
// control on the unit, see the message and what Summit did with it).
struct PerformAzSection: View {
    let model: PerformModel

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let az = model.az
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                PerformLED(on: az?.live == true, busy: az?.error != nil)
                Text(PerfS.azTitle).font(Typo.body(12.5, .medium)).foregroundStyle(az?.live == true ? Tokens.hi : Tokens.muted)
                Spacer()
                if model.audioOn, let az {
                    FlatButton(az.enabled ? PerfS.azRelease : PerfS.azUse, kind: .ghost, compact: true) {
                        model.engine?.setXdjAz(enabled: !az.enabled, autoAudio: true)
                    }
                }
            }
            Text(statusLine(az)).font(Typo.body(11)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            if let az, az.live {
                Text(PerfS.azAudio(az.audio)).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                if let hz = az.stateHz, hz > 0 {
                    Text(PerfS.azTiming(hz, az.stateJitterMs ?? 0)).font(Typo.mono(10)).foregroundStyle(Tokens.muted)
                }
            }
            if let e = az?.error { Text(e).font(Typo.body(11)).foregroundStyle(Tokens.danger).lineLimit(3) }
            if let az, az.connected {
                Text(PerfS.azCheckHelp).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                ForEach(Array(az.recent.suffix(30).reversed().enumerated()), id: \.offset) { _, e in
                    PerformWhyRow(bytes: e.bytes, command: e.command, note: e.note)
                }
            }
        }
    }

    private func statusLine(_ az: XdjAzState?) -> String {
        guard model.audioOn else { return PerfS.audioIsOff }
        guard let az, az.enabled else { return PerfS.azSearching }
        if az.live { return PerfS.azLive }
        if az.connected { return PerfS.azNotLive }
        return PerfS.azSearching
    }
}

/// One controller message and what it did: the {bytes, command, note} entry every controller log
/// uses (DJControl map, XDJ-AZ, generic maps).
struct PerformWhyRow: View {
    let bytes: String
    let command: String?
    let note: String?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 6) {
                Text(bytes).font(Typo.mono(10)).foregroundStyle(Tokens.tube)
                Image(systemName: "arrow.right").font(.system(size: 8)).foregroundStyle(Tokens.faint)
                Text(command ?? PerfS.noCommand).font(Typo.mono(10))
                    .foregroundStyle(command == nil ? Tokens.faint : Tokens.green).lineLimit(1)
            }
            if let note { Text(note).font(Typo.body(10)).foregroundStyle(Tokens.muted).lineLimit(2) }
        }
        .textSelection(.enabled)
    }
}
