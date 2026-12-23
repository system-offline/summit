import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Recording & Reliability UI: the record button (time + level), Live mode toggle with its "why" + audio health
// popover, and the recordings list (tracklists, playback with click-to-seek, Finder, export). Flat, hairlines only.

/// Perform header controls: LIVE · Rec (time, level) · recordings · health.
struct RecHeaderControls: View {
    var narrow: Bool
    @Environment(AppModel.self) private var app
    @State private var rec = RecModel.shared
    @State private var live = LiveMode.shared
    @State private var showList = false
    @State private var showHealth = false

    var body: some View {
        HStack(spacing: 6) {
            liveButton
            recButton
            IconButton("list.bullet.rectangle", size: 11, active: showList, help: RecS.recordingsHelp) { showList.toggle() }
                .framedPopover("recordings", isPresented: $showList) { RecordingsPopover().environment(app) }
        }
        .fixedSize()
        .onAppear {
            rec.toasts = app.toasts
            LiveMode.shared.attach(core: app.core, toasts: app.toasts)
            rec.ensurePolling()
            // Snapshots only: show the recording + LIVE state (SUMMIT_REC_DEMO=1; files go to SUMMIT_RECORDINGS_DIR).
            // Snapshots only (popovers don't render offscreen): SUMMIT_REC_PANEL_OUT=<dir> renders both panels to PNGs.
            if PerformModel.isSnapshot, let dir = ProcessInfo.processInfo.environment["SUMMIT_REC_PANEL_OUT"] {
                _ = Engine.recRepair(dir: RecModel.folder.path)
                rec.refreshList()
                Task {
                    try? await Task.sleep(for: .seconds(2.5))
                    for (name, v) in [("rec-list", AnyView(RecordingsPopover().environment(app))), ("rec-health", AnyView(LiveHealthPopover())),
                                    ("rec-rows", AnyView(VStack(spacing: 0) { ForEach(Array(rec.recordings.prefix(3).enumerated()), id: \.offset) { i, r in RecordingRow(r: r, open: i == 0) {}; Hairline(color: Tokens.lineSoft) } }.frame(width: 460).background(Tokens.menuBg)))] {
                        let r = ImageRenderer(content: v.environment(\.colorScheme, .dark))
                        r.scale = 2
                        if let img = r.nsImage, let t = img.tiffRepresentation, let b = NSBitmapImageRep(data: t),
                           let png = b.representation(using: .png, properties: [:]) {
                            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
                        }
                    }
                }
            }
            if PerformModel.isSnapshot, ProcessInfo.processInfo.environment["SUMMIT_REC_DEMO"] == "1" {
                LiveMode.shared.set(true, announce: false)
                Task { try? await Task.sleep(for: .seconds(1.5)); rec.start(); rec.wantFast(seconds: 30) }
            }
        }
    }

    private var liveButton: some View {
        HStack(spacing: 0) {
            Button { live.toggle() } label: {
                HStack(spacing: 5) {
                    Circle().fill(live.isOn ? Tokens.danger : Tokens.faint).frame(width: 6, height: 6)
                    Text(RecS.live).font(Typo.label(10)).tracking(1.4)
                }
            }
            .buttonStyle(FlatButtonStyle(live.isOn ? .danger : .ghost, active: live.isOn, compact: true))
            .help(RecS.liveHelp)
            .accessibilityLabel(RecS.liveMode)
            let gaps = rec.health?.gaps ?? 0
            Button { showHealth.toggle() } label: {
                HStack(spacing: 3) {
                    Image(systemName: "waveform.path.ecg").font(.system(size: 10))
                    if gaps > 0 { Text("\(gaps)").font(Typo.mono(10)) }
                }
                .foregroundStyle(gaps > 0 || rec.health?.recovering == true ? Tokens.danger : Tokens.muted)
                .padding(.horizontal, 4)
            }
            .buttonStyle(.plain)
            .help(gaps > 0 ? RecS.dropouts(gaps) : RecS.health)
            .framedPopover("live health", isPresented: $showHealth) { LiveHealthPopover() }
        }
    }

    private var recButton: some View {
        let on = rec.isRecording, asks = on && rec.stopArmed
        return Button { rec.toggle() } label: {
            HStack(spacing: 6) {
                Image(systemName: on ? "stop.fill" : "record.circle")
                    .font(.system(size: on ? 9 : 11, weight: .semibold))
                    .foregroundStyle(Tokens.danger)
                if on {
                    // [swperf] the question takes the time's and level's place, so the header doesn't move
                    HStack(spacing: 6) {
                        Text(rec.status.stopping ? RecS.stopping : RecModel.duration(rec.status.seconds))
                            .font(Typo.mono(11)).foregroundStyle(Tokens.text).lineLimit(1).fixedSize()
                        RecLevel(peak: rec.status.peak)
                    }
                    .opacity(asks ? 0 : 1)
                    .overlay { if asks { Text(RecS.stopAsk).font(Typo.label(10.5)).foregroundStyle(Tokens.hi).lineLimit(1).fixedSize() } }
                } else if !narrow {
                    Text(RecS.record)
                }
            }
        }
        .buttonStyle(FlatButtonStyle(asks ? .danger : .outline, active: on, compact: true))
        .disabled(rec.busy)
        .help(on ? RecS.recordingHelp(rec.status.path ?? "") : RecS.recordHelp)
        .accessibilityLabel(on ? RecS.recordingHelp(rec.status.path ?? "") : RecS.record)
    }
}

/// Two thin level bars (L/R) for the record button; red near full scale.
struct RecLevel: View {
    var peak: [Float]
    var body: some View {
        VStack(spacing: 2) {
            ForEach(0..<2, id: \.self) { c in
                let v = Double(c < peak.count ? peak[c] : 0)
                GeometryReader { g in
                    ZStack(alignment: .leading) {
                        Rectangle().fill(Tokens.lineSoft)
                        Rectangle().fill(v > 0.97 ? Tokens.danger : Tokens.cyan).frame(width: g.size.width * min(1, v))
                    }
                }
                .frame(width: 34, height: 2)
            }
        }
        .accessibilityHidden(true)
    }
}

// MARK: - Live mode + audio health

struct LiveHealthPopover: View {
    @State private var rec = RecModel.shared
    @State private var live = LiveMode.shared
    @State private var safety = LiveSafety.shared
    @State private var testing = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack {
                Text(RecS.liveMode).font(Typo.label(11)).tracking(1.2).foregroundStyle(Tokens.muted)
                Spacer()
                FlatButton(live.isOn ? RecS.live : RecS.liveMode, kind: live.isOn ? .danger : .outline, active: live.isOn, compact: true) { live.toggle() }
            }
            ForEach(RecS.liveItems, id: \.self) { s in
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: live.isOn ? "checkmark" : "circle").font(.system(size: 8)).foregroundStyle(live.isOn ? Tokens.green : Tokens.faint)
                        .frame(width: 10).padding(.top, 3)
                    Text(s).font(Typo.small).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
                }
            }
            Hairline().padding(.vertical, 4)
            Text(RecS.health).font(Typo.label(11)).tracking(1.2).foregroundStyle(Tokens.muted)
            if let h = rec.health {
                row(RecS.dropoutsLabel, h.gaps == 0 ? RecS.noDropouts : "\(h.dropouts) + \(h.starved)", warn: h.gaps > 0)
                row(RecS.overruns, "\(h.overruns)", warn: h.overruns > 0)
                row(RecS.lastRecovery, h.lastRecoveryMs.map { String(format: "%.0f ms", $0) } ?? "—", warn: h.recovering)
                if !h.events.isEmpty {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(h.events.suffix(5).enumerated()), id: \.offset) { _, ev in
                            Text("\(ev.kind) · \(ev.message)").font(Typo.mono(10)).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.middle)
                        }
                    }
                }
                HStack {
                    FlatButton(RecS.resetCounters, compact: true) { PerformModel.shared.engine?.healthReset() }
                    Spacer()
                }
            } else {
                Text(PerfS.audioOffStatus).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            Hairline().padding(.vertical, 4)
            VStack(alignment: .leading, spacing: Tokens.s2) {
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
            .disabled(testing)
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
        .padding(Tokens.s3)
        .frame(width: 380)
        .background(Tokens.menuBg)
        .onAppear { rec.wantFast(seconds: 60) }
        .onDisappear { rec.stopFast() }
    }

    private func row(_ k: String, _ v: String, warn: Bool) -> some View {
        HStack {
            Text(k).font(Typo.small).foregroundStyle(Tokens.muted)
            Spacer()
            Text(v).font(Typo.mono(11)).foregroundStyle(warn ? Tokens.danger : Tokens.text)
        }
    }
}

// MARK: - Recordings

struct RecordingsPopover: View {
    @State private var rec = RecModel.shared
    @State private var open: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(RecS.recordings).font(Typo.label(11)).tracking(1.2).foregroundStyle(Tokens.muted)
                Spacer()
                FlatButton(RecS.revealFolder, icon: "folder", kind: .ghost, compact: true) { rec.revealFolder() }
                    .help(RecModel.folder.path)
            }
            .padding(Tokens.s3)
            settings
            Hairline()
            if rec.isRecording {
                liveTracklist
                Hairline()
            }
            if rec.recordings.isEmpty {
                EmptyState(RecS.emptyTitle, symbol: "record.circle", message: RecS.emptyMessage)
                    .frame(maxWidth: .infinity).padding(.vertical, Tokens.s4)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(rec.recordings) { r in
                            RecordingRow(r: r, open: open == r.path) { open = open == r.path ? nil : r.path }
                            Hairline(color: Tokens.lineSoft)
                        }
                    }
                }
                .frame(maxHeight: 420)
            }
            Text(RecS.tracklistWhy).font(Typo.body(10.5)).foregroundStyle(Tokens.muted)
                .fixedSize(horizontal: false, vertical: true).padding(Tokens.s3)
        }
        .frame(width: 460)
        .background(Tokens.menuBg)
        .onAppear {
            rec.refreshList()
            rec.wantFast(seconds: 3600)
            if open == nil { open = rec.recordings.first?.path }
        }
        .onDisappear { rec.stopFast() }
    }

    private var settings: some View {
        let _ = rec.prefsRev
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Text(RecS.source).font(Typo.small).foregroundStyle(Tokens.muted).frame(width: 56, alignment: .leading)
                Menu {
                    Button(RecS.sourceMaster) { rec.inputSource = nil }
                    let ins = rec.inputDevices.filter { $0.channels >= 2 }
                    if !ins.isEmpty { Divider() }
                    ForEach(ins) { d in
                        ForEach(Array(stride(from: 0, to: d.channels - 1, by: 2)), id: \.self) { left in
                            Button(RecS.sourceInput(d.name, left)) { rec.inputSource = (d.name, left) }
                        }
                    }
                } label: {
                    Text(rec.inputSource.map { RecS.sourceInput($0.device, $0.left) } ?? RecS.sourceMaster).font(Typo.small)
                }
                .menuStyle(.borderlessButton).fixedSize()
                .help(RecS.sourceHelp)
                .disabled(rec.isRecording)
                Spacer()
            }
            HStack(spacing: Tokens.s2) {
                Text(RecS.format).font(Typo.small).foregroundStyle(Tokens.muted).frame(width: 56, alignment: .leading)
                Segmented(selection: Binding(get: { rec.format }, set: { rec.format = $0 }),
                          options: [(.wav24, "WAV 24"), (.wavF32, "WAV 32f"), (.flac24, "FLAC")], compact: true)
                    .fixedSize()
                    .disabled(rec.isRecording)
                Spacer()
                if rec.inputSource == nil {
                    Toggle(RecS.cueToo, isOn: Binding(get: { rec.recordCue }, set: { rec.recordCue = $0 }))
                        .toggleStyle(.checkbox).font(Typo.small).disabled(rec.isRecording)
                }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.bottom, Tokens.s2)
    }

    private var liveTracklist: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Circle().fill(Tokens.danger).frame(width: 7, height: 7)
                Text(URL(fileURLWithPath: rec.status.path ?? "").deletingPathExtension().lastPathComponent).font(Typo.body(12, .semibold)).lineLimit(1)
                Spacer()
                Text(RecModel.duration(rec.status.seconds)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            }
            if rec.status.tracks.isEmpty {
                Text(RecS.noTracks).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            ForEach(Array(rec.status.tracks.enumerated()), id: \.offset) { i, t in
                RecEntryLine(i: i, e: t, onTap: nil)
            }
        }
        .padding(Tokens.s3)
    }
}

struct RecEntryLine: View {
    var i: Int
    var e: RecEntry
    var onTap: (() -> Void)?
    var body: some View {
        HStack(spacing: Tokens.s2) {
            Text(String(format: "%2d", i + 1)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
            Text(RecModel.duration(e.start)).font(Typo.mono(10.5)).foregroundStyle(Tokens.cyan).frame(width: 52, alignment: .leading)
            Text([e.artist, e.displayTitle].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " – "))
                .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
            Text(performDeckLetter(e.deck)).font(Typo.mono(10)).foregroundStyle(performDeckColor(e.deck))
        }
        .contentShape(Rectangle())
        .onTapGesture { onTap?() }
        .help(onTap == nil ? "" : RecS.seekHelp)
    }
}

struct RecordingRow: View {
    var r: RecordingInfo
    var open: Bool
    var toggleOpen: () -> Void
    @State private var rec = RecModel.shared

    var body: some View {
        let playing = rec.playingPath == r.path && !rec.playPaused
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                IconButton(playing ? "pause.fill" : "play.fill", size: 11, help: playing ? RecS.pause : RecS.play) { rec.togglePlay(r) }
                VStack(alignment: .leading, spacing: 1) {
                    Text(r.name).font(Typo.body(12, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                    Text("\(r.started.formatted(date: .abbreviated, time: .shortened)) · \(RecModel.duration(r.seconds)) · \(L("rec.tracksCount", en: "{n} tracks", ["n": r.tracks.count]))\(r.recovered == true ? " · " + RecS.recovered : "")")
                        .font(Typo.body(10.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                }
                .contentShape(Rectangle())
                .onTapGesture(perform: toggleOpen)
                Spacer(minLength: 0)
                IconButton("magnifyingglass", size: 10, help: RecS.reveal) { NSWorkspace.shared.activateFileViewerSelecting([r.url]) }
                Menu {
                    Button(RecS.copyText) { rec.copyTracklist(r) }
                    Divider()
                    Button(RecS.exportText) { rec.export(r, kind: "txt") }
                    Button(RecS.exportCue) { rec.export(r, kind: "cue") }
                    Button(RecS.exportJSON) { rec.export(r, kind: "json") }
                } label: { Image(systemName: "square.and.arrow.up").font(.system(size: 10)) }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .help(RecS.export)
                IconButton(open ? "chevron.up" : "chevron.down", size: 9, help: nil, action: toggleOpen)
            }
            if open || rec.playingPath == r.path {
                Scrubber(progress: rec.playingPath == r.path ? rec.playProgress : 0) { f in rec.seek(r, to: f) }
                    .frame(height: 14)
                    .help(RecS.seekHelp)
            }
            if open {
                if r.tracks.isEmpty {
                    Text(RecS.noTracks).font(Typo.small).foregroundStyle(Tokens.muted)
                }
                ForEach(Array(r.tracks.enumerated()), id: \.offset) { i, t in
                    RecEntryLine(i: i, e: t) { rec.seek(r, seconds: t.start) }
                }
                if let f = r.fidelity {   // [fidelity] the recording's fidelity report: worst moments, click to seek
                    Hairline(color: Tokens.lineSoft)
                    FidelityReportView(report: f) { t in rec.seek(r, seconds: t) }
                }
                if let e = r.error { Text(e).font(Typo.small).foregroundStyle(Tokens.danger) }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
        .contextMenu {
            Button(RecS.reveal) { NSWorkspace.shared.activateFileViewerSelecting([r.url]) }
            Button(RecS.copyText) { rec.copyTracklist(r) }
        }
    }
}
