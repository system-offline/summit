import AppKit
import IOKit.ps
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

// [swshell] Controls › Pre-Gig Check: is everything a set depends on in order? Sound output, controller, lights, power,
// disk, analysis, backup and background work in one list, each with what is wrong in plain words and a button that
// deals with it. It only reads (nothing is started, switched or sent by opening it); re-read every 2 s while open.

/// What was read (the rules below are pure: tested without hardware).
struct GigFacts: Equatable, Sendable {
    enum Lights: Equatable, Sendable { case off, noOutput, waiting(String), ok(String), failed(String) }
    var audioOn = false
    var device: String?            // where the sound goes, as Perform's header names it
    var audioError: String?
    var fallback: String?          // the picked device is missing
    var controllerLayout = false   // master and phones on their own outputs
    var controller: String?
    var midiPorts: [String] = []
    var lights = Lights.off
    var onBattery = false
    var batteryPercent: Int?
    var lowPower = false
    var hot = false
    var freeBytes: Int64?
    var recordGBPerHour = 1.0
    var analysisWaiting = 0
    var analysisFailed = 0
    var libraryOpen = false
    var musicGone: [String] = []   // watched folders that can't be reached (a drive that isn't plugged in)
    var missingFiles = 0           // library tracks whose file isn't there
    var backupDay: Date?
    var liveMode = false
}

struct GigItem: Identifiable, Equatable {
    enum State: Int { case fail, warn, info, ok }
    enum Fix: Equatable { case startAudio, audioSettings, controllers, lighting, analysis, backup, liveMode, recordings }
    var id: String
    var title: String
    var state: State
    var text: String
    var fix: Fix?
    var fixTitle: String?
}

@MainActor enum GigCheck {
    static func items(_ f: GigFacts, now: Date = Date()) -> [GigItem] {
        func i(_ id: String, _ t: String, _ s: GigItem.State, _ x: String, _ fix: GigItem.Fix? = nil, _ ft: String? = nil) -> GigItem {
            GigItem(id: id, title: t, state: s, text: x, fix: fix, fixTitle: ft)
        }
        var out: [GigItem] = []
        let sound = L("gig.sound", en: "Sound output"), choose = L("gig.choose", en: "Choose Output")
        if let e = f.audioError { out.append(i("audio", sound, .fail, e, .audioSettings, choose)) }
        else if let b = f.fallback { out.append(i("audio", sound, .fail, b, .audioSettings, choose)) }
        else if !f.audioOn { out.append(i("audio", sound, .warn, L("gig.soundOff", en: "Perform's audio is off, so the output can't be checked."), .startAudio, L("gig.startAudio", en: "Start Audio"))) }
        else if let d = f.device {
            out.append(f.controllerLayout ? i("audio", sound, .ok, d)
                : i("audio", sound, .warn, L("gig.soundStereo2", en: "{d}: one stereo output, so cueing plays through the main speakers.", ["d": d]), .audioSettings, choose))
        } else { out.append(i("audio", sound, .fail, L("gig.noOutput", en: "No sound output was found."), .audioSettings, choose)) }

        let ctl = L("gig.controller", en: "Controller"), open = L("gig.openControllers", en: "Open Controllers")
        if let c = f.controller { out.append(i("controller", ctl, .ok, L("gig.ctlOK", en: "{c} is connected.", ["c": c]))) }
        else if !f.audioOn { out.append(i("controller", ctl, .info, L("gig.ctlOff", en: "Connects when Perform's audio starts."))) }
        else if let p = f.midiPorts.first { out.append(i("controller", ctl, .warn, L("gig.ctlPort", en: "{p} is plugged in but not connected.", ["p": p]), .controllers, open)) }
        else { out.append(i("controller", ctl, .warn, L("gig.ctlNone", en: "None found. Check the USB cable and the controller's power."), .controllers, open)) }

        let li = L("nav.lighting", en: "Lighting"), openL = L("gig.openLights", en: "Open Lighting")
        switch f.lights {
        case .off: out.append(i("lights", li, .info, L("gig.lightsOff", en: "Lighting is off."), .lighting, openL))
        case .noOutput: out.append(i("lights", li, .warn, L("gig.lightsNone", en: "Lighting is on, but no output is chosen: only the stage on screen will move."), .lighting, openL))
        case .waiting(let o): out.append(i("lights", li, .warn, L("gig.lightsWait", en: "{o} isn't answering yet.", ["o": o]), .lighting, openL))
        case .failed(let e): out.append(i("lights", li, .fail, e, .lighting, openL))
        case .ok(let o): out.append(i("lights", li, .ok, L("gig.lightsOK", en: "Sending to {o}.", ["o": o])))
        }

        let pw = L("gig.power", en: "Power")
        if f.onBattery {
            let p = f.batteryPercent.map { "\($0)%" } ?? "–"
            out.append(i("power", pw, (f.batteryPercent ?? 100) < 30 ? .fail : .warn, L("gig.battery", en: "On battery ({p}). Plug the Mac in before you play.", ["p": p])))
        } else if f.lowPower { out.append(i("power", pw, .warn, L("gig.lowPower", en: "Low Power Mode slows the Mac down. Turn it off in System Settings › Battery."))) }
        else if f.hot { out.append(i("power", pw, .warn, L("gig.hot", en: "The Mac is hot and slowing itself down. Give it some air."))) }
        else { out.append(i("power", pw, .ok, L("gig.powerOK", en: "Plugged in, at full speed."))) }

        let dk = L("gig.disk", en: "Disk space")
        if let b = f.freeBytes {
            let gb = Double(b) / 1e9, hours = gb / max(f.recordGBPerHour, 0.01)
            let g = gb < 10 ? String(format: "%.1f", gb) : String(Int(gb))
            let x = hours >= 24 ? L("gig.diskPlenty", en: "{g} GB free, plenty for a night's recording.", ["g": g])
                : L("gig.diskText", en: "{g} GB free: room to record about {h} hours.", ["g": g, "h": Int(hours)])
            out.append(i("disk", dk, gb < 5 ? .fail : hours < 6 ? .warn : .ok, x, gb < 5 || hours < 6 ? .recordings : nil, L("gig.showRecs", en: "Show Recordings")))
        } else { out.append(i("disk", dk, .info, L("gig.diskUnknown", en: "Couldn't read the free space."))) }

        let mu = L("gig.music", en: "Music files"), showL = L("gig.showLibrary", en: "Show Library")
        if !f.libraryOpen { out.append(i("music", mu, .fail, L("gig.noLibrary", en: "The library isn't open."), .analysis, showL)) }
        else if let d = f.musicGone.first { out.append(i("music", mu, .fail, L("gig.musicGone", en: "Can't reach {d}. Plug in the drive your music is on.", ["d": d]), .analysis, showL)) }
        else if f.missingFiles > 0 { out.append(i("music", mu, .warn, f.missingFiles == 1 ? L("gig.musicMissing1", en: "1 track's file isn't there: it won't load.") : L("gig.musicMissing", en: "{n} tracks' files aren't there: they won't load.", ["n": f.missingFiles.formatted()]), .analysis, showL)) }
        else { out.append(i("music", mu, .ok, L("gig.musicOK", en: "All here."))) }

        let an = L("gig.analysis", en: "Track analysis"), showA = L("gig.showAnalysis", en: "Show Analysis")
        if !f.libraryOpen { out.append(i("analysis", an, .fail, L("gig.noLibrary", en: "The library isn't open."), .analysis, showA)) }
        else if f.analysisWaiting > 0 { out.append(i("analysis", an, .warn, f.analysisWaiting == 1 ? L("gig.anWait1", en: "1 track still has no beat grid, key or waveform.") : L("gig.anWait", en: "{n} tracks still have no beat grid, key or waveform.", ["n": f.analysisWaiting.formatted()]), .analysis, showA)) }
        else if f.analysisFailed > 0 { out.append(i("analysis", an, .info, f.analysisFailed == 1 ? L("gig.anFail1", en: "Done, except 1 track that couldn't be analyzed.") : L("gig.anFail", en: "Done, except {n} tracks that couldn't be analyzed.", ["n": f.analysisFailed.formatted()]), .analysis, showA)) }
        else { out.append(i("analysis", an, .ok, L("gig.anOK", en: "Every track is ready."))) }

        let bk = L("gig.backup", en: "Library backup"), now2 = L("gig.backupNow", en: "Back Up Now")
        if let d = f.backupDay {
            let days = max(0, Int(now.timeIntervalSince(d) / 86400))
            out.append(days < 2 ? i("backup", bk, .ok, L("gig.bkOK", en: "Backed up in the last two days."))
                : i("backup", bk, .warn, L("gig.bkOld", en: "The last backup is {n} days old.", ["n": days]), .backup, now2))
        } else { out.append(i("backup", bk, .warn, L("gig.bkNone", en: "There is no backup yet."), .backup, now2)) }

        let lm = L("gig.live", en: "Live mode")
        out.append(f.liveMode ? i("live", lm, .ok, L("gig.liveOK", en: "On: background work is paused and the Mac stays awake."))
            : i("live", lm, .warn, L("gig.liveOff", en: "Off: the Mac can go to sleep, and background work goes on."), .liveMode, L("gig.liveTurnOn", en: "Turn On")))
        return out
    }

    /// The one line on top.
    static func verdict(_ items: [GigItem]) -> (String, GigItem.State) {
        let bad = items.filter { $0.state == .fail }.count, look = items.filter { $0.state == .warn }.count
        if bad > 0 { return (bad == 1 ? L("gig.v.fail1", en: "Not ready: 1 problem") : L("gig.v.fail", en: "Not ready: {n} problems", ["n": bad]), .fail) }
        if look > 0 { return (look == 1 ? L("gig.v.warn1", en: "Nearly ready: 1 thing to look at") : L("gig.v.warn", en: "Nearly ready: {n} things to look at", ["n": look]), .warn) }
        return (L("gig.v.ok", en: "Ready to play"), .ok)
    }

    /// "summit-core-2026-12-22….db" → that day.
    nonisolated static func backupDay(_ file: String?) -> Date? {
        guard let file, let r = file.range(of: #"\d{4}-\d{2}-\d{2}"#, options: .regularExpression) else { return nil }
        let p = file[r].split(separator: "-").compactMap { Int($0) }
        return Calendar(identifier: .gregorian).date(from: DateComponents(year: p[0], month: p[1], day: p[2]))
    }
}

@MainActor @Observable final class GigCheckModel {
    private(set) var items: [GigItem] = []
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var loop: Task<Void, Never>?
    init(_ app: AppModel) { self.app = app }

    func start() {
        guard loop == nil else { return }
        AudioOutputModel.shared.startListening()
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.read()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }
    func stop() { loop?.cancel(); loop = nil }

    private struct SystemRead: Sendable { var battery = false; var percent: Int?; var free: Int64?; var ports: [String] = []; var connected: String?; var gone: [String] = [] }

    func read() async {
        guard let app else { return }
        let perf = PerformModel.shared, light = LightModel.shared, engine = perf.engine
        // The power source, the volume and the engine's MIDI state: never on the main thread.
        let folders = app.core.folders.filter(\.enabled)
        let sys = await Task.detached(priority: .utility) { () -> SystemRead in
            var r = SystemRead()
            r.gone = folders.filter { $0.status == "offline" || !FileManager.default.fileExists(atPath: $0.path) }.map { $0.name ?? $0.path }
            if let blob = IOPSCopyPowerSourcesInfo()?.takeRetainedValue() {
                r.battery = (IOPSGetProvidingPowerSourceType(blob)?.takeUnretainedValue() as String?) == kIOPSBatteryPowerValue
                for s in (IOPSCopyPowerSourcesList(blob)?.takeRetainedValue() as? [CFTypeRef]) ?? [] {
                    let d = IOPSGetPowerSourceDescription(blob, s)?.takeUnretainedValue() as? [String: Any]
                    if let c = d?[kIOPSCurrentCapacityKey] as? Int, let m = d?[kIOPSMaxCapacityKey] as? Int, m > 0 { r.percent = c * 100 / m }
                }
            }
            let music = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music", isDirectory: true)
            r.free = (try? music.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]))?.volumeAvailableCapacityForImportantUsage
            if let engine, let st = try? ControllerAPI.call(engine, "state", as: ControllerEngineState.self) {
                r.ports = st.ports
                r.connected = st.connected ? st.port ?? st.map.name : nil
            }
            return r
        }.value
        guard !Task.isCancelled else { return }
        var f = GigFacts()
        f.audioOn = perf.audioOn
        f.device = AudioOutputLogic.status(device: perf.output.device, masterPair: perf.output.masterPair, phonesPair: perf.output.phonesPair, fallback: nil)
        f.audioError = perf.engineError ?? perf.output.error
        f.fallback = perf.output.fallback
        f.controllerLayout = (perf.output.masterPair != nil && perf.output.phonesPair != nil) || perf.mixesOutside
        f.controller = sys.connected
        f.midiPorts = sys.ports
        f.lights = !light.isOn ? .off : light.output == .none ? .noOutput
            : light.outputError.map { .failed($0) } ?? (light.outputOK ? .ok(light.outputName ?? LightNames.output(light.output)) : .waiting(LightNames.output(light.output)))
        f.onBattery = sys.battery
        f.batteryPercent = sys.percent
        f.lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
        f.hot = [.serious, .critical].contains(ProcessInfo.processInfo.thermalState)
        f.freeBytes = sys.free
        f.analysisWaiting = app.core.analysis.waiting
        f.analysisFailed = app.core.analysis.failed
        f.libraryOpen = app.library.state.isLoaded
        f.musicGone = sys.gone
        f.missingFiles = app.core.status?.counts.missing ?? 0
        f.backupDay = GigCheck.backupDay(app.core.backups.first?.lastPathComponent)
        f.liveMode = LiveMode.shared.isOn
        let n = GigCheck.items(f)
        if n != items { items = n }
    }

    func fix(_ x: GigItem.Fix) {
        guard let app else { return }
        let r = app.router
        switch x {
        case .startAudio: PerformModel.shared.startAudio()
        case .liveMode: LiveMode.shared.set(true)
        case .backup: app.core.backupIfDue(force: true)
        case .recordings: RecModel.shared.revealFolder()
        case .audioSettings: GigCheckPanel.shared.host.close(); r.go(.settings, "audio")
        case .analysis: GigCheckPanel.shared.host.close(); r.go(.settings, "database")
        case .controllers: GigCheckPanel.shared.host.close(); r.go(.controllers)
        case .lighting: GigCheckPanel.shared.host.close(); r.go(.lighting)
        }
        Task { await read() }
    }
}

@MainActor final class GigCheckPanel {
    static let shared = GigCheckPanel()
    static var menu: String { L("gig.menu", en: "Pre-Gig Check…") }
    let host = ShellPanelHost()
    func open(_ app: AppModel) {
        let m = GigCheckModel(app)
        m.start()
        host.open(GigCheckView(m: m, close: { [weak self] in self?.host.close() }), size: GigCheckView.size, over: NSApp.keyWindow ?? app.window, onClose: { m.stop() })
    }
}

struct GigCheckView: View {
    static let size = CGSize(width: 680, height: 513)
    let m: GigCheckModel
    let close: () -> Void

    var body: some View {
        let v = GigCheck.verdict(m.items)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s3) {
                if !m.items.isEmpty { Image(systemName: Self.symbol(v.1)).foregroundStyle(Self.color(v.1)).font(.system(size: 16, weight: .semibold)) }
                Text(m.items.isEmpty ? L("gig.reading", en: "Checking…") : v.0).font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi)
                Spacer()
                IconButton("xmark", help: L("gig.close", en: "Close  (Esc)")) { close() }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 52)
            Hairline()
            ForEach(m.items) { x in
                HStack(spacing: Tokens.s3) {
                    Image(systemName: Self.symbol(x.state)).font(.system(size: 12, weight: .semibold)).foregroundStyle(Self.color(x.state)).frame(width: 16)
                    Text(x.title).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).frame(width: 118, alignment: .leading)
                    Text(x.text).font(Typo.body(12.5)).foregroundStyle(x.state == .ok ? Tokens.muted : Tokens.text).lineLimit(2).fixedSize(horizontal: false, vertical: true).layoutPriority(1)
                    Spacer(minLength: Tokens.s2)
                    if let fix = x.fix, let t = x.fixTitle { FlatButton(t, compact: true) { m.fix(fix) }.fixedSize() }
                }
                .padding(.horizontal, Tokens.s4).frame(height: 50)
                .accessibilityElement(children: .contain)
                if x.id != m.items.last?.id { Hairline(color: Tokens.lineSoft).padding(.leading, Tokens.s4) }
            }
            Spacer(minLength: 0)
        }
        .frame(width: Self.size.width, height: Self.size.height, alignment: .top)
        .background(Tokens.menuBg).background(Tokens.bg)   // solid: nothing of the screen shows through the text
        .overlay(RoundedRectangle(cornerRadius: Tokens.radiusLarge).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radiusLarge))
        .uiAnchor("gig.check")
    }

    static func symbol(_ s: GigItem.State) -> String {
        switch s { case .ok: "checkmark.circle.fill"; case .info: "info.circle"; case .warn: "exclamationmark.triangle.fill"; case .fail: "xmark.octagon.fill" }
    }
    static func color(_ s: GigItem.State) -> Color {
        switch s { case .ok: Tokens.green; case .info: Tokens.muted; case .warn: Tokens.caution; case .fail: Tokens.danger }
    }
}
