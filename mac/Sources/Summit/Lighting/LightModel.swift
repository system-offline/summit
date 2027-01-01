import os
import AppKit
import Foundation
import PerformEngine
import SummitKit
import SummitUI

// The Lighting screen's state: on/off (zero cost when off), output, controls, the per-track show index (generated /
// SoundSwitch / script available), generation and import jobs. The engine lives in Perform's `Engine`
// (`PerformModel.shared.engine`); lighting follows its decks. Generation and SoundSwitch import run on a private
// null-output worker engine that only exists while a job runs, so they work with Perform's audio off.

/// What a track has, lighting-wise.
enum LightShowState: Equatable, Sendable {
    /// A show file imported from the user's SoundSwitch script.
    case soundswitch
    /// A show from Summit's auto-scripter (style name).
    case generated(String)
    /// Some other show file (manual, placeholder…).
    case other(String)
}

/// User-chosen output. Hardware (Enttec, Control One) is never restored at launch: it's picked by hand each session.
enum LightOutputChoice: Equatable, Sendable {
    case none
    case artNet(String)          // "host[:port]"
    case enttec(String, universe: Int)   // serial device, and the DMX line (venue universe, from 0) it carries
    case controlOne(String?)     // serial

    var isHardware: Bool {
        switch self { case .enttec, .controlOne: true; default: false }
    }

    /// An output that isn't a Control One is running.
    var isElsewhere: Bool {
        switch self { case .artNet, .enttec: true; default: false }
    }

    var engineOutput: Lighting.Output {
        switch self {
        case .none: .none
        case .artNet(let t): .artNet(target: t)
        case .enttec(let p, let u): .enttec(port: p, universe: u)
        case .controlOne(let s): .controlOne(serial: s)
        }
    }
}

/// Generation parameters (the sheet). Encoded as the `GenParams` JSON the engine's `pe_light_generate` accepts in
/// place of a style name (perform/LIGHTING.md, "Generator"); missing fields take the style's preset.
struct LightGenParams: Codable, Equatable, Sendable {
    var style = "club"
    var seed: UInt64 = 1
    var intensity: Double = 1.0
    var palette = "auto"
    var colour_variety: Double = 0.65
    var strobe: Double = 0.75
    var movement: Double = 0.8
    var chase_speed: Double = 1
    var blackout_before_drop = true
    var dark_intro = false
    /// Builds into drops: 0 = simple chase + end strobe … 1 = 16-bar builds (generate.rs `build_drama`).
    var build_drama: Double = 0.8
    /// [pixels] pixel-bar patterns (generate.rs `GenParams.pixels`): negative = the style's default.
    var pixels = LightPixelStyle()
    /// [spatial] the Pixel effects switch (LightSpatial.swift), remembered across styles.
    var spatial = LightSpatial()
    /// [motion] moves across wedges + bars: auto / off and the moves left out (LightMotion.swift), remembered.
    var motion = LightMotionParams()
    /// [blocks] 0 … 1: how much the show holds back (LIGHTING_BLOCKS.md; the Restraint style = 0.7).
    var restraint: Double = 0
    /// [blocks] Block settings changed from the style's preset only: `blocks[id][key]` (LightBlocks.swift);
    /// the engine deep-merges them over the preset.
    var blocks: [String: [String: LightJSON]] = [:]
    /// [blocks2] 0 … 1: Emotional Temperature's strength (LIGHTING_BLOCKS_2.md 12; Restraint = 0.5).
    var emotion: Double = 0
    /// [blocks2] Batch-2 block settings changed from the style's preset only: `blocks2[id][key]`
    /// (LightBlocks2.swift); deep-merged over the preset like `blocks`.
    var blocks2: [String: [String: LightJSON]] = [:]
    /// [schemes] "auto" (from the music, with the effects), "off" (classic palettes) or a scheme id (LightSchemes.swift).
    var scheme = "auto"
    /// [ideas] Auto building blocks: picked per track from the music (LightIdeas.swift); "manual" = `blocks`/`blocks2`.
    var ideas = LightIdeas()
    /// [accents] accent punctuation: only the photosensitive-safe switch (the rest is an Idea chip; LightAccents.swift).
    var accents = LightAccentParams()
    /// [seeds] parts kept across a new variation (LightVariation.swift).
    var locks = LightLocks()
    /// [rows] the Effects rows (LightEffectRows.swift); nil only in params saved before them (`restore` maps those).
    var rows: LightEffectRows?
    /// [colorsets] "Generate with <colour set>": also make the show in each of the set's themes ("" = none).
    var colorset = ""

    /// Only the club rig's style; retired names ("chill", "party", "big_room", "restraint") load as club.
    static let styles = ["club"]
    static let palettes = ["auto", "warm", "cool", "neon", "pastel", "rainbow"]

    /// The engine's preset (generate.rs `GenParams::preset`): club for any name.
    static func preset(_ s: String) -> LightGenParams {
        var p = LightGenParams()
        p.style = "club"
        return p
    }

    /// Saved parameters laid over their style's preset, so fields added later (build_drama…) get the preset value.
    static func restore(_ d: Data) -> LightGenParams? {
        guard let saved = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any] else { return nil }
        let base = preset(saved["style"] as? String ?? "club")
        guard let bd = try? JSONEncoder().encode(base),
              var merged = (try? JSONSerialization.jsonObject(with: bd)) as? [String: Any] else { return nil }
        merged.merge(saved) { _, new in new }
        // [ideas] settings saved before ideas with blocks set by hand keep them (manual)
        if saved["ideas"] == nil, !((saved["blocks"] as? [String: Any]) ?? [:]).isEmpty || !((saved["blocks2"] as? [String: Any]) ?? [:]).isEmpty {
            merged["ideas"] = ["mode": "manual", "boldness": 0.5, "without": [String](), "with": [String](), "recent": [String](), "recent_schemes": [String](), "recent_motifs": [String]()]
        }
        guard let md = try? JSONSerialization.data(withJSONObject: merged),
              var p = try? JSONDecoder().decode(LightGenParams.self, from: md) else { return nil }
        p.style = "club"   // retired styles load as club
        if saved["rows"] == nil { p.adoptLegacy(saved) }   // [rows] old params onto the new controls
        return p
    }

    var json: String {
        (try? String(decoding: JSONEncoder().encode(self), as: UTF8.self)) ?? style
    }

    /// [fuse] The parameters JSON marked as part of a batch (the engine reads `"bulk"`; it is not a generator setting).
    static func bulk(_ json: String) -> String {
        guard json.hasPrefix("{"), json.count > 2 else { return json }
        return "{\"bulk\":true," + json.dropFirst()
    }

    /// [flash] … marked with the output's flash limit: a show made while it is 5 or off may hit faster than once a beat.
    static func limited(_ json: String, perSecond: Int) -> String {
        guard perSecond != 3, json.hasPrefix("{"), json.count > 2 else { return json }
        return "{\"flash_limit\":\(perSecond)," + json.dropFirst()
    }

    /// Equal to its style's preset (seed aside)?
    var isPreset: Bool {
        var a = self, b = Self.preset(style)
        a.seed = 0; b.seed = 0
        return a == b
    }
}

struct LightJobUI: Equatable {
    var progress: Double = 0
    var label: String

    /// [songform2] The line for a job's stage ("analyse" | "stems" | "model" | "show").
    @MainActor static func label(stage: String) -> String {
        switch stage {
        case "stems": return L("light.job.stems", en: "Separating stems for the section model…")
        case "model": return L("light.job.model", en: "Section model listening…")
        case "show": return L("light.job.show", en: "Making the show…")
        case "themes": return L("light.job.themes", en: "Making the color set's themes…")
        default: return L("light.job.analyse", en: "Analyzing…")
        }
    }
}

struct LightGenDone: Equatable {
    var id = UUID()
    var ok: Int
    var total: Int
    var trackID: String?
    var message: String
    var isError: Bool
}

struct LightGenerateBanner: Equatable {
    enum Phase: Equatable {
        case running(done: Int, total: Int, fraction: Double, stage: String, trackTitle: String?)
        case listening(done: Int, total: Int, fraction: Double, line: String, held: Bool)
        case completed(LightGenDone)
    }

    var phase: Phase
}

/// [songform2] What the listening pass did with one track.
enum LightListenResult: Sendable {
    /// The model listened; `changed`: the show's sections differ from the first pass's.
    case listened(changed: Bool)
    /// The user's show since the first pass (edited, regenerated, removed): left alone.
    case skipped
    /// The model did not listen (why), or the show could not be made.
    case failed(String?)
}

/// [songform2] Progress of a batch's listening pass (see `LightModel.listenProgress`).
struct LightListenProgress: Equatable {
    var done: Int
    var total: Int
    /// Shows whose sections changed with the model's view (remade).
    var changed = 0
    /// Seconds spent on the tracks done so far (the estimate for the rest comes from it).
    var spent: Double = 0
    /// Held while a deck plays (the separation would compete with the mix for the GPU).
    var held = false

    /// Seconds a track before any is done (two at a time: see `LightModel.listenWide`).
    static let guess: Double = 7

    /// Seconds left, from the tracks done so far.
    var secondsLeft: Double { Double(total - done) * (done > 0 ? spent / Double(done) : Self.guess) }

    @MainActor var line: String {
        if held { return L("light.listen.held", en: "Section model: {d} of {n} · waits while a deck plays", ["d": done, "n": total]) }
        return L("light.listen.line", en: "Section model listening: {d} of {n} · {t} left", ["d": done, "n": total, "t": Self.duration(secondsLeft)])
    }

    @MainActor static func duration(_ s: Double) -> String {
        if s < 90 { return L("light.listen.sec", en: "about a minute") }
        if s < 3600 { return L("light.listen.min", en: "about {m} min", ["m": Int((s / 60).rounded())]) }
        return L("light.listen.hr", en: "about {h} h {m} min", ["h": Int(s / 3600), "m": Int((s.truncatingRemainder(dividingBy: 3600) / 60).rounded())])
    }
}

@MainActor @Observable
final class LightModel {
    static let shared = LightModel()

    // MARK: observed state

    private(set) var isOn = false
    private(set) var starting = false
    private(set) var lastError: String?
    private(set) var output: LightOutputChoice = .none
    private(set) var outputName: String?
    private(set) var outputError: String?
    /// [rig] The chosen output couldn't be opened (the engine then has none; kept until another choice or a Reopen).
    @ObservationIgnored private var openError: String?
    /// [rig] The output the engine really has.
    @ObservationIgnored private var applied: LightOutputChoice = .none
    /// [rig] What the engine last reported, and when the user last moved these on screen (its answer is a frame behind).
    @ObservationIgnored private var seenSettings: (blackout: Bool, master: Float)?
    @ObservationIgnored private var settingsTouched = Date.distantPast
    /// [rig] The user closed the output notice; it comes back at the next loss.
    var outputNoticeDismissed = false
    /// [rig] What the notice on the stage and in Perform says (nil = nothing is wrong, or it was closed).
    var outputNotice: String? {
        guard isOn, output != .none, let e = outputError, !outputNoticeDismissed else { return nil }
        return L("light.notice.output", en: "No signal to the lights ({o}): {e}", ["o": LightNames.output(output), "e": Self.plainError(e)])
    }
    /// [rig] "/dev/cu.usbserial-1: Input/output error (os error 5)" in words a DJ can act on; anything unknown stays as it is.
    static func plainError(_ e: String) -> String {
        for (code, text) in [("(os error 2)", L("light.err.gone", en: "it isn't plugged in")), ("(os error 5)", L("light.err.gone", en: "it isn't plugged in")),
                             ("(os error 6)", L("light.err.gone", en: "it isn't plugged in")), ("(os error 16)", L("light.err.busy", en: "another app is using it"))]
            where e.contains(code) { return text }
        return e
    }
    /// [rig] Perform's audio is stopped and the lights hold a steady look on a silent engine of their own.
    private(set) var holding = false
    /// [rig] The colors last seen lit, per fixture: the look held when the audio stops in a dark moment.
    @ObservationIgnored private var lastLook: [UInt32: Lighting.Color] = [:]
    @ObservationIgnored private var holdIDs: [String] = []
    private(set) var outputOK = false
    /// [livelayer] Live readouts (4 Hz): read by frame-loop labels, never observed by SwiftUI.
    @ObservationIgnored private(set) var fps: Double = 0
    @ObservationIgnored private(set) var renderMicros: Double = 0
    /// [perf] Why the rig is dark right now (nil = it isn't, or lighting is off); kept by `refresh`.
    private(set) var darkText: String?
    private(set) var deckLight: [Lighting.DeckLight] = Array(repeating: .none, count: Lighting.decks)
    @ObservationIgnored private(set) var deckWeight: [Double] = Array(repeating: 0, count: Lighting.decks)
    /// [mixlight] What the lights' mix brain decided (LightMix.swift draws it; polled with the frame).
    private(set) var mix = LightMixState()
    /// The venue (from the engine when on, else from the saved file).
    private(set) var venue: Lighting.Venue?
    private(set) var venueSource: String?
    private(set) var blackout = false
    private(set) var master: Double = 1
    @ObservationIgnored private var snapshotMix: LightMixState?
    /// [mixlight] How the lights follow the decks (default: by themselves).
    private(set) var followMode: Lighting.FollowMode = .auto
    private(set) var autoloop: String? = "dynamic"
    private(set) var autoloops: [String] = ["dynamic", "upbeat", "smooth", "random"]
    /// The live Build button needs the engine (lighting on); timeline builds and "build drama" work either way.
    var buildAvailable: Bool { isOn }
    // Build + follow source (LightBuild.swift sets these from the poll).
    /// A live build is running (latched or held).
    var building = false
    /// The Build button is held down (manual build until release).
    var buildHeld = false
    /// What the decks' lights follow: Summit's own decks or Pro DJ Link players (saved, applied at turn-on).
    var source: Lighting.Source = Lighting.Source(rawValue: UserDefaults.standard.string(forKey: "light.source") ?? "") ?? .engine
    var sourceStatus: Lighting.SourceStatus?
    /// The timeline's selected Build segment (its start, show units): opens its inspector.
    var pickedBuild: Double?
    /// Snapshots only: show this right-panel tab without touching the saved choice.
    var snapshotSide: String?
    /// The live 3D stage source (nil when off).
    private(set) var liveSource: LightingFrameSource?

    // Devices (read-only enumeration, refreshed while the screen is visible).
    private(set) var controlOnes: [Lighting.USBDevice] = []
    private(set) var serialPorts: [String] = []

    // Shows.
    private(set) var shows: [String: LightShowState] = [:]
    /// Library track ids SoundSwitch has a script for.
    private(set) var ssAvailable: Set<String> = []
    /// How each available track was matched to its SoundSwitch script: "path", "file" (file name) or "title".
    private(set) var ssMatch: [String: String] = [:]
    /// The path check above has finished at least once.
    private(set) var ssMatchDone = false
    /// Why a track's SoundSwitch import failed (persisted; cleared on success).
    private(set) var importErrors: [String: String] = UserDefaults.standard.dictionary(forKey: "light.importErrors") as? [String: String] ?? [:] {
        didSet { UserDefaults.standard.set(importErrors, forKey: "light.importErrors") }
    }
    @ObservationIgnored private var trackPaths: [String: String] = [:]
    /// SoundSwitch's own path for each matched track's script (the importer finds scripts by exact path bytes).
    @ObservationIgnored private var ssEntryPath: [String: String] = [:]
    @ObservationIgnored private var matchTask: Task<Void, Never>?
    private(set) var ssProject: String?
    private(set) var showsLoaded = false
    /// Bumped when any show file changes (timeline reloads).
    private(set) var showsRevision = 0
    /// The same for one track's show: a batch that finishes other shows leaves the timeline on this one alone.
    private var showRevisions: [String: Int] = [:]
    func showRevision(_ id: String?) -> Int { id.flatMap { showRevisions[$0] } ?? 0 }
    private(set) var jobs: [String: LightJobUI] = [:]
    /// Bulk import progress (done, total), nil when not importing.
    private(set) var importProgress: (done: Int, total: Int, failed: Int)?
    private(set) var generateProgress: (done: Int, total: Int)?
    private(set) var activeGenerateID: String?
    private(set) var lastGenerateDone: LightGenDone?
    @ObservationIgnored private var doneClearTask: Task<Void, Never>?
    /// [songform2] The second pass of a batch: the shows are made, the section model is now listening to the
    /// tracks it has not heard (stems separated in memory) and remaking the shows whose sections it changes.
    private(set) var listenProgress: LightListenProgress?

    var activeGenerateFraction: Double {
        guard let g = generateProgress else { return 0 }
        let activeJobProgress = activeGenerateID.flatMap { jobs[$0]?.progress } ?? 0
        return min(1, max(0, (Double(g.done) + activeJobProgress) / Double(max(1, g.total))))
    }

    var generateBanner: LightGenerateBanner? {
        if let g = generateProgress {
            let id = activeGenerateID ?? jobs.keys.sorted().first
            let stage = id.flatMap { jobs[$0]?.label } ?? L("light.job.analyse", en: "Analyzing…")
            let title = id.flatMap { app?.library.track(id: $0)?.title }
            return LightGenerateBanner(phase: .running(done: g.done, total: g.total, fraction: activeGenerateFraction, stage: stage, trackTitle: title))
        }
        if let l = listenProgress {
            let frac = min(1, max(0, Double(l.done) / Double(max(1, l.total))))
            return LightGenerateBanner(phase: .listening(done: l.done, total: l.total, fraction: frac, line: l.line, held: l.held))
        }
        if let done = lastGenerateDone {
            return LightGenerateBanner(phase: .completed(done))
        }
        return nil
    }

    func dismissGenerateDone() {
        doneClearTask?.cancel()
        doneClearTask = nil
        lastGenerateDone = nil
    }

    private func setGenerateDone(_ done: LightGenDone, autoClear: Bool = true) {
        doneClearTask?.cancel()
        doneClearTask = nil
        lastGenerateDone = done
        guard autoClear else { return }
        let doneID = done.id
        doneClearTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(6))
            guard let self, !Task.isCancelled, self.lastGenerateDone?.id == doneID else { return }
            self.lastGenerateDone = nil
            self.doneClearTask = nil
        }
    }

    /// [rows] The defaults for new shows. They change only through the sheet's "Use these for every new show"
    /// tick (or "Never use it" on the timeline): opening the sheet or Cancel never writes them.
    var params: LightGenParams {
        didSet { if !Self.isSnapshot { LightSettingsStore().save(params) } }
    }
    /// [rows] Where the open sheet starts (the show's own settings, or the defaults); never the defaults themselves.
    var sheetStart: LightGenParams?
    /// The Generate sheet: track ids it acts on (nil = closed). Any screen can open it via `askGenerate`.
    var sheetIDs: [String]?
    /// The Shows panel's selected track (the timeline shows its show).
    var selectedID: String? {
        didSet {
            if !syncingSelection {
                selectedIDs = selectedID.map { [$0] } ?? []
            }
        }
    }
    /// Multi-selection in the Shows panel (kept aligned with `LightShowsTableView.selectedRowIndexes`).
    var selectedIDs: Set<String> = []
    @ObservationIgnored private var syncingSelection = false

    func setSelection(primary: String?, all: Set<String>) {
        syncingSelection = true
        selectedID = primary
        selectedIDs = all
        syncingSelection = false
    }

    // MARK: services

    @ObservationIgnored weak var app: AppModel?
    @ObservationIgnored private var engine: Engine?
    @ObservationIgnored private var poll: Timer?
    @ObservationIgnored private var worker: Engine?
    @ObservationIgnored private var workerUsers = 0
    @ObservationIgnored private var workerIdle: Task<Void, Never>?
    @ObservationIgnored private var importTask: Task<Void, Never>?
    /// The generations under way: each is stopped by itself, a new one never restarts a stopped one.
    @ObservationIgnored private var generateRuns: [LightGenRun] = []
    @ObservationIgnored var screenVisible = false

    static let isSnapshot = CommandLine.arguments.contains("--snapshot")

    /// `SUMMIT_LIGHTING_DIR` (tests) or ~/summit/data/lighting — the engine's `data_dir()`.
    nonisolated static var dataDir: URL {
        if let d = ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"], !d.isEmpty { return URL(fileURLWithPath: d) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/lighting")
    }
    nonisolated static var showsDir: URL { dataDir.appendingPathComponent("shows") }

    private init() {
        // [rows] once: the remembered settings back to Club with every row on Auto (old values kept for Undo)
        if !Self.isSnapshot { LightSettingsMigration.run() }
        params = Self.isSnapshot ? .fresh() : LightSettingsStore().load()
        master = UserDefaults.standard.object(forKey: "light.master") as? Double ?? 1
        if let f = UserDefaults.standard.string(forKey: "light.follow"), let mode = Lighting.FollowMode.allCases.first(where: { $0.name == f }) { followMode = mode }
        if let a = UserDefaults.standard.string(forKey: "light.autoloop") { autoloop = a == "off" ? nil : a }
        // Only Art-Net to this Mac is restored; hardware is picked by hand each session.
        if let t = UserDefaults.standard.string(forKey: "light.artnet"), LightModel.isLocalTarget(t) { output = .artNet(t) }
        loadVenueFile()
    }

    func attach(_ app: AppModel) {
        if self.app == nil {
            self.app = app
            migrationToast()   // [rows]
            TrackBadges.hasLights = { [weak self] id in self?.shows[id] != nil }
            if Self.isSnapshot, let p = ProcessInfo.processInfo.environment["SUMMIT_LIGHT_SNAP"] {
                if p.contains("mix:") {   // [mixlight] deck loads need the library: wait for it
                    Task { @MainActor [weak self] in try? await Task.sleep(nanoseconds: 3_000_000_000); self?.runSnapshotScript(p) }
                } else { runSnapshotScript(p) }
            }
        }
        refreshShows()
    }

    /// Snapshot / test hooks (`--param` on the Lighting screen, `SUMMIT_LIGHT_SNAP` on any screen), comma-separated: `on`, `sel:<id>`, `gen:<id>`, `import`, `sheet:<id>`.
    func runSnapshotScript(_ p: String) {
        guard let app else { return }
        for part in p.split(separator: ",").map(String.init) {
            if part == "on" { turnOn() }
            else if part == "low" { LightEnergy.shared.set(.low) }   // [energy] snapshot QA: lighting on at Low
            else if part.hasPrefix("colorset:") {   // [colorsets] snapshot QA: "colorset:<set>/<theme>", "colorset:edit"
                let cs = LColorSets.shared
                cs.ensureLoaded()
                let f = part.dropFirst(9).split(separator: "/").map(String.init)
                if f.first == "edit" { cs.editorSelection = f.dropFirst().first; cs.editorOpen = true }
                else if f.first == "none" { cs.choose(nil) }
                else { cs.choose(f.first); if let t = f.dropFirst().first { cs.pick(t) } }
            }
            else if part.hasPrefix("sheetset:") { params.colorset = String(part.dropFirst(9)) }   // [colorsets] the Generate sheet with a set
            else if part == "shows" { snapshotSide = "shows" }
            else if part == "pixels" { snapshotSide = "pixels" }   // [pixels]
            else if part == "rig" { snapshotSide = "rig" }   // [rig]
            else if part.hasPrefix("rigcheck:") {   // [rig] snapshot QA: the light check at light <n>
                snapshotSide = "rig"
                LightRigModel.shared.load(); LightRigModel.shared.startCheck(); LightRigModel.shared.goto(Int(part.dropFirst(9)) ?? 0)
            }
            else if part == "import" {
                Task { @MainActor in
                    while !LightModel.shared.ssMatchDone { try? await Task.sleep(for: .milliseconds(100)) }
                    LightModel.shared.importSoundSwitch()
                }
            }
            else if part.hasPrefix("listen:") {   // [songform2] snapshot QA: the listening pass at "<done>/<total>" ("held" = waiting for the decks)
                let f = part.dropFirst(7).split(separator: "/").map(String.init)
                if f == ["off"] { listenProgress = nil; continue }
                var l = LightListenProgress(done: Int(f.first ?? "") ?? 0, total: Int(f.dropFirst().first ?? "") ?? 300)
                l.spent = Double(l.done) * 6.5
                l.held = f.contains("held")
                listenProgress = l
            }
            else if part.hasPrefix("sel:") { selectedID = String(part.dropFirst(4)) }
            else if part == "genui" {
                let apply: @MainActor () -> Void = { [weak self] in
                    guard let self, let app = self.app else { return }
                    guard let id = self.selectedID ?? app.library.tracks.first?.id else { return }
                    if self.selectedID == nil { self.selectedID = id }
                    self.dismissGenerateDone()
                    self.activeGenerateID = id
                    self.generateProgress = (0, 1)
                    self.jobs[id] = LightJobUI(progress: 0.58, label: L("light.job.stems", en: "Separating stems for the section model…"))
                }
                if selectedID != nil || !app.library.tracks.isEmpty {
                    apply()
                } else {
                    Task { @MainActor in
                        for _ in 0..<100 where app.library.tracks.isEmpty { try? await Task.sleep(for: .milliseconds(50)) }
                        apply()
                    }
                }
            }
            else if part == "gendone" {
                let apply: @MainActor () -> Void = { [weak self] in
                    guard let self, let app = self.app else { return }
                    let id = self.selectedID ?? app.library.tracks.first?.id
                    if self.selectedID == nil, let id { self.selectedID = id }
                    let title = id.flatMap { app.library.track(id: $0)?.title } ?? ""
                    self.generateProgress = nil
                    self.activeGenerateID = nil
                    if let id { self.jobs[id] = nil }
                    self.setGenerateDone(LightGenDone(ok: 1, total: 1, trackID: id,
                                                      message: L("light.gen.done1", en: "Light show ready: {t}", ["t": title]),
                                                      isError: false), autoClear: false)
                }
                if !app.library.tracks.isEmpty {
                    apply()
                } else if selectedID != nil {
                    apply()
                    let expectedID = lastGenerateDone?.id
                    Task { @MainActor [weak self] in
                        for _ in 0..<100 where app.library.tracks.isEmpty { try? await Task.sleep(for: .milliseconds(50)) }
                        guard let self, self.lastGenerateDone?.id == expectedID, let id = self.lastGenerateDone?.trackID,
                              let title = app.library.track(id: id)?.title, !title.isEmpty else { return }
                        self.lastGenerateDone?.message = L("light.gen.done1", en: "Light show ready: {t}", ["t": title])
                    }
                } else {
                    Task { @MainActor in
                        for _ in 0..<100 where app.library.tracks.isEmpty { try? await Task.sleep(for: .milliseconds(50)) }
                        apply()
                    }
                }
            }
            else if part.hasPrefix("gen:") { generate(part.dropFirst(4).split(separator: "+").map(String.init)) }   // several ids: "a+b+c" (a batch)
            else if part.hasPrefix("realign:") {   // [dropsync] snapshot QA: the sync check's Realign ("all" = Realign shows)
                let what = String(part.dropFirst(8))
                Task { @MainActor in
                    let s = LightSyncModel.shared
                    if what == "all" {
                        for _ in 0..<200 where !s.scanned { s.scanAll(); try? await Task.sleep(for: .milliseconds(100)) }
                        s.realign(s.affected.map(\.track_id))
                    } else {
                        for _ in 0..<100 where s.reports[what] == nil { try? await Task.sleep(for: .milliseconds(100)) }
                        s.realign([what])
                    }
                }
            }
            else if part.hasPrefix("sheet:") { let ids = [String(part.dropFirst(6))]; prepareSheet(ids); sheetIDs = ids }
            else if part.hasPrefix("addbuild:") { snapshotAddBuild(String(part.dropFirst(9))) }
            else if part == "holdbuild" {
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(1))
                    LightModel.shared.holdBuild()
                }
            }
            else if part.hasPrefix("deck:") {
                let id = String(part.dropFirst(5))
                PerformModel.shared.attach(api: app.api, library: app.library, playlists: app.playlists, player: app.player,
                                           toasts: app.toasts, undo: app.undoManager)
                PerformModel.shared.load(id, deck: 0)
            }
            else if part == "mixstate" {
                // [mixlight] snapshot QA: the indicator and the deck tags mid-blend (A leads, B 60 % in, C a layer)
                var st = LightMixState()
                st.lead = 0; st.second = 1; st.blend = 0.6
                st.roles = [.lead, .second, .layer, .off]; st.layer = [false, false, true, false]
                snapshotMix = st
            }
            else if part.hasPrefix("mix:") {
                // [mixlight] snapshot QA: "mix:<idA>+<idB>+<idC>": A leads, B blending in without lows, C a looped
                // layer (decks parked: the lights render paused decks at their playheads when nothing plays)
                let ids = part.dropFirst(4).split(separator: "+").map(String.init)
                let p = PerformModel.shared
                p.attach(api: app.api, library: app.library, playlists: app.playlists, player: app.player, toasts: app.toasts, undo: app.undoManager)
                if ids.count > 2 { p.deckCount = 4 }
                for (d, id) in ids.prefix(Lighting.decks).enumerated() { p.load(id, deck: d, announce: false) }
                Task { @MainActor in
                    for _ in 0..<150 where !(0..<min(ids.count, Lighting.decks)).allSatisfy({ p.decks[$0].loaded }) { try? await Task.sleep(for: .milliseconds(100)) }
                    try? await Task.sleep(for: .milliseconds(300))
                    p.send(.seek(deck: 0, seconds: 95))
                    if ids.count > 1 { p.send(.seek(deck: 1, seconds: 40)); p.setEQ(1, .low, 0); p.setVolume(1, 0.9) }
                    if ids.count > 2 { p.send(.seek(deck: 2, seconds: 60)); p.setVolume(2, 0.8); LightModel.shared.setRole(2, .layer) }
                    if ids.count > 3 { p.setVolume(3, 0) }
                }
            }
            else if part.hasPrefix("seek:"), let t = Double(part.dropFirst(5)) {
                // after the load: park deck A at t (lighting renders the paused deck's position)
                let playing = p.split(separator: ",").contains("play")
                Task { @MainActor in
                    let p = PerformModel.shared
                    for _ in 0..<100 where !(p.decks[0].loaded) { try? await Task.sleep(for: .milliseconds(100)) }
                    try? await Task.sleep(for: .milliseconds(300))
                    p.send(.seek(deck: 0, seconds: t))
                    if playing { p.send(.play(deck: 0)) }   // [rig] "play": a running show in the shot
                }
            }
        }
    }


    static func isLocalTarget(_ t: String) -> Bool {
        let host = t.split(separator: ":").first.map(String.init) ?? t
        return ["127.0.0.1", "localhost", "::1", ""].contains(host)
    }

    // MARK: on / off

    /// Turn lighting on: starts Perform's engine if needed (lighting follows its decks), enables the renderer on the
    /// MAIN venue, applies the chosen output and settings, binds saved shows to loaded decks.
    func turnOn() {
        guard !isOn, !starting else { return }
        starting = true
        lastError = nil
        let perf = PerformModel.shared
        if perf.engine == nil { perf.startAudio() }
        guard let e = perf.engine else {
            starting = false
            lastError = perf.engineError ?? L("light.err.noEngine", en: "The Perform engine couldn't start, so lighting can't follow the decks.")
            return
        }
        do {
            try e.lighting.enable(venue: LightPixelPrefs.venueArg)   // [pixels] nil = MAIN
        } catch {
            starting = false
            lastError = L("light.err.enable", en: "Lighting didn't start: {e}", ["e": error.localizedDescription])
            return
        }
        engine = e
        let l = e.lighting
        try? l.setMaster(master)
        try? l.setFollow(followMode)
        try? l.setAutoloop(autoloop)
        try? l.setBlackout(blackout)
        LightFlashLimit.shared.apply(to: l)   // [flash] the photosensitivity limit
        LightEnergy.shared.apply(to: l)   // [energy] the remembered level (Low / High)
        LColorSets.shared.apply(to: l)   // [colorsets] the remembered colour set and theme
        applyOutput(output, announce: false)
        if source != .engine { try? l.setSource(source) }
        if let v = l.venue() { venue = v }
        liveSource = VizEngineSource(engine: e)
        isOn = true
        Self.keptOff = false
        starting = false
        for d in 0..<min(Lighting.decks, perf.trackIDs.count) { if let id = perf.trackIDs[d] { _ = try? l.loadSavedShow(deck: d, trackId: id) } }
        startPolling()
        refresh()
    }

    /// Off: render thread joined, output blacked out and closed, shows freed. Nothing lighting-related runs after.
    func turnOff() {
        guard isOn else { return }
        Self.keptOff = true
        LightRigModel.shared.stopCheck()   // [rig]
        holding = false; holdIDs = []; lastLook = [:]; openError = nil; applied = .none; outputNoticeDismissed = false   // [rig]
        seenSettings = nil
        followKeys = [:]; gridFollow = [:]   // the next turn-on hands the decks' grids over again
        engine?.lighting.disable()
        engine = nil
        liveSource = nil
        isOn = false
        LightFlashLimit.shared.note(limiting: false)
        fps = 0; renderMicros = 0; outputOK = false; outputError = nil; outputName = nil
        deckLight = Array(repeating: .none, count: Lighting.decks); deckWeight = Array(repeating: 0, count: Lighting.decks)
        mix = LightMixState()
        building = false; buildHeld = false; sourceStatus = nil; rigWaiting = nil
        stopPolling()
    }

    /// Summit is quitting: the rig goes dark instead of holding its last frame. At most a second, so a stuck interface
    /// can't hold up the quit. With another DJ's players as the source the rig is theirs: left as it is.
    func goDarkForQuit(wait: Double = 1) {
        guard isOn, source == .engine || sourceStatus?.following == .engine, let l = engine?.lighting else { return }
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInteractive).async {
            l.disable()
            usleep(80_000)   // a serial interface sends its last (dark) frame on a thread of its own
            done.signal()
        }
        _ = done.wait(timeout: .now() + wait)
    }

    /// [rig] The chosen rig changed (another venue, or its file): the running lights take it over without a restart
    /// (the output, holds and overrides stay); the stage is rebuilt on it.
    /// A rig without lights yet (just made) doesn't take the running lights: they stay on the rig they are on until
    /// it has its first one (`rigWaiting`, said in the Rig tab).
    func useRig() {
        rigRevision += 1
        rigWaiting = nil
        if let l = liveLighting, let e = engine {
            let want = LightRigPrefs.name
            if let now = venue, now.name != want, !now.fixtures.isEmpty, LightRigFile.load(want)?.fixtures.isEmpty == true {
                rigWaiting = now.name
                return
            }
            do {
                try l.useVenue(want)
                venue = l.venue() ?? venue
                liveSource = VizEngineSource(engine: e)
                return
            } catch { lastError = L("light.err.rig", en: "The rig didn't change: {e}", ["e": error.localizedDescription]) }
        } else { loadVenueFile() }
    }
    /// Bumped when the rig or its file changes (the stage's demo redraws on it).
    private(set) var rigRevision = 0
    /// The rig the running lights stay on while the chosen one has no lights yet (nil = they are on the chosen one).
    private(set) var rigWaiting: String?

    func toggle() { isOn ? turnOff() : turnOn() }

    // MARK: polling (only while on, or while the screen is visible)

    private func startPolling() {
        guard poll == nil else { return }
        let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.refresh() } }
        t.tolerance = 0.05   // [swcpu] wake with the other pollers
        RunLoop.main.add(t, forMode: .common)
        poll = t
    }

    private func stopPolling() {
        guard !screenVisible || !isOn else { return }
        poll?.invalidate(); poll = nil
    }

    func screenAppeared() {
        screenVisible = true
        refreshDevices()
        refreshShows()
        if isOn { startPolling() }
    }

    func screenDisappeared() {
        screenVisible = false
        LightRigModel.shared.stopCheck()   // [rig] a light check never outlives the screen
        if !isOn { poll?.invalidate(); poll = nil }
    }

    /// Slow state: fps, output health, per-deck source. Detects Perform's engine going away (Stop audio).
    /// The running engine's lighting (nil when off).
    var liveLighting: Lighting? { isOn ? engine?.lighting : nil }

    func refresh() {
        guard isOn else { return }
        if let now = PerformModel.shared.engine { if now !== engine { follow(now) } } else if !holding { holdLook() }   // [rig]
        guard let e = engine else { return }
        if holding, PerformModel.shared.decks.contains(where: { $0.playing }) { releaseHold() }
        let f = e.lighting.frame()
        let newFps = Double(f.fps).rounded()
        if newFps != fps { fps = newFps }
        LightFlashLimit.shared.note(limiting: f.flashLimiting)   // [flash]
        let us = (Double(f.renderMicros) * 10).rounded() / 10
        if abs(us - renderMicros) > 0.5 { renderMicros = us }
        // [rig] Blackout and the master moved on a control surface (Control One): the screen used to keep showing its own.
        if let last = seenSettings, Date().timeIntervalSince(settingsTouched) > 0.5 {
            if f.blackout != last.blackout, f.blackout != blackout { blackout = f.blackout }
            if f.master != last.master, abs(Double(f.master) - master) > 0.004 { master = Double(f.master) }
        }
        seenSettings = (f.blackout, f.master)
        if f.outputOK != outputOK { outputOK = f.outputOK }
        let dl = (0..<Lighting.decks).map { f.deckLight($0) }
        let mx = snapshotMix ?? LightMixState(f)   // [mixlight] snapshot QA can pin a mix state ("mixstate")
        if mx != mix { mix = mx }
        if dl != deckLight { deckLight = dl }
        // A show bound right as a load finished can land on the previous load generation (the engine then drops it
        // and plays the autoloop): rebind once per second while a deck with a saved show is on its autoloop.
        let perf = PerformModel.shared
        // Also a deck with no light at all: filled by an instant double with "Without a show: Dark".
        for d in 0..<Lighting.decks where dl[d] == .autoloop || dl[d] == .none {
            guard d < perf.trackIDs.count, let id = perf.trackIDs[d], shows[id] != nil, perf.decks[d].loaded else { continue }
            let now = Date().timeIntervalSince1970
            if now - (rebindAt[d] ?? 0) > 1 { rebindAt[d] = now; _ = try? e.lighting.loadSavedShow(deck: d, trackId: id) }
        }
        let dark = holding ? L("light.hold.audio", en: "Perform's audio is stopped: the lights hold this look until music plays or you turn them off")
            : darkReason()   // [perf] the stage's "why dark" line, updated here (4 Hz) only when it changes
        if dark != darkText { darkText = dark }
        applyGridFollow()   // [dropsync]
        LightRigModel.shared.deckPlaying(musicPlaying)   // [rig]
        refreshLive(e.lighting)
        let w = (0..<Lighting.decks).map { (Double(f.weight($0)) * 20).rounded() / 20 }
        if w != deckWeight { deckWeight = w }
        // [zerocopy] output name / error from the render thread's region (no JSON, no lighting mutex); the full
        // status (autoloop names: static) only until they're known, or while the region has nothing (off / bypass)
        if let o = e.lighting.outputStatus(), !autoloops.isEmpty {
            if o.output != outputName { outputName = o.output }
            let err = openError ?? o.error
            if err != outputError { outputError = err }
            if err == nil, outputNoticeDismissed { outputNoticeDismissed = false }
        } else if let s = e.lighting.status() {
            if s.output != outputName { outputName = s.output }
            if (openError ?? s.output_error) != outputError { outputError = openError ?? s.output_error }
            if s.autoloops != autoloops, !s.autoloops.isEmpty { autoloops = s.autoloops }
        }
        if Int(Date().timeIntervalSince1970 * 4) % 8 == 0 {
            if screenVisible { refreshDevices() }
            checkControlSurface(e.lighting)
        }
    }

    /// Music is playing: on one of Summit's decks, or on a player the lights follow over Pro DJ Link.
    var musicPlaying: Bool {
        if PerformModel.shared.decks.contains(where: { $0.playing }) { return true }
        guard let l = liveLighting else { return false }
        return Self.linkPlaying(source: source, following: sourceStatus?.following, clockDeck: l.liveFrame().clockDeck)
    }
    /// The light clock runs on a deck that isn't Summit's: a player on the link is playing.
    nonisolated static func linkPlaying(source: Lighting.Source, following: Lighting.Source?, clockDeck: Int?) -> Bool {
        source == .prodjlink && following != .engine && clockDeck != nil
    }

    @ObservationIgnored private var controlChecking = false
    /// A lighting surface plugged in mid-set connects, an unplugged one lets go of what it held. One check at a time.
    private func checkControlSurface(_ l: Lighting) {
        guard !controlChecking, !Self.isSnapshot, !Self.outputLockedForTests else { return }
        controlChecking = true
        Task.detached(priority: .utility) {
            l.checkControl()
            await MainActor.run { LightModel.shared.controlChecking = false }
        }
    }

    func refreshDevices() {
        Task.detached(priority: .utility) {
            let usb = Lighting.usbDevices()
            let ports = Lighting.serialPorts()
            await MainActor.run {
                let m = LightModel.shared
                if usb.map(\.serial) != m.controlOnes.map(\.serial) { m.controlOnes = usb }
                if ports != m.serialPorts { m.serialPorts = ports }
            }
        }
    }

    private func loadVenueFile() {
        let url = LightRigFile.file(LightRigPrefs.name)   // [rig] the chosen rig, not always MAIN
        guard let d = try? Data(contentsOf: url), let v = try? JSONDecoder().decode(Lighting.Venue.self, from: d) else { return }
        venue = v
        venueSource = v.source
    }

    // MARK: controls

    private func choose(_ o: LightOutputChoice) {
        output = o
        if case .artNet(let t) = o { UserDefaults.standard.set(t, forKey: "light.artnet") }
        else { UserDefaults.standard.removeObject(forKey: "light.artnet") }
    }

    func setOutput(_ o: LightOutputChoice) {
        choose(o)
        if isOn { applyOutput(o, announce: true) }
    }

    /// [uifuzz] Set by the UI fuzzer (Tests/UIQATests): every output but None is refused, so pressing every control
    /// never sends DMX / Art-Net or opens a Control One.
    static var outputLockedForTests = false

    /// Counts the outputs asked for: one that opens in the background may be outdated when it is done.
    @ObservationIgnored private var outputRun = 0

    private func applyOutput(_ o: LightOutputChoice, announce: Bool) {
        outputRun += 1
        guard let e = engine else { return }
        if Self.outputLockedForTests, o != .none, !Self.isSimulated(o) { return }
        openError = nil
        if case .controlOne = o, applied.isElsewhere {   // it is tried first, while the running output goes on (up to 1.5 s)
            let run = outputRun, l = e.lighting
            Task.detached(priority: .userInitiated) {
                let r = Result { try l.setOutput(o.engineOutput) }
                await MainActor.run {
                    let m = LightModel.shared
                    guard m.engine === e else { return }
                    if run == m.outputRun { m.outputSet(o, r, announce: announce) }
                    else if case .success = r { m.applied = o; m.applyOutput(m.output, announce: false) }   // another one was chosen since
                }
            }
            return
        }
        outputSet(o, Result { try e.lighting.setOutput(o.engineOutput) }, announce: announce)
    }

    private func outputSet(_ o: LightOutputChoice, _ r: Result<Void, Error>, announce: Bool) {
        guard let e = engine else { return }
        switch r {
        case .success:
            applied = o
            outputError = nil
            if announce { outputNoticeDismissed = false }
        case .failure(let error) where applied != o && applied != .none:
            // The running output wasn't touched: the lights stay on it.
            choose(applied)
            app?.toasts.error(L("light.err.outputStays", en: "{new} didn't open: {e}. The lights stay on {old}.",
                                ["new": LightNames.output(o), "e": Self.plainError(error.localizedDescription), "old": LightNames.output(applied)]))
        case .failure(let error):
            // Reopening the output it already has: that one goes on trying by itself, and reports its own error.
            if applied != o {
                try? e.lighting.setOutput(.none)
                applied = .none
                openError = error.localizedDescription
            }
            outputError = error.localizedDescription
            if announce { outputNoticeDismissed = false }
            if outputNotice == nil { app?.toasts.error(L("light.err.output", en: "Output didn't open: {e}", ["e": Self.plainError(error.localizedDescription)])) }   // [rig] the notice says it already
        }
        refresh()
    }

    /// [rig] A pseudo-terminal in the temporary folder standing in for an Enttec (tests): never a device.
    static func isSimulated(_ o: LightOutputChoice) -> Bool {
        if case .enttec(let p, _) = o { return p.hasPrefix(NSTemporaryDirectory()) }
        return false
    }

    /// UI QA: the lights run on Perform's own engine.
    var engineIsPerforms: Bool { engine != nil && engine === PerformModel.shared.engine }

    /// [rig] The notice's button: open the chosen output again now.
    func reopenOutput() { if isOn { applyOutput(output, announce: true) } }

    // MARK: [rig] Perform's audio stops and starts under running lights

    /// The audio stopped (Stop audio, or its engine was replaced later): the rig must not go dark mid-set. The running
    /// lights move to a silent engine without a restart and hold a steady look in the colors they had.
    private func holdLook() {
        guard let old = engine else { return }
        do {
            let quiet = try Engine(.null)
            rememberLook()
            try quiet.lighting.takeOver(from: old)
            attached(quiet)
        } catch {   // never keep the sound card from being let go
            old.lighting.disable()
            engine = nil; liveSource = nil; isOn = false; building = false; buildHeld = false; sourceStatus = nil
            lastError = L("light.err.audioStopped", en: "Lighting turned off because Perform's audio was stopped.")
            poll?.invalidate(); poll = nil
            return
        }
        holding = true
        guard source == .engine, let l = liveLighting, let v = venue else { return }   // Pro DJ Link plays on by itself
        // At half level, one override per color; lights without a known color take the warm default.
        var groups: [Lighting.Color: [String]] = [:]
        for f in v.fixtures where f.kind != "fog" { groups[lastLook[f.id] ?? Self.warm, default: []].append("fixture:\(f.id)") }
        for (i, g) in groups.sorted(by: { $0.value[0] < $1.value[0] }).enumerated() {
            let id = "audio-hold-\(i)"
            if (try? l.press(.init(id: id, kind: .intensity(level: 0.5, color: g.key), groups: g.value, priority: 5))) != nil { holdIDs.append(id) }
        }
    }
    private static func color(_ f: LightFixture) -> Lighting.Color {
        .init(r: Int(f.r), g: Int(f.g), b: Int(f.b), w: Int(f.w), a: Int(f.a), uv: Int(f.uv))
    }
    private static let warm = Lighting.Color(r: 255, g: 140, b: 40)

    /// The audio is back (or a new engine): its decks lead the lights again; the held look stays until one plays.
    private func follow(_ e: Engine) {
        guard let old = engine else { return }
        do { try e.lighting.takeOver(from: old) } catch { lastError = error.localizedDescription; return }
        attached(e)
        let perf = PerformModel.shared
        for d in 0..<min(Lighting.decks, perf.trackIDs.count) { if let id = perf.trackIDs[d] { _ = try? e.lighting.loadSavedShow(deck: d, trackId: id) } }
    }

    private func attached(_ e: Engine) {
        engine = e
        followKeys = [:]; gridFollow = [:]
        liveSource = VizEngineSource(engine: e)
    }

    private func releaseHold() {
        for id in holdIDs { try? liveLighting?.release(override: id) }
        holdIDs = []; holding = false
    }

    /// Every light of the rig into `darkBuffer`.
    private func readFixtures() -> Int {
        let want = Self.fixtureRoom(venue?.fixtures.count ?? 0)
        if darkBuffer.count < want { darkBuffer = Array(repeating: LightFixture(), count: want) }
        return fixtures(into: &darkBuffer)
    }
    nonisolated static func fixtureRoom(_ lights: Int) -> Int { max(32, lights) }

    private func rememberLook() {
        let n = readFixtures()
        for f in darkBuffer.prefix(n) where f.intensity > 0.02 {
            lastLook[f.id] = Self.color(f)
        }
    }

    func setBlackout(_ on: Bool) {
        settingsTouched = Date()
        blackout = on
        try? engine?.lighting.setBlackout(on)
    }

    func setMaster(_ v: Double) {
        settingsTouched = Date()
        master = max(0, min(1, v))
        UserDefaults.standard.set(master, forKey: "light.master")
        try? engine?.lighting.setMaster(master)
    }

    // [mixlight]
    func setFollow(_ mode: Lighting.FollowMode) {
        followMode = mode
        UserDefaults.standard.set(mode.name, forKey: "light.follow")
        try? engine?.lighting.setFollow(mode)
    }

    /// Pin the lead to a deck (nil = the mix decides again). Not remembered across launches.
    func setHold(_ deck: Int?) {
        try? engine?.lighting.setHold(deck: deck)
        mix.hold = deck
    }

    /// The user's role for a deck (auto = inferred). Not remembered across launches.
    func setRole(_ deck: Int, _ role: Lighting.RoleChoice) {
        try? engine?.lighting.setRole(deck: deck, role)
        if mix.choices.indices.contains(deck) { mix.choices[deck] = role }
    }

    func setAutoloop(_ name: String?) {
        autoloop = name
        UserDefaults.standard.set(name ?? "off", forKey: "light.autoloop")
        try? engine?.lighting.setAutoloop(name)
    }

    /// Live fixture output for previews (deck header strip). Returns 0 when off.
    func fixtures(into buffer: inout [LightFixture]) -> Int {
        guard isOn, let e = engine else { return 0 }
        return e.lighting.fixtures(into: &buffer)
    }

    // MARK: why is the stage dark?

    @ObservationIgnored private var rebindAt: [Int: Double] = [:]
    @ObservationIgnored private var firstLitCache: [String: Double?] = [:]
    @ObservationIgnored private var darkBuffer: [LightFixture] = []

    /// Track time (s) where a show first lights anything, nil if never / no show. Cached per show revision.
    func firstLit(_ id: String) -> Double? {
        let key = "\(id)#\(showsRevision)"
        if let v = firstLitCache[key] { return v }
        var v: Double?
        if let js = Lighting.showJSON(trackId: id), let doc = try? JSONDecoder().decode(LightShowDoc.self, from: Data(js.utf8)) {
            v = (doc.tracks ?? []).flatMap(\.cues).filter { max($0.intensity ?? 1, $0.intensity_to ?? 0) > 0.02 }
                .map { doc.seconds($0.start) }.min()
        }
        firstLitCache[key] = v
        return v
    }

    /// A plain reason when the rig is dark while lighting is on, nil when something is lit.
    func darkReason() -> String? {
        guard isOn else { return nil }
        let n = readFixtures()
        var lit = false
        for f in darkBuffer.prefix(n) where f.intensity > 0.02 {
            lit = true
            if !holding { lastLook[f.id] = Self.color(f) }   // [rig]
        }
        if lit { return nil }
        if blackout { return L("light.dark.blackout", en: "Blackout is on") }
        if master < 0.02 { return L("light.dark.master", en: "Master dimmer is at 0") }
        let perf = PerformModel.shared
        let loaded = (0..<min(perf.deckCount, perf.trackIDs.count)).filter { perf.trackIDs[$0] != nil && perf.decks[$0].loaded }
        if loaded.isEmpty { return L("light.dark.empty", en: "Load a track: the lights follow the decks") }
        let d = perf.reference.flatMap { loaded.contains($0) ? $0 : nil } ?? loaded[0]
        guard let id = perf.trackIDs[d] else { return nil }
        if shows[id] != nil {
            let pos = perf.playhead[d]
            if let start = firstLit(id), pos < start {
                return L("light.dark.intro", en: "Dark intro: lights start at {t}",
                         ["t": String(format: "%d:%02d", start.trapFreeInt() / 60, start.trapFreeInt() % 60)])
            }
            return L("light.dark.show", en: "The show is dark here")
        }
        if autoloop == nil { return L("light.dark.noAuto", en: "No show for this track, and tracks without one are set to Dark") }
        return nil
    }

    // MARK: Perform hooks

    /// A track finished loading on a deck: bind its saved show (or the autoloop).
    func deckLoaded(_ d: Int, trackID: String) {
        guard isOn, let e = engine else { return }
        _ = try? e.lighting.loadSavedShow(deck: d, trackId: trackID)
    }

    // [dropsync] The show follows the deck's grid in the engine (perform/DROPSYNC.md): section starts stay on
    // their audio time (pulled at most half a beat to the grid's nearest beat) and the beats in between ride the
    // grid's. It replaces [cuesgrid]'s re-time of beat 0 onto the grid's nearest downbeat, which moved the whole
    // show (and its drops) by up to two beats when the grid's bar line was not the show's.
    /// The grid deck `d` plays for `trackID` is the user's (a grid edit, or a track loaded with the user's grid):
    /// its show follows it from now on. Also called after every grid edit, to hand the engine the new beats.
    func followDeckGrid(_ d: Int, trackID: String) {
        guard (0..<Lighting.decks).contains(d) else { return }
        userGridDecks[d] = trackID
        followKeys[d] = nil
        applyGridFollow()
    }

    /// Per deck: follow the deck's grid when it knows the beats better than the show's own analysis (the user's
    /// grid, or the deck plays its dynamic grid), else the show's own clock. Re-applied when the load, the grid
    /// mode or the grid changes (polled with the lighting state, 4×/s).
    private func applyGridFollow() {
        guard isOn, let e = engine else { return }
        let perf = PerformModel.shared
        let snap = e.snapshot()
        for d in 0..<min(Lighting.decks, perf.trackIDs.count) {
            let deck = snap.deck(d)
            let id = d < perf.trackIDs.count ? perf.trackIDs[d] : nil
            if userGridDecks[d] != nil, userGridDecks[d] != id { userGridDecks[d] = nil }
            let want = deck.isLoaded && id != nil && (userGridDecks[d] != nil || deck.gridDynamic)
            let key = "\(deck.loadGen)#\(want)#\(deck.gridDynamic)#\(shows[id ?? ""] != nil)#\(showsRevision)"
            guard followKeys[d] != key else { continue }
            followKeys[d] = key
            gridFollow[d] = e.lighting.followGrid(deck: d, on: want)
        }
    }
    /// Decks whose grid is the user's (deck → track).
    @ObservationIgnored private(set) var userGridDecks: [Int: String] = [:]
    @ObservationIgnored private var followKeys: [Int: String] = [:]
    /// The engine's last answer per deck (following, beats, how far the grid moves the show) for the "why" / tests.
    @ObservationIgnored private(set) var gridFollow: [Int: Lighting.GridFollow] = [:]
    // [/dropsync]

    /// A show file changed: rebind it on any deck holding that track.
    private func rebind(_ id: String) {
        guard isOn, let e = engine else { return }
        for d in 0..<min(Lighting.decks, PerformModel.shared.trackIDs.count) where PerformModel.shared.trackIDs[d] == id {
            if (try? e.lighting.loadSavedShow(deck: d, trackId: id)) != true { try? e.lighting.loadShow(deck: d, json: nil) }
        }
    }

    // MARK: show index

    /// Scan the shows folder (meta only) and SoundSwitch's TrackMap, off the main thread.
    /// (track id, SoundSwitch key) per library track, cached per library revision.
    nonisolated private static let keyCache = OSAllocatedUnfairLock<(String, [(String, String)])>(initialState: ("", []))
    nonisolated static func trackKeys(_ tracks: [Track], revision: Int) -> [(String, String)] {
        // Keyed on the library load (revision) and the very array (count, buffer), not the revision alone.
        let base = tracks.withUnsafeBufferPointer { UInt(bitPattern: $0.baseAddress) }
        let key = "\(revision):\(tracks.count):\(base)"
        if let hit = keyCache.withLock({ $0.0 == key ? $0.1 : nil }) { return hit }
        let keys = tracks.map { ($0.id, LightSoundSwitch.key(artist: $0.artist, title: $0.title)) }
        keyCache.withLock { $0 = (key, keys) }
        return keys
    }

    func refreshShows() {
        guard let library = app?.library, library.state.isLoaded else { return }
        // [perf100k] The artist + title keys of every track are built off the main thread, once per library load
        // (100k tracks: ~1 s of string folding on main on every Lighting visit before).
        let all = library.tracks, rev = library.revision
        Task.detached(priority: .utility) {
            let tracks = LightModel.trackKeys(all, revision: rev)
            let shows = LightModel.scanShows()
            // Publish the show index first: parsing SoundSwitch's files below can take seconds at launch.
            await MainActor.run {
                let m = LightModel.shared
                if m.shows != shows { m.shows = shows; m.badgesChanged() }
            }
            let ss = LightSoundSwitch.scripted()
            let keys = Set(ss.map { LightSoundSwitch.key(artist: $0.artist, title: $0.title) })
            let candidates = tracks.filter { keys.contains($0.1) }
            let proj = LightSoundSwitch.projectPath()
            await MainActor.run {
                let m = LightModel.shared
                if m.shows != shows { m.shows = shows; m.badgesChanged() }
                m.ssProject = proj
                m.showsLoaded = true
                m.matchSoundSwitch(ss, candidates: candidates)
            }
        }
    }

    /// Which library track each SoundSwitch script belongs to. Artist + title only nominates candidates; the file
    /// path decides (exact path, then file name — the same rule the engine's importer uses). A title match with no
    /// path match is kept only when it's the one library track with that artist + title.
    private func matchSoundSwitch(_ ss: [LightSSEntry], candidates: [(String, String)]) {
        guard let api = app?.api else { return }
        // Swift compares strings canonically (NFC = NFD), the engine compares bytes: keep SoundSwitch's own spelling of
        // the path and hand that to the importer (accented names like "Tiësto" otherwise fail as "no script").
        var byPath: [String: String] = [:], byFile: [String: String] = [:]
        for e in ss {
            byPath[e.path.precomposedStringWithCanonicalMapping] = e.path
            byFile[(e.path as NSString).lastPathComponent.precomposedStringWithCanonicalMapping.lowercased()] = e.path
        }
        let keyCount = Dictionary(candidates.map { ($0.1, 1) }, uniquingKeysWith: +)
        let ssPathByKey = Dictionary(ss.map { (LightSoundSwitch.key(artist: $0.artist, title: $0.title), $0.path) }, uniquingKeysWith: { a, _ in a })
        matchTask?.cancel()
        matchTask = Task { [weak self] in
            guard let self else { return }
            var match: [String: String] = [:]
            for (id, key) in candidates {
                if Task.isCancelled { return }
                if self.trackPaths[id] == nil, let info = try? await api.performTrack(id) { self.trackPaths[id] = info.path }
                let path = self.trackPaths[id]
                if let path, let p = byPath[path.precomposedStringWithCanonicalMapping] { match[id] = "path"; self.ssEntryPath[id] = p }
                else if let path, let p = byFile[(path as NSString).lastPathComponent.precomposedStringWithCanonicalMapping.lowercased()] {
                    match[id] = "file"; self.ssEntryPath[id] = p
                }
                else if keyCount[key] == 1 { match[id] = "title"; self.ssEntryPath[id] = ssPathByKey[key] }
            }
            if match != self.ssMatch { self.ssMatch = match }
            let avail = Set(match.keys)
            if avail != self.ssAvailable { self.ssAvailable = avail }
            self.ssMatchDone = true
        }
    }

    private struct MetaOnly: Decodable {
        struct Meta: Decodable { var generator: String?; var style: String? }
        var meta: Meta
    }

    nonisolated static func scanShows() -> [String: LightShowState] {
        let fm = FileManager.default
        guard let files = try? fm.contentsOfDirectory(atPath: showsDir.path) else { return [:] }
        var out: [String: LightShowState] = [:]
        for f in files where f.hasSuffix(".json") {
            let id = String(f.dropLast(5))
            out[id] = readState(showsDir.appendingPathComponent(f))
        }
        return out
    }

    nonisolated static func readState(_ url: URL) -> LightShowState {
        // Meta comes first in the file; read just the head when the file is big.
        guard let h = FileHandle(forReadingAtPath: url.path) else { return .other("?") }
        defer { try? h.close() }
        let head = (try? h.read(upToCount: 4096)) ?? Data()
        let s = String(decoding: head, as: UTF8.self)
        func field(_ k: String) -> String? {
            guard let r = s.range(of: "\"\(k)\"") else { return nil }
            let rest = s[r.upperBound...].drop { $0 == " " || $0 == ":" }
            guard rest.first == "\"" else { return nil }
            return String(rest.dropFirst().prefix { $0 != "\"" })
        }
        let gen = field("generator") ?? ""
        if gen.hasPrefix("soundswitch") { return .soundswitch }
        if gen.hasPrefix("summit") { return .generated(field("style") ?? "club") }
        if gen.isEmpty, let d = try? Data(contentsOf: url), let m = try? JSONDecoder().decode(MetaOnly.self, from: d) {
            let g = m.meta.generator ?? ""
            if g.hasPrefix("soundswitch") { return .soundswitch }
            if g.hasPrefix("summit") { return .generated(m.meta.style ?? "club") }
            return .other(g)
        }
        return .other(gen)
    }

    func updateShow(_ id: String) {
        let url = Self.showsDir.appendingPathComponent("\(id).json")
        if FileManager.default.fileExists(atPath: url.path) { shows[id] = Self.readState(url) } else { shows[id] = nil }
        showsRevision += 1
        showRevisions[id, default: 0] += 1
        badgesChanged()
        rebind(id)
        liveLighting?.showsChanged()
    }

    private func badgesChanged() {
        NotificationCenter.default.post(name: TrackBadges.changed, object: nil)
    }

    func state(of id: String) -> LightShowState? { shows[id] }

    // MARK: worker engine (generation + import only while they run)

    func acquireWorker() throws -> Engine {
        workerIdle?.cancel(); workerIdle = nil
        workerUsers += 1
        if let w = worker { return w }
        do {
            let w = try Engine(.null)
            worker = w
            return w
        } catch {
            workerUsers -= 1
            throw error
        }
    }

    func releaseWorker() {
        workerUsers = max(0, workerUsers - 1)
        guard workerUsers == 0 else { return }
        workerIdle = Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            guard let self, !Task.isCancelled, self.workerUsers == 0 else { return }
            self.worker?.lighting.disable()
            self.worker = nil   // drops the engine: no thread left
        }
    }

    // MARK: generate

    /// Generate (or regenerate) shows for these tracks with `params`, one after another, progress per track.
    /// Undo restores the shows they replaced.
    /// [seeds] A track with a show keeps its variation (seed, locks, set memory) unless `newVariation`
    /// (then its seed is rolled, unless locked); without `params` it regenerates with its own stored settings.
    /// [fuse] Generate for up to this many tracks at once lets the section model separate stems per track
    /// (seconds of GPU each) while each show is made.
    /// [songform2] A bigger batch makes every show first from the analysis (under a second a track: the shows
    /// are there at once), then listens: the section model hears each track it has not heard before (its stems
    /// separated in memory, about 10 s a track) and the shows whose sections it changes are remade with the same
    /// variation. The listening pass shows its progress and time left, can be stopped (the shows stay), and
    /// waits while a deck plays. A track is listened to once: its frames are kept (data/cache/sections).
    static let sectionsSeparateMax = 3

    nonisolated static func uniqueIDs(_ ids: [String]) -> [String] {
        var seen = Set<String>()
        return ids.filter { seen.insert($0).inserted }
    }

    /// Pure parameter resolver for `generate(...)` so per-track locks/seed preservation is testable.
    nonisolated static func resolveParams(
        given: LightGenParams?,
        defaults: LightGenParams,
        stored st: LightStoredVariation?,
        todoCount: Int,
        newVariation: Bool,
        preserveTrackVariation: Bool,
        recent: [[String]],
        recentSchemes: [[String]],
        recentMotifs: [String]
    ) -> LightGenParams {
        var pj = given ?? st?.params ?? defaults
        var keep = false
        if let st {
            let useTrackVariation = given == nil || todoCount > 1 || preserveTrackVariation
            if useTrackVariation { pj.locks = st.params.locks }   // each track's own locks
            keep = !newVariation || pj.locks.seed
            if useTrackVariation { pj.seed = keep ? st.seed : LightStoredVariation.roll() }
            else if !keep { pj.seed = LightStoredVariation.roll() }   // one track: the sheet's (typed) number
        } else {
            pj.locks.motif = nil; pj.locks.schemes = []   // a lock belongs to the show it came from
            if newVariation { pj.seed = LightStoredVariation.roll() }
        }
        if keep, let st {
            // the set memory it was made with: a locked / tweaked track isn't reshuffled by its neighbours
            pj.ideas.recent = st.params.ideas.recent
            pj.ideas.recent_schemes = st.params.ideas.recent_schemes
            pj.ideas.recent_motifs = st.params.ideas.recent_motifs
        } else {
            if pj.ideas.isAuto { pj.ideas.recent = recent.suffix(3).flatMap { $0 } }
            pj.ideas.recent_schemes = recentSchemes.suffix(3).flatMap { $0 }
            pj.ideas.recent_motifs = Array(recentMotifs.suffix(3))
        }
        return pj
    }

    /// Shows edited by hand: with several tracks they are left as they are, and the message says so. For one track the
    /// new show replaces it (it was asked for by name); the edited one is kept in its menu's Earlier Versions.
    func generate(_ ids: [String], params given: LightGenParams? = nil, newVariation: Bool = false, preserveTrackVariation: Bool = false) {
        guard let app else { return }
        let idle = Self.uniqueIDs(ids).filter { jobs[$0] == nil }
        guard !idle.isEmpty else { return }
        var previous: [String: Data] = [:]
        for id in idle { previous[id] = LightShowFiles.data(id) }
        let todo = idle.count > 1 ? idle.filter { !(previous[$0].map(LightShowFiles.isEdited) ?? false) } : idle
        let kept = idle.count - todo.count
        guard !todo.isEmpty else {
            app.toasts.show(L("light.gen.allEdited", en: "You edited all {n} of these shows by hand, so they stay as they are. To replace one, regenerate it by itself.", ["n": kept]))
            return
        }
        dismissGenerateDone()
        for id in todo { jobs[id] = LightJobUI(progress: 0, label: L("light.job.queued", en: "Queued")) }
        activeGenerateID = todo.first
        generateProgress = (0, todo.count)
        let run = LightGenRun()
        let worker: Engine
        do { worker = try acquireWorker() } catch {
            for id in todo { jobs[id] = nil }
            activeGenerateID = nil
            generateProgress = nil
            app.toasts.error(L("light.err.worker", en: "Couldn't start the show generator: {e}", ["e": error.localizedDescription]))
            return
        }
        generateRuns.append(run)
        run.task = Task { [weak self] in
            guard let self else { return }
            defer { self.generateRuns.removeAll { $0 === run } }
            var ok = 0
            var finished: [String: Data?] = [:]   // each new show's digest, for its undo
            var lastError: String?
            var recent: [[String]] = []   // [ideas] the previous tracks' signature ideas: a set gets different ones
            var recentSchemes: [[String]] = []   // [schemes] … and their schemes
            var recentMotifs: [String] = []   // [motif] … and their motifs
            var unheard: [String] = []   // [songform2] made without the section model, which would listen with stems
            let batch = todo.count > Self.sectionsSeparateMax
            for (k, id) in todo.enumerated() {
                if run.stopped { self.jobs[id] = nil; continue }
                self.activeGenerateID = id
                self.jobs[id] = LightJobUI(progress: 0.02, label: L("light.job.analyse", en: "Analyzing…"))
                do {
                    let info = try await app.api.performTrack(id)
                    guard info.exists else { throw LightError.missing(info.path) }
                    let dur = app.library.track(id: id).map { Double($0.dur) }
                    // [seeds] tweak keeps the variation; New variation rolls it (locked tracks keep theirs)
                    let st = previous[id].flatMap(LightStoredVariation.read)
                    let pj = Self.resolveParams(
                        given: given,
                        defaults: self.params,
                        stored: st,
                        todoCount: todo.count,
                        newVariation: newVariation,
                        preserveTrackVariation: preserveTrackVariation,
                        recent: recent,
                        recentSchemes: recentSchemes,
                        recentMotifs: recentMotifs
                    )
                    // [accents] the track's accent markers, from the analysis layer to the generator
                    let core = app.core.core
                    let wl = worker.lighting
                    await Task.detached(priority: .userInitiated) { LightAccentBridge.sync(id: id, core: core, lighting: wl) }.value
                    // [dropsync] the deck grid and the drops to anchor on (Realign, or the reference it was anchored on)
                    let anchors = LightSyncModel.shared.takeAnchors(id)
                    await Task.detached(priority: .userInitiated) { LightSyncBridge.sync(id: id, core: core, lighting: wl, anchors: anchors) }.value
                    let started = Date()
                    // [fuse] a batch never separates stems for the section model (prepared stems only): `"bulk": true`
                    let made = LightGenParams.limited(pj.json, perSecond: LightFlashLimit.shared.perSecond)
                    let style = batch ? LightGenParams.bulk(made) : made
                    let job = try await worker.lighting.generateJob(trackId: id, path: info.path, bpm: info.bpm, beatOffset: nil,
                                                                    duration: dur, style: style) { pr, stage in
                        Task { @MainActor in
                            let m = LightModel.shared
                            if m.jobs[id] != nil { m.jobs[id] = LightJobUI(progress: Double(max(0.02, pr)), label: LightJobUI.label(stage: stage)) }
                        }
                    }
                    if batch, job.model_pending == true { unheard.append(id) }
                    try await Self.adoptGenerated(id, since: started, replacing: previous[id], with: worker.lighting)
                    let now = await Task.detached(priority: .userInitiated) { LightShowFiles.digest(LightShowFiles.data(id)) }.value
                    finished.updateValue(now, forKey: id)
                    if let r = LightIdeasReport.load(id) { recent.append(r.picked.filter(\.signature).map(\.id)) }
                    recentSchemes.append(LightIdeasReport.schemes(id))
                    if let m = LightMotif.id(id) { recentMotifs.append(m) }
                    ok += 1
                } catch {
                    if !run.stopped { lastError = (error as? LightError)?.message ?? error.localizedDescription }
                }
                self.jobs[id] = nil
                self.generateProgress = (k + 1, todo.count)
                self.updateShow(id)
            }
            self.activeGenerateID = nil
            self.generateProgress = nil
            let listen = run.stopped ? [] : unheard
            self.finishGenerate(todo: todo, ok: ok, error: lastError, previous: previous, made: finished, listening: listen.count, kept: kept, stopped: run.stopped,
                                far: await LightSyncModel.shared.stillOff(todo).count)
            if !listen.isEmpty { await self.listenPass(listen, worker: worker, run: run) }
            self.releaseWorker()
        }
    }

    /// [songform2] The second pass of a batch (see `sectionsSeparateMax`): the section model listens (the job
    /// separates the stems in memory) and the show is made again with its own stored variation. Two tracks at a
    /// time: one's stems are separated (GPU) while the model listens to the other (CPU), about 6 s a track
    /// instead of 10. A show the user changed or removed since the first pass is left alone; Stop keeps every
    /// show as it is; no new track starts while a deck plays.
    static let listenWide = 2

    private func listenPass(_ ids: [String], worker: Engine, run: LightGenRun) async {
        guard let app else { return }
        let made = Dictionary(uniqueKeysWithValues: ids.map { ($0, Self.showStamp($0)) })
        listenProgress = LightListenProgress(done: 0, total: ids.count)
        var failed = 0
        var note: String?
        var gaveUp = false
        var clock = Date()   // running time only: the wait while a deck plays is not counted
        await withTaskGroup(of: LightListenResult.self) { group in
            var queue = ids.makeIterator()
            var running = 0
            while true {
                while running < Self.listenWide, !run.stopped, !gaveUp {
                    // never mid-mix: the separation is seconds of GPU a track
                    if PerformBackgroundHold.shared.held {
                        if running > 0 { break }   // let the one in flight finish, then wait here
                        listenProgress?.spent += Date().timeIntervalSince(clock)
                        listenProgress?.held = true
                        while PerformBackgroundHold.shared.held, !run.stopped { try? await Task.sleep(for: .seconds(1)) }
                        listenProgress?.held = false
                        clock = Date()
                        continue
                    }
                    guard let id = queue.next() else { break }
                    let was = made[id] ?? nil
                    group.addTask { await self.listenOne(id, madeAt: was, worker: worker, app: app) }
                    running += 1
                }
                guard running > 0, let r = await group.next() else { break }
                running -= 1
                listenProgress?.done += 1
                listenProgress?.spent += Date().timeIntervalSince(clock)
                clock = Date()
                switch r {
                case .listened(let changed): if changed { listenProgress?.changed += 1 }
                case .skipped: break
                case .failed(let why):
                    failed += 1
                    note = why ?? note
                    // the model cannot listen at all (no separator weights, no GPU): say so instead of grinding on
                    if failed >= 3, failed == listenProgress?.done { gaveUp = true }
                }
            }
        }
        guard let pr = listenProgress else { return }
        listenProgress = nil
        if gaveUp {
            app.toasts.error(L("light.listen.failed", en: "The section model couldn't listen: {e}. The shows stay as they are.", ["e": note ?? "?"]))
        } else if run.stopped, pr.done < pr.total {
            app.toasts.show(L("light.listen.stopped", en: "Section model stopped after {d} of {n} tracks ({c} shows changed). The other shows stay as they are.", ["d": pr.done, "n": pr.total, "c": pr.changed]))
        } else {
            app.toasts.show(L("light.listen.done", en: "Section model listened to {n} tracks: {c} shows got new sections", ["n": pr.total - failed, "c": pr.changed]))
        }
    }

    nonisolated static func showStamp(_ id: String) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: showsDir.appendingPathComponent("\(id).json").path))?[.modificationDate] as? Date
    }

    /// One track of the listening pass: its show again, with its own settings, seed, locks and set memory (only
    /// the sections may differ), by a job that may separate stems.
    private func listenOne(_ id: String, madeAt: Date?, worker: Engine, app: AppModel) async -> LightListenResult {
        let url = Self.showsDir.appendingPathComponent("\(id).json")
        // the user's since the first pass (edited, regenerated, removed): theirs
        guard let madeAt, Self.showStamp(id) == madeAt, jobs[id] == nil, let before = try? Data(contentsOf: url),
              let st = LightStoredVariation.read(before) else { return .skipped }
        jobs[id] = LightJobUI(progress: 0.02, label: LightJobUI.label(stage: "analyse"))
        defer { jobs[id] = nil; updateShow(id) }
        do {
            let info = try await app.api.performTrack(id)
            guard info.exists else { throw LightError.missing(info.path) }
            var pj = st.params
            pj.seed = st.seed
            let core = app.core.core
            let wl = worker.lighting
            await Task.detached(priority: .utility) { LightAccentBridge.sync(id: id, core: core, lighting: wl) }.value
            let anchors = LightSyncModel.shared.takeAnchors(id)
            await Task.detached(priority: .utility) { LightSyncBridge.sync(id: id, core: core, lighting: wl, anchors: anchors) }.value
            let started = Date()
            let job = try await worker.lighting.generateJob(trackId: id, path: info.path, bpm: info.bpm, beatOffset: nil,
                                                            duration: app.library.track(id: id).map { Double($0.dur) }, style: LightGenParams.limited(pj.json, perSecond: LightFlashLimit.shared.perSecond)) { p, stage in
                Task { @MainActor in
                    let m = LightModel.shared
                    if m.jobs[id] != nil { m.jobs[id] = LightJobUI(progress: Double(max(0.02, p)), label: LightJobUI.label(stage: stage)) }
                }
            }
            try await Self.adoptGenerated(id, since: started, replacing: before, with: wl)
            refined[id] = await Task.detached(priority: .utility) { (LightShowFiles.digest(before), LightShowFiles.digest(LightShowFiles.data(id))) }.value
            guard job.model_used == true else { return .failed(job.model_note) }
            SecfuseDeckLoad.loaded(id)   // the library's sections and auto cues follow (the frames are kept: no second listen)
            return .listened(changed: Self.sectionsDiffer(before, try? Data(contentsOf: url)))
        } catch {
            if Task.isCancelled { return .skipped }
            return .failed((error as? LightError)?.message ?? error.localizedDescription)
        }
    }

    /// Whether two show files have different section lists (kind and start).
    nonisolated static func sectionsDiffer(_ a: Data?, _ b: Data?) -> Bool {
        func list(_ d: Data?) -> [String] {
            guard let d, let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any], let secs = o["sections"] as? [[String: Any]] else { return [] }
            return secs.map { "\($0["kind"] as? String ?? "")@\(Int(((($0["start"] as? Double) ?? 0) * 100).rounded()))" }
        }
        return list(a) != list(b)
    }

    /// A show with timeline edits (builds…) keeps the edit and the engine puts a new generation aside as
    /// `<id>.generated.json`. Generating from here is an explicit ask, so the new show becomes active and the edited one
    /// is archived. Edited again while it was generating (`replacing` is the show it started from): the edit wins.
    nonisolated static func adoptGenerated(_ id: String, since: Date, replacing before: Data?, with l: Lighting) async throws {
        let gen = showsDir.appendingPathComponent("\(id).generated.json")
        guard let m = (try? FileManager.default.attributesOfItem(atPath: gen.path))?[.modificationDate] as? Date, m >= since.addingTimeInterval(-1) else { return }
        guard LightShowFiles.data(id) == before else {
            throw LightError.edited
        }
        try await Task.detached(priority: .userInitiated) { _ = try l.adoptGeneratedShow(trackId: id) }.value
    }

    private func finishGenerate(todo: [String], ok: Int, error: String?, previous: [String: Data], made: [String: Data?], listening: Int = 0, kept: Int = 0, stopped: Bool = false, far: Int = 0) {
        guard let app else { return }
        if ok == 0 {
            if stopped, error == nil {
                app.toasts.show(L("light.gen.stopped", en: "Stopped: no light show was changed"))
                return
            }
            let msg = L("light.gen.failed", en: "Light show not generated: {e}", ["e": error ?? "?"])
            setGenerateDone(LightGenDone(ok: 0, total: todo.count, trackID: todo.count == 1 ? todo.first : nil, message: msg, isError: true))
            app.toasts.error(msg)
            return
        }
        let title = todo.count == 1 ? (app.library.track(id: todo[0])?.title ?? "") : ""
        var msg = todo.count == 1
            ? L("light.gen.done1", en: "Light show ready: {t}", ["t": title])
            : listening > 0
            ? L("light.gen.doneListen", en: "{n} light shows ready. The section model now listens to {k} tracks ({t}) and refines their sections.",
                ["n": ok, "k": listening, "t": LightListenProgress.duration(Double(listening) * LightListenProgress.guess)])
            : L("light.gen.doneN", en: "{n} light shows ready", ["n": ok])
        if todo.count == 1, let was = previous[todo[0]], LightShowFiles.isEdited(was) { msg += ". " + Self.editedKeptText }
        if far > 0 { msg += ". " + LightSyncModel.tooFar(far) }
        if kept > 0 { msg += ". " + Self.leftAlone(kept) }
        setGenerateDone(LightGenDone(ok: ok, total: todo.count, trackID: todo.count == 1 ? todo.first : nil, message: msg, isError: false))
        // [seeds] ⌘Z (Edit › Undo) brings the replaced shows back, like the toast's Undo
        let undo = showsChanged(made, from: previous, name: L("light.undo.gen", en: "Generate Light Show"))
        if previous.isEmpty, kept == 0, app.router.screen != .lighting {
            app.toasts.show(msg, action: L("light.open", en: "Open")) { [weak self] in
                self?.selectedID = todo.first
                app.router.go(.lighting)
            }
        } else {
            app.toasts.show(msg, undo: undo)
        }
    }

    static var editedKeptText: String { L("light.gen.editedKept", en: "The one you edited is in its right-click menu, under Earlier Versions") }
    static func leftAlone(_ n: Int) -> String {
        n == 1 ? L("light.gen.left1", en: "1 show you edited by hand was left as it is") : L("light.gen.leftN", en: "{n} shows you edited by hand were left as they are", ["n": n])
    }

    /// Show files just changed: one ⌘Z step, and the message's own Undo (returned), which takes back these files and
    /// nothing else whatever was done since. Either way a show changed again in the meantime is left alone, and said so.
    func showsChanged(_ ids: [String], from before: [String: Data], name: String) -> @MainActor () -> Void {
        showsChanged(Dictionary(uniqueKeysWithValues: ids.map { ($0, LightShowFiles.digest(LightShowFiles.data($0))) }), from: before, name: name)
    }

    /// `after`: the digest of each show as the action left it (nil = no show).
    private func showsChanged(_ after: [String: Data?], from before: [String: Data], name: String) -> @MainActor () -> Void {
        guard let um = app?.lightUndo, !after.isEmpty else { return {} }
        return LightUndoStep.add(to: um, name: name) { [weak self] step in
            self?.putShows(before, replacing: after, name: name, redo: step == .command)
        }
    }

    private func putShows(_ want: [String: Data], replacing after: [String: Data?], name: String, redo: Bool) {
        var was: [String: Data] = [:]
        var mine: [String] = []
        for (id, left) in after {
            let now = LightShowFiles.data(id), d = LightShowFiles.digest(now)
            guard d == left || (refined[id].map { $0.from == left && $0.to == d } ?? false) else { continue }
            was[id] = now
            mine.append(id)
            LightShowFiles.write(id, want[id])
            updateShow(id)
        }
        if redo, !mine.isEmpty { _ = showsChanged(mine, from: was, name: name) }
        let left = after.count - mine.count
        if left > 0 {
            app?.toasts.show(after.count == 1
                ? L("light.undo.changed1", en: "Not undone: this show has changed since. Earlier Versions in its right-click menu has the old one.")
                : L("light.undo.changedN", en: "{n} shows have changed since and were left as they are", ["n": left]))
        }
    }
    /// The listening pass made a batch's show again: undoing the batch takes it back too (digests).
    @ObservationIgnored private var refined: [String: (from: Data?, to: Data?)] = [:]

    /// Stop every generation under way: the show being made now is dropped, those already made stay.
    func cancelGenerating() {
        for r in generateRuns { r.stop() }
    }

    /// Remove shows (undo puts them back).
    func remove(_ ids: [String]) {
        var previous: [String: Data] = [:]
        for id in ids where shows[id] != nil {
            previous[id] = LightShowFiles.data(id)
            LightShowFiles.archive(id)
            try? Lighting.removeShow(trackId: id)
            updateShow(id)
        }
        guard !previous.isEmpty else { return }
        let undo = showsChanged(Array(previous.keys), from: previous, name: L("light.undo.remove", en: "Remove Light Show"))
        app?.toasts.show(previous.count == 1 ? L("light.removed1", en: "Light show removed")
                                             : L("light.removedN", en: "{n} light shows removed", ["n": previous.count]),
                         undo: undo)
    }

    /// Bring an earlier version of a track's show back; the current one joins the earlier versions.
    func restoreVersion(_ id: String, _ v: LightShowFiles.Version) {
        guard jobs[id] == nil, let d = try? Data(contentsOf: v.url) else {
            app?.toasts.error(L("light.ver.err", en: "That version can't be read"))
            return
        }
        var before: [String: Data] = [:]
        before[id] = LightShowFiles.data(id)
        LightShowFiles.archive(id)
        LightShowFiles.write(id, d)
        updateShow(id)
        let undo = showsChanged([id], from: before, name: L("light.ver.undo", en: "Earlier Light Show"))
        app?.toasts.show(L("light.ver.done", en: "Light show from {d} is back", ["d": v.title]), undo: undo)
    }

    /// Open the Generate sheet for these tracks (on the Lighting screen).
    func askGenerate(_ ids: [String]) {
        guard let app else { return }
        if let id = ids.first { selectedID = id }
        prepareSheet(ids)
        sheetIDs = ids
        if app.router.screen != .lighting { app.router.go(.lighting) }
    }

    /// [seeds] Pre-fill the sheet from the first track's show: its settings and variation (tweak keeps it).
    /// [rows] Only the sheet's starting point: the defaults for new shows stay as they are.
    func prepareSheet(_ ids: [String]) {
        let st = ids.count == 1 ? ids.first.flatMap(LightStoredVariation.load) : nil
        var gen: String?
        if case .generated(let s) = shows[ids.first ?? ""] { gen = s }
        sheetStart = LightSettingsStore().sheetStart(stored: st, defaults: params, generatedStyle: gen)
    }

    /// [rows] The migration's toast, once (after the reset of the remembered settings).
    private func migrationToast() {
        guard !Self.isSnapshot, let app, LightSettingsMigration.takeToast() else { return }
        let what = LightSettingsMigration.summary().map { L("lmig.was", en: " (was: {w})", ["w": $0]) } ?? ""
        app.toasts.show(L("lmig.toast", en: "Light show settings for new shows are back to Club, every effect on Auto{w}. Saved shows are unchanged.", ["w": what]),
                        undo: { [weak self] in
                            LightSettingsMigration.undo()
                            self?.params = LightSettingsStore().load()
                        })
    }

    // MARK: SoundSwitch import

    /// Import every library track SoundSwitch has a script for (skips tracks that already have one imported unless
    /// `replace`). Read-only on SoundSwitch's files. Progress in `importProgress`.
    /// `replace`: one edited show is replaced too (archived first); among several, edited ones are left as they are.
    func importSoundSwitch(ids: [String]? = nil, replace: Bool = false) {
        guard importTask == nil, let app else { return }
        let asked = (ids ?? Array(ssAvailable)).filter { replace || shows[$0] == nil }
        let all = asked.count > 1 ? asked.filter { !LightShowFiles.isEdited(track: $0) } : asked
        let kept = asked.count - all.count
        let list = all.sorted { (app.library.track(id: $0)?.title ?? "") < (app.library.track(id: $1)?.title ?? "") }
        guard !list.isEmpty else {
            app.toasts.show(kept > 0 ? Self.leftAlone(kept) : L("light.ss.nothing", en: "Every SoundSwitch script is already imported."))
            return
        }
        let worker: Engine
        do {
            worker = try acquireWorker()
            if !worker.lighting.isEnabled { try worker.lighting.enable(venue: nil) }   // the venue maps fixture ids; output none
        } catch {
            releaseWorker()
            app.toasts.error(L("light.err.import", en: "SoundSwitch import didn't start: {e}", ["e": error.localizedDescription]))
            return
        }
        importProgress = (0, list.count, 0)
        importTask = Task { [weak self] in
            guard let self else { return }
            var failed = 0, done = 0
            var firstError: String?
            var previous: [String: Data] = [:]
            var imported: [String] = []
            for id in list {
                if Task.isCancelled { break }
                do {
                    let info = try await app.api.performTrack(id)
                    let lighting = worker.lighting
                    // Hand the importer SoundSwitch's own spelling of the path (Unicode form, title-only matches).
                    let path = self.ssEntryPath[id] ?? info.path
                    let before = LightShowFiles.data(id)
                    previous[id] = before
                    let started = Date()
                    try await Task.detached(priority: .userInitiated) {
                        try lighting.importSoundSwitchShow(trackId: id, path: path, bpm: info.bpm)
                    }.value
                    // An edited show keeps its place and the import waits beside it: this was asked for by name
                    try await Self.adoptGenerated(id, since: started, replacing: before, with: lighting)
                    imported.append(id)
                    self.updateShow(id)
                    self.importErrors[id] = nil
                } catch {
                    failed += 1
                    let why = (error as? LightError)?.message ?? error.localizedDescription
                    if firstError == nil { firstError = why }
                    self.importErrors[id] = why
                }
                done += 1
                self.importProgress = (done, list.count, failed)
            }
            worker.lighting.disable()
            self.importProgress = nil
            self.importTask = nil
            self.releaseWorker()
            let ok = done - failed
            let undo: (@MainActor () -> Void)? = imported.isEmpty ? nil : self.showsChanged(imported, from: previous, name: L("light.ss.undo", en: "Import SoundSwitch Shows"))
            var more = kept > 0 ? ". " + Self.leftAlone(kept) : ""
            if imported.count == 1, let was = previous[imported[0]], LightShowFiles.isEdited(was) { more += ". " + Self.editedKeptText }
            if failed > 0 {
                app.toasts.show(L("light.ss.doneErr", en: "Imported {ok} SoundSwitch shows; {f} couldn't be read ({e})",
                                  ["ok": ok, "f": failed, "e": firstError ?? ""]) + more, undo: undo)
            } else {
                app.toasts.show(L("light.ss.done", en: "Imported {ok} SoundSwitch shows", ["ok": ok]) + more, undo: undo)
            }
        }
    }

    func cancelImport() { importTask?.cancel() }

    // MARK: track menu

    /// Pure builder for one-click auto-generate lighting menu items on single or batch selections.
    static func quickGenerateMenuItems(
        ids: [String],
        shows: [String: LightShowState],
        jobs: [String: LightJobUI],
        generate: @escaping @MainActor ([String]) -> Void
    ) -> [TrackMenuItem] {
        let unique = uniqueIDs(ids)
        guard !unique.isEmpty else { return [] }
        if unique.contains(where: { jobs[$0] != nil }) {
            let pct = Int(((unique.compactMap { jobs[$0]?.progress }.first ?? 0) * 100).rounded())
            return [.action(L("light.menu.busy", en: "Generating light show… {p}%", ["p": pct]),
                            symbol: "light.beacon.max", enabled: false) {}]
        }
        if unique.count == 1 {
            return [.action(L("light.menu.autoGen1", en: "Auto-Generate Light Show"),
                            symbol: "light.beacon.max") { generate(unique) }]
        }
        let have = unique.filter { shows[$0] != nil }
        let missing = unique.filter { shows[$0] == nil }
        if have.isEmpty {
            return [.action(L("light.menu.autoGenN", en: "Auto-Generate {n} Light Shows", ["n": unique.count]),
                            symbol: "light.beacon.max") { generate(unique) }]
        }
        if missing.isEmpty {
            return [.action(L("light.menu.autoGenAllN", en: "Auto-Generate All {n} Light Shows", ["n": unique.count]),
                            symbol: "light.beacon.max") { generate(unique) }]
        }
        return [
            .action(L("light.menu.autoGenAllN", en: "Auto-Generate All {n} Light Shows", ["n": unique.count]),
                    symbol: "light.beacon.max") { generate(unique) },
            .action(missing.count == 1
                    ? L("light.menu.autoGenMissing1", en: "Auto-Generate 1 Missing Light Show")
                    : L("light.menu.autoGenMissingN", en: "Auto-Generate {n} Missing Light Shows", ["n": missing.count]),
                    symbol: "light.beacon.max") { generate(missing) },
        ]
    }

    /// Top-level quick auto-generate items using current default lighting parameters while keeping per-track locks and seed.
    func quickGenerateMenuItems(_ ids: [String]) -> [TrackMenuItem] {
        Self.quickGenerateMenuItems(ids: ids, shows: shows, jobs: jobs) { [weak self] target in
            guard let self else { return }
            self.generate(target, params: self.params, preserveTrackVariation: true)
        }
    }

    /// Items appended to the shared right-click track menu.
    func menuItems(_ ids: [String], includeQuickGenerate: Bool = true) -> [TrackMenuItem] {
        let unique = Self.uniqueIDs(ids)
        guard !unique.isEmpty else { return [] }
        let n = unique.count
        let have = unique.filter { shows[$0] != nil }
        let busy = unique.contains { jobs[$0] != nil }
        var items: [TrackMenuItem] = []
        if includeQuickGenerate {
            items += quickGenerateMenuItems(unique)
        }
        if !busy, unique.contains(where: { ssAvailable.contains($0) && shows[$0] != .soundswitch }) {
            items.append(.action(L("light.menu.ss", en: "Use SoundSwitch Script"),
                                 symbol: "square.and.arrow.down") { [weak self] in
                guard let self else { return }
                self.importSoundSwitch(ids: unique.filter { self.ssAvailable.contains($0) }, replace: true)
            })
        }
        let optsTitle: String
        if have.isEmpty {
            optsTitle = n == 1 ? L("light.menu.genOpts", en: "Generate Light Show with Options…")
                               : L("light.menu.genOptsN", en: "Generate {n} Light Shows with Options…", ["n": n])
        } else {
            optsTitle = n == 1 ? L("light.menu.regen", en: "Regenerate Light Show…")
                               : L("light.menu.regenN", en: "Regenerate {n} Light Shows with Options…", ["n": n])
        }
        items.append(.action(optsTitle, symbol: "slider.horizontal.3", enabled: !busy) { [weak self] in self?.askGenerate(unique) })
        if n == 1, !busy {
            let versions = LightShowFiles.versions(unique[0])
            if !versions.isEmpty {
                items.append(.submenu(L("light.menu.versions", en: "Earlier Versions"), symbol: "clock.arrow.circlepath", versions.map { v in
                    .action(v.title + " · " + v.what) { [weak self] in self?.restoreVersion(unique[0], v) }
                }))
            }
        }
        if !have.isEmpty {
            items.append(.action(have.count == 1 ? L("light.menu.newVar", en: "New Variation")
                                                 : L("light.menu.newVarN", en: "New Variations for {n}", ["n": have.count]),
                                 symbol: "dice", enabled: !busy) { [weak self] in self?.generate(have, newVariation: true) })
            items.append(.action(L("light.menu.show", en: "Show Light Show"), symbol: "eye", enabled: n == 1) { [weak self] in
                self?.selectedID = unique[0]
                self?.app?.router.go(.lighting)
            })
            items.append(.action(have.count == 1 ? L("light.menu.remove", en: "Remove Light Show")
                                                 : L("light.menu.removeN", en: "Remove {n} Light Shows", ["n": have.count]),
                                 symbol: "trash") { [weak self] in self?.remove(have) })
        }
        return items
    }
}

enum LightError: Error {
    case missing(String)
    /// The show was edited by hand while a new one was being made.
    case edited
    @MainActor var message: String {
        switch self {
        case .edited: L("light.err.edited", en: "you edited this show while the new one was being made, so yours stays")
        case .missing(let p): L("light.err.missing", en: "The file isn't there: {p}", ["p": p])
        }
    }
}
