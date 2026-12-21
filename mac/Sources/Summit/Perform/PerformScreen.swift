import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Perform: two decks (Metal waveforms), a mixer, the browser with Summit's playlists, and the DJControl MIX panel.
/// The engine runs in-process (PerformEngine); every moving thing is drawn from the display link (FrameDriver), so
/// SwiftUI only re-renders when something discrete changes.
struct PerformScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router
    @State private var model = PerformModel.shared
    @State private var browser = PerformBrowserState()
    /// [fixperf] The Controller panel: follows the controller (closed when none is connected, opens when one appears)
    /// until the user opens or closes it; that choice is remembered (PerformControllerPanelPref).
    @AppStorage(PerformControllerPanelPref.key) private var panelChoice = PerformControllerPanelPref.Choice.auto.rawValue
    /// [fixperf] Snapshot params (`ctl`, `noctl`, `fxopen`, `fxclosed`) override in memory only: never written to defaults.
    @State private var panelOverride: Bool?
    @State private var fxOverride: Bool?
    @AppStorage("perform.side") private var sideOpen = true
    @State private var zoomTarget = Array(repeating: false, count: PerformModel.maxDecks)

    private var controllerPresent: Bool { model.midi.connected || model.az?.live == true }
    private var panelOpen: Bool {
        panelOverride ?? PerformControllerPanelPref.isOpen(PerformControllerPanelPref.Choice(rawValue: panelChoice) ?? .auto, present: controllerPresent)
    }
    private func setPanel(_ open: Bool) {
        withAnimation(Tokens.smooth) {
            if panelOverride != nil { panelOverride = open } else { panelChoice = (open ? PerformControllerPanelPref.Choice.open : .closed).rawValue }
        }
    }

    var body: some View {
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        GeometryReader { g in
            let compact = g.size.height < 640 || g.size.width < 900
            let narrow = g.size.width < 1000
            VStack(spacing: 0) {
                header(narrow: narrow)
                Hairline()
                if let a = alert {
                    alertBar(a)
                    Hairline()
                }
                zoomStrip(laneHeight: Self.zoomLaneHeight(decks: model.deckCount, height: g.size.height, compact: compact))
                Hairline()
                // [decks] 2 decks: A | mixer | B. 4 decks: C | C/D channels | D under it, all compact.
                let four = model.deckCount == 4
                let tight = four && g.size.height < 860   // 4 decks in a short window: no feature row, so the browser keeps room
                ForEach(0..<(four ? 2 : 1), id: \.self) { pair in
                    if pair == 1 { Hairline() }
                    HStack(spacing: 0) {
                        PerformDeckPanel(d: 2 * pair, model: model, compact: compact || four, features: !tight).equatable()
                        Hairline(.vertical)
                        PerformMixerPanel(model: model, compact: compact || four, pair: pair).equatable()
                            .fixedSize(horizontal: !four, vertical: false)
                            .frame(width: four ? 250 : nil)   // both rows' channel strips line up
                        Hairline(.vertical)
                        PerformDeckPanel(d: 2 * pair + 1, model: model, compact: compact || four, features: !tight).equatable()
                    }
                    // [fourdeck] every deck keeps pads, loops and beat jump: 170 is the least that holds them
                    // [fixperf] 2 decks (full size): 290 holds every deck control (was 262: they spilled into the strip
                    // above). A fixed height, not fixedSize: measuring ideal heights cost frame rate while playing.
                    .frame(height: four ? (tight ? 170 : 184) : compact ? 178 : 290)   // the A/B mixer keeps its master section
                    .uiAnchor("perfrow.decks.\(pair)")
                }
                Hairline()
                PerformFXStrip(model: model, width: g.size.width, override: $fxOverride,
                               whyLine: !(model.deckCount == 4 && g.size.height < 860))   // [fixperf] short 4-deck: the why is the tooltip   // [fx] beat FX / stem FX / colour FX, collapsible
                Hairline()
                HStack(spacing: 0) {
                    if sideOpen && !(narrow && panelOpen) {
                        PerformSidebar(state: browser, model: model)
                            .frame(width: narrow ? 170 : 200)
                        Hairline(.vertical)
                    }
                    PerformBrowserPane(model: model, state: browser)
                        .frame(maxWidth: .infinity)
                    if panelOpen {
                        Hairline(.vertical)
                        PerformControllerPanel(model: model) { setPanel(false) }
                            .frame(width: narrow ? 230 : 270)
                    }
                }
                .frame(maxHeight: .infinity)
            }
        }
        .background(PerformActiveDisplayHost(model: model).frame(width: 1, height: 1), alignment: .topLeading)
        .background(Tokens.bg)
        // [perfui] appear() when shown, also when coming back from behind another screen (KeepAlive). A leaf reads
        // screenActive so this body doesn't depend on it.
        .background(ScreenActiveHook { on in if on { appear() } })
        // Space never starts the player here (AppDelegate), but a menu's Play or a media key could: the decks win.
        .onChange(of: player.isPlaying) { _, playing in if playing && model.audioOn { model.pausePlayer() } }
        .onChange(of: library.revision) { _, _ in model.genres = model.genres }
        // [fixperf] A controller appearing opens the panel (back to following the controller).
        .onChange(of: controllerPresent) { was, now in
            panelChoice = PerformControllerPanelPref.choiceAfterPresenceChange(PerformControllerPanelPref.Choice(rawValue: panelChoice) ?? .auto,
                                                                                was: was, now: now).rawValue
        }
    }

    // MARK: lifecycle

    private func appear() {
        model.attach(api: app.api, library: library, playlists: playlists, player: player, toasts: toasts, undo: app.undoManager)
        model.pausePlayer()
        let flags = Set(((router.route.param ?? "") + "," + (ProcessInfo.processInfo.environment["SUMMIT_PERFORM_DEMO"] ?? ""))
            .split(separator: ",").map { String($0).trimmingCharacters(in: .whitespaces) })
        let snap = PerformSnapshotFlags(flags)   // [fixperf] in memory only
        if let c = snap.controllerPanel { panelOverride = c }
        if let f = snap.fxOpen { fxOverride = f }
        if flags.contains("drag") { model.demoDrag = true }
        if flags.contains("decks4") { model.deckCount = 4 }   // [decks] snapshots
        if flags.contains("decks2") { model.deckCount = 2 }
        if !model.audioOffPref || flags.contains("demo") { model.startAudio() }
        if flags.contains("demo") && model.trackIDs.allSatisfy({ $0 == nil }) { demo(play: !flags.contains("paused")) }
        if flags.contains("regrid") { GridEditRefresh.snapshotDemo(model, core: app.core.core) { browser.setQuery($0) } }   // [cuesgrid] grid edit → deck + row
        if flags.contains("fx") {   // [fx] snapshots: units and colour FX set up
            Task { try? await Task.sleep(for: .milliseconds(900)); PerformFXModel.shared.showcase(stemsReady: PerformStemsModel.shared.deck[0].ready) }
        }
        if flags.contains("sel") {
            browser.selection = Set(library.tracks.prefix(12).dropFirst(3).prefix(3).map(\.id))
        }
    }

    /// Snapshots / perf runs: two tracks near the same tempo, loaded and playing.
    private func demo(play: Bool) {
        let ok = Set(["mp3", "aiff", "aif", "wav", "m4a", "flac"])
        let pool = library.tracks.filter { ($0.bpm ?? 0) >= 120 && ($0.bpm ?? 0) <= 130 && $0.key != nil && ok.contains($0.ext.lowercased()) && $0.dur > 150 }
        guard pool.count >= 2 else { return }
        let a = pool[pool.count / 3], b = pool[pool.count / 3 + 7 < pool.count ? pool.count / 3 + 7 : 1]
        model.load(a.id, deck: 0, announce: false)
        model.load(b.id, deck: 1, announce: false)
        if model.deckCount == 4, pool.count > 20 {   // [decks]
            model.load(pool[pool.count / 2].id, deck: 2, announce: false)
            model.load(pool[pool.count / 2 + 5].id, deck: 3, announce: false)
        }
        Task {
            for _ in 0..<200 {
                if model.decks[0].loaded && model.decks[1].loaded { break }
                try? await Task.sleep(for: .milliseconds(25))
            }
            try? await Task.sleep(for: .milliseconds(150))
            for d in 0..<model.deckCount {   // [fourdeck] cues on C/D too
                for (i, t) in [16.0, 48.0, 80.0, 112.0].enumerated() where model.decks[d].hotcues[i] == nil {
                    model.send(.hotcue(deck: d, index: i, action: .set, seconds: t + Double(d) * 8))
                }
                model.send(.seek(deck: d, seconds: 60 + Double(d) * 30))
            }
            model.setPitch(1, -0.12)
            if play {
                model.send(.play(deck: 0)); model.send(.play(deck: 1))
                try? await Task.sleep(for: .milliseconds(120))
                model.send(.loop(deck: 1, beats: 4))
                model.setPFL(1, true)
            }
            await PerformDeckShowcase.run(model)   // [deckstyle] snapshots of the control styles
        }
    }

    // MARK: header

    private func header(narrow: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            Text(PerfS.pageHint).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.tail)
                .help(PerfS.pageHintHelp)
            Spacer(minLength: Tokens.s2)
            RecHeaderControls(narrow: narrow) // [rec] Live mode · record · recordings · audio health
            Segmented(selection: Binding(get: { model.deckCount }, set: { model.setDeckCount($0) }),   // [decks]
                      options: [(2, "2"), (4, "4")], compact: true)
                .help(PerfS.decksHelp)
            engineStatus(narrow: narrow)
            Button { setPanel(!panelOpen) } label: {
                HStack(spacing: 6) {
                    PerformLED(on: model.midi.connected || model.az?.live == true)
                    if narrow { Image(systemName: "dial.medium") } else {
                        Text(model.az?.live == true ? PerfS.azTitle   // [xdjaz]
                             : model.midi.connected ? (model.midi.port ?? "DJControl") : PerfS.noController).lineLimit(1)
                    }
                }
            }
            .buttonStyle(FlatButtonStyle(.outline, active: panelOpen, compact: true))
            .help(PerfS.controllerButtonHelp)
            if !narrow || !panelOpen {
                if narrow {
                    IconButton("sidebar.left", size: 11, active: sideOpen, help: PerfS.sidebarHelp) {
                        withAnimation(Tokens.smooth) { sideOpen.toggle() }
                    }
                } else {
                    FlatButton(PerfS.showPlaylists, icon: "sidebar.left", kind: .ghost, active: sideOpen, compact: true) {
                        withAnimation(Tokens.smooth) { sideOpen.toggle() }
                    }
                    .help(PerfS.sidebarHelp)
                }
            }
            FlatButton(narrow ? "" : model.audioOn ? PerfS.stopAudio : PerfS.startAudio,
                       icon: model.audioOn ? "speaker.slash" : "speaker.wave.2",
                       kind: model.audioOn ? .outline : .primary, compact: true) {
                if model.audioOn { model.stopAudio() } else { model.startAudio() }
            }
            .help(model.audioOn ? PerfS.stopAudioHelp : PerfS.startAudioHelp)
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
    }

    private func engineStatus(narrow: Bool) -> some View {
        let o = model.output
        let dev = PerfS.deviceName(o.device) ?? PerfS.noSoundOutput
        // [audioout] What's live ("DDJ-FLX10 · master 1–2 · phones 3–4"); click: the Audio output picker.
        let live = AudioOutputLogic.status(device: o.device, masterPair: o.masterPair, phonesPair: o.phonesPair, fallback: o.fallback) ?? dev
        let text = model.audioOn ? live : PerfS.audioOffStatus
        return Button { AudioOutputMenu.show(AudioOutputModel.shared) } label: {
            HStack(spacing: 6) {
                let led = PerformOutputLED.state(audioOn: model.audioOn, device: o.device, error: o.error)   // [fixperf]
                PerformLED(on: led.on, busy: led.busy)
                if !narrow || !model.audioOn {
                    Text(text).font(Typo.body(11)).foregroundStyle(o.fallback != nil ? Tokens.danger : model.audioOn ? Tokens.muted : Tokens.faint)
                        .lineLimit(1)
                }
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.faint)
            }
        }
        .buttonStyle(.plain)
        .uiAnchor("perform.audioOutput")
        .accessibilityLabel(AudioOutS.title)
        .accessibilityValue(text)
        .help((o.fallback.map { $0 + "\n" } ?? "") + AudioOutS.help + "\n" + PerfS.outputHelp(dev, o.sampleRate, o.bufferFrames, o.load, o.loadMax))
    }

    // MARK: alert

    private var alert: (String, Bool)? {
        if let e = model.engineError { return (e, true) }
        if let e = model.output.error, model.dismissedEngineError != e { return (PerfS.noOutput(e), true) }
        if let e = model.userError { return (e, false) }
        return nil
    }

    private func alertBar(_ a: (String, Bool)) -> some View {
        HStack(spacing: Tokens.s2) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Tokens.danger)
            Text(a.0).font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(2)
            Spacer()
            IconButton("xmark", size: 10, help: PerfS.dismiss) {
                if model.userError == a.0 { model.userError = nil } else { model.dismissedEngineError = model.output.error }
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(minHeight: 32)
        .background(Tokens.danger.opacity(0.1))
        .accessibilityAddTraits(.isStaticText)
    }

    // MARK: zoomed waveforms

    /// [fixperf] Zoomed lanes give way first on short full-screen sizes so the browser keeps ≥ 6 rows (UIQA
    /// PerformLayoutTests): 2 decks 76 pt (52 below 900 pt), 4 decks 36 / 30 below 1000 / 18 below 860.
    static func zoomLaneHeight(decks: Int, height: CGFloat, compact: Bool) -> CGFloat {
        if decks == 4 { return height < 860 ? 18 : height < 1000 ? 30 : 36 }
        return compact ? 44 : height < 900 ? 52 : 76
    }

    private func zoomStrip(laneHeight: CGFloat) -> some View {
        VStack(spacing: 0) {
            ForEach(0..<model.deckCount, id: \.self) { d in
                if d > 0 { Hairline(color: Tokens.lineSoft) }
                HStack(spacing: 0) {
                    Text(performDeckLetter(d)).font(Typo.display(laneHeight < 24 ? 10 : 12)).foregroundStyle(performDeckColor(d))
                        .frame(width: 22)
                    PerformWaveLane(kind: .zoom, deck: d, model: model, help: PerfS.zoomHelp2)
                        .overlay { laneMessage(d).allowsHitTesting(false) }
                        .overlay(alignment: .topLeading) {
                            if zoomTarget[d] || (model.demoDrag && d == 0) {
                                Rectangle().strokeBorder(performDeckColor(d), lineWidth: 2).allowsHitTesting(false)
                            }
                        }
                        .onDrop(of: [TrackDrag.utType], isTargeted: Binding(get: { zoomTarget[d] }, set: { zoomTarget[d] = $0 })) { p in
                            TrackDrag.ids(from: p) { ids in if let id = ids.first { model.load(id, deck: d) } }
                        }
                }
                .frame(height: laneHeight)
            }
        }
        .overlay(alignment: .bottomTrailing) {
            // [fourdeck] Also ⌘= / ⌘− (and ⌘+), pinch and scroll on the lanes.
            // [perfui] Only while Perform shows: a kept-alive, hidden Perform must not take ⌘= / ⌘− / ⌥⌘V.
            WhenScreenActive {
            HStack(spacing: 0) {
                PerformAccentToggle()   // [accents] accent markers on the lanes, off by default
                IconButton("minus.magnifyingglass", size: 10, help: PerfS.zoomOutHelp) { PerformWaveZoom.zoom(by: 1.5) }
                    .keyboardShortcut("-", modifiers: .command)
                IconButton("plus.magnifyingglass", size: 10, help: PerfS.zoomInHelp) { PerformWaveZoom.zoom(by: 1 / 1.5) }
                    .keyboardShortcut("=", modifiers: .command)
                PerformVocalToggle(model: model)   // [vocals] vocal regions on the lanes (⌥⌘V), on by default
            }
            .background(Tokens.bg.opacity(0.85))
            .background {   // ⌘+ (⌘⇧=) as well
                Button("") { PerformWaveZoom.zoom(by: 1 / 1.5) }.keyboardShortcut("+", modifiers: .command)
                    .opacity(0).frame(width: 0, height: 0).accessibilityHidden(true)
            }
            }
        }
    }

    @ViewBuilder private func laneMessage(_ d: Int) -> some View {
        let deck = model.decks[d]
        let target = zoomTarget[d] || (model.demoDrag && d == 0)
        if target {
            Text(PerfS.dropToLoad(d)).font(Typo.label(11)).tracking(1.4).foregroundStyle(performDeckColor(d))
                .padding(.horizontal, 10).padding(.vertical, 4).background(Tokens.bg.opacity(0.85))
        } else if !model.audioOn {
            Text(PerfS.audioOffLane).font(Typo.body(12)).foregroundStyle(Tokens.muted)
        } else if let e = model.deckErrors[d], deck.status == .error {
            Text(PerfS.wouldntPlay(e)).font(Typo.body(12)).foregroundStyle(Tokens.danger)
        } else if model.loadingIDs[d] != nil || deck.status == .loading {
            HStack(spacing: 8) { ProgressView().controlSize(.small); Text(PerfS.loading).font(Typo.body(12)).foregroundStyle(Tokens.muted) }
        } else if deck.status == .empty {
            Text(PerfS.emptyDeckHint).font(Typo.body(12)).foregroundStyle(Tokens.muted)
        }
    }
}

/// [fixperf] Whether the Controller panel shows. `auto` (never touched): open while a controller is connected. The
/// user's open / close is remembered; a controller appearing goes back to `auto` (so it opens).
enum PerformControllerPanelPref {
    static let key = "perform.ctlPanel"   // replaces "perform.ctl" (default open; snapshots wrote it)
    enum Choice: Int { case auto = 0, open = 1, closed = 2 }

    static func isOpen(_ c: Choice, present: Bool) -> Bool {
        switch c {
        case .auto: return present
        case .open: return true
        case .closed: return false
        }
    }

    static func choiceAfterPresenceChange(_ c: Choice, was: Bool, now: Bool) -> Choice {
        now && !was ? .auto : c
    }
}

/// [fixperf] Perform's snapshot params that set view state. They live in memory for the snapshot only: a snapshot never
/// writes the user's defaults (the old `ctl` / `fxopen` wrote them and leaked into later snapshots and launches).
struct PerformSnapshotFlags: Equatable {
    var controllerPanel: Bool?
    var fxOpen: Bool?

    init(_ flags: Set<String>) {
        if flags.contains("ctl") { controllerPanel = true }
        if flags.contains("noctl") { controllerPanel = false }
        if flags.contains("fxopen") { fxOpen = true }
        if flags.contains("fxclosed") { fxOpen = false }
    }
}

/// [fixperf] The header's sound-output light: green only while audio runs on a real device; red on an error; off
/// (neutral) when audio is off or there is no device ("No sound output" next to a green light read as OK).
enum PerformOutputLED {
    @MainActor static func state(audioOn: Bool, device: String?, error: String?) -> (on: Bool, busy: Bool) {
        (audioOn && error == nil && PerfS.deviceName(device) != nil, error != nil)
    }
}
