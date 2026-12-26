import AppKit
import SummitUI
import SwiftUI

// [mixfocus] Less on screen while mixing: (1) the controls a controller already has under the hands fold into one
// read-only line per deck, and (2) Mix focus hides the app sidebar and keeps the track list to a few rows. Both give
// their room to the zoomed waveforms. One-off relayouts (PKScreenView follows with PKObservation): nothing per frame.

@MainActor @Observable final class PerformFocus {
    static let shared = PerformFocus()
    static let controlsKey = "perform.focus.controls", mixKey = "perform.focus.mix", sidebarWasKey = "perform.focus.sidebarWas"
    static let lanesKey = "perform.focus.lanes"

    /// "Hide controls my controller has".
    enum Hide: Int, CaseIterable, Sendable { case auto = 0, show = 1, hide = 2 }
    /// What a controller covers with its own knobs, keys and faders.
    enum Part: CaseIterable, Sendable { case mixer, tempo, transport, pads, loops, beatFX, slip, quantize, keylock }

    /// Chosen in Settings only. A change there drops what the top bar's key did.
    var hide: Hide { didSet { if hide != oldValue { FastPrefs.store.set(hide.rawValue, forKey: Self.controlsKey); keyOverride = nil; lost = false } } }
    private(set) var mix: Bool { didSet { if mix != oldValue { ShellPrefs.focusChanged() } } }
    /// The top bar's key / ⌥⌘C: what shows now, over the setting. In memory: gone when the setting changes and at the
    /// next launch. A controller coming keeps it; one going only drops a "hidden".
    private(set) var keyOverride: Bool?
    /// The controller went away while the audio ran (a cable out): its faders, EQ, crossfader and tempo have to be on
    /// screen now, whatever the setting says, until it is back or the user hides them.
    private(set) var lost = false
    @ObservationIgnored private var lastConnected: Bool?
    /// The big scrolling waveforms across the top ("Scrolling waveforms"). Off: each deck's whole-track waveform is
    /// the only one and is drawn taller; the room goes to the track list, and nothing is drawn for the lanes.
    var lanes: Bool { didSet { if lanes != oldValue { FastPrefs.store.set(lanes, forKey: Self.lanesKey) } } }
    var lanesOverride: Bool?
    var lanesOn: Bool { lanesOverride ?? lanes }
    func toggleLanes() { if lanesOverride != nil { lanesOverride = !lanesOn } else { lanes.toggle() } }
    /// Never touched: scrolling beatgrid lanes ON by default (4-channel Rekordbox Classic view).
    static let lanesUntouched = true
    /// Full-height track browser toggle (Space on Perform, just like rekordbox; session-only).
    private(set) var browse = false
    var browseOverride: Bool?
    var browseOn: Bool { browseOverride ?? browse }
    func setBrowse(_ on: Bool) {
        if browseOverride != nil { browseOverride = on; return }
        if browse != on { browse = on }
    }
    func toggleBrowse() { setBrowse(!browseOn) }
    /// Snapshots and tests: in memory only, never written.
    var hideOverride: Bool?
    var mixOverride: Bool? { didSet { if mixOverride != oldValue { ShellPrefs.focusChanged() } } }

    /// Never touched: External Hardware (`EXT MIXER`) mode in the app (software mixer and tempo sliders folded away
    /// until switched to `INT MIXER` for Mac-only prep/testing). Bare test processes keep `.show` so existing mixer
    /// and fader suites find every control on screen.
    static let untouched: Hide = Bundle.main.bundleURL.pathExtension == "app" ? .hide : .show

    private init() {
        hide = Hide(rawValue: FastPrefs.read(Self.controlsKey) ?? Self.untouched.rawValue) ?? Self.untouched
        mix = FastPrefs.read(Self.mixKey) ?? false
        lanes = FastPrefs.read(Self.lanesKey) ?? Self.lanesUntouched
        // Release 38's live builds wrote the sidebar's own flag for Mix focus: put the user's back, once.
        if let was = FastPrefs.store.object(forKey: Self.sidebarWasKey) as? Bool {
            if mix, ShellPrefs.collapsed != was { ShellPrefs.collapsed = was }
            FastPrefs.store.removeObject(forKey: Self.sidebarWasKey)
        }
    }
    /// Tests (FastPrefs.reset): as stored.
    func reload() {
        hide = Hide(rawValue: FastPrefs.read(Self.controlsKey) ?? Self.untouched.rawValue) ?? Self.untouched
        mix = FastPrefs.read(Self.mixKey) ?? false
        lanes = FastPrefs.read(Self.lanesKey) ?? Self.lanesUntouched
        hideOverride = nil; mixOverride = nil; keyOverride = nil; lost = false; lastConnected = nil; lanesOverride = nil; browse = false; browseOverride = nil
    }

    // MARK: the rule

    static func hidden(_ h: Hide, connected: Bool) -> Bool {
        switch h {
        case .auto: return connected
        case .show: return false
        case .hide: return true
        }
    }
    /// What `unit` has on its own surface; nil (no unit known): what every DJ controller has.
    static func covered(by unit: CtlLayout?) -> Set<Part> {
        var out: Set<Part> = [.mixer, .tempo, .transport, .pads, .loops]
        guard let unit else { return out.union([.beatFX]) }
        if !unit.fxNames.isEmpty { out.insert(.beatFX) }
        if !unit.missing.contains(.slip) { out.insert(.slip) }
        if !unit.missing.contains(.quantize) { out.insert(.quantize) }
        if !unit.missing.contains(.keylock) { out.insert(.keylock) }
        return out
    }

    /// A controller is really plugged in (or the XDJ-AZ is live). A pretended one (`CtlView.pretend`: tests, pictures of
    /// a controller's view) doesn't fold anything by itself.
    var connected: Bool { let m = PerformModel.shared; return m.midi.connected || m.az?.live == true }
    /// The unit whose surface decides what folds away: the one plugged in, else the controller view's.
    var unit: CtlLayout? { CtlView.shared.connected ?? CtlView.shared.now }
    /// What shows with the key untouched: the setting, but never hidden while a controller is lost.
    var ruleHidden: Bool { !lost && Self.hidden(hide, connected: connected) }
    var controlsHidden: Bool { hideOverride ?? keyOverride ?? ruleHidden }
    /// A controller came or went (called by the screen whenever it follows a change). Gone: the controls show at once.
    /// Back: the setting's rule again, or what the user chose with the key meanwhile. `audio` off: nothing to lose.
    func note(connected c: Bool, audio: Bool = true) {
        guard audio else { lastConnected = nil; if lost { lost = false }; return }
        if lastConnected == true, !c {
            lost = true
            if keyOverride == true { keyOverride = nil }
        } else if c, lost { lost = false }
        lastConnected = c
    }
    var covered: Set<Part> { Self.covered(by: unit) }
    var mixOn: Bool { mixOverride ?? mix }

    // MARK: actions

    /// The top bar's key and ⌥⌘C: they come back (or go) now. The setting is not touched.
    func toggleControls() {
        if hideOverride != nil { hideOverride = !controlsHidden; return }
        let want = !controlsHidden
        keyOverride = want == ruleHidden ? nil : want
    }
    /// ⌥⌘F. The sidebar's own state is not touched: the shell hides it on Perform while this is on (`ShellPrefs`).
    func setMix(_ on: Bool) {
        if mixOverride != nil { mixOverride = on; return }
        guard on != mix else { return }
        mix = on
        FastPrefs.store.set(on, forKey: Self.mixKey)
    }
    func toggleMix() { setMix(!mixOn) }

    // MARK: sizes

    /// The track list in Mix focus: its header, the column titles, five rows and the footer.
    static let listHeight: CGFloat = 38 + 26 + 5 * 28 + 28
    /// A deck's row in External Hardware (`EXT MIXER`) mode: header + BPM/remaining/signal · overview · compact transport + 8 hot cues + state.
    static func deckRowHeight(four: Bool, compact: Bool) -> CGFloat { four ? 124 : compact ? 140 : 158 }
    static let stateLineHeight: CGFloat = 16
}

@MainActor enum FocusS {
    static var controls: String { L("perform.focus.controls", en: "Controls") }
    static var extMixer: String { L("perform.focus.extMixer", en: "Ext Mixer") }
    static var intMixer: String { L("perform.focus.intMixer", en: "Int Mixer") }
    static func controlsHelp(hidden: Bool) -> String {
        hidden ? L("perform.focus.controls.show2", en: "External Mixer view (no software mixer or tempo faders). Click or press ⌥⌘C to switch to Internal Mixer for Mac-only testing.")
               : L("perform.focus.controls.hide2", en: "Internal Mixer view (software mixer, tempo faders and full FX shown for Mac-only testing). Click or press ⌥⌘C to switch to External Mixer view.")
    }
    static var browse: String { L("perform.focus.browse", en: "Browse") }
    static func browseHelp(on: Bool) -> String {
        on ? L("perform.focus.browse.off", en: "Return to the 4-deck performance view (Space or Esc)")
           : L("perform.focus.browse.on", en: "Expand the track browser to full height for hunting requests (Space)")
    }
    static var mix: String { L("perform.focus.mix", en: "Focus") }
    static func mixHelp(on: Bool) -> String {
        on ? L("perform.focus.mix.off", en: "Leave Mix focus: the sidebar and the full track list come back (⌥⌘F)")
           : L("perform.focus.mix.on", en: "Mix focus: hide the sidebar here on Perform (⌥⌘F). With the scrolling waveforms shown it also keeps the track list to five rows and gives them the rest. Show sidebar at the top left still opens it.")
    }
    static var menuControls: String { L("perform.focus.menu.controls", en: "Show or Hide Deck Controls") }
    static var menuMix: String { L("perform.focus.menu.mix", en: "Mix Focus") }
    static var section: String { L("perform.focus.section", en: "Perform screen") }
    static var sectionHelp: String { L("perform.focus.section.h", en: "How much Perform shows while you mix. Nothing here changes the sound.") }
    static var hideTitle: String { L("perform.focus.hide", en: "Hide controls my controller has") }
    static var hideHelp: String { L("perform.focus.hide.h", en: "EQ, faders, tempo, CUE / PLAY, pads, loops and effect controls fold into one line of state per deck, and the waveforms get the room. This is the only place that decides it. The Controls key in Perform's top bar (⌥⌘C) only shows or hides them for now; changing this, or the next launch, goes back to what is chosen here. If your controller drops out while the audio is on, they always come up at once and stay until it is back.") }
    static func hideOption(_ h: PerformFocus.Hide) -> String {
        switch h {
        case .show: return L("perform.focus.hide.never", en: "Always show")
        case .auto: return L("perform.focus.hide.auto", en: "Hide when a controller is connected")
        case .hide: return L("perform.focus.hide.always", en: "Always hide")
        }
    }
    static var mixTitle: String { L("perform.focus.mixToggle", en: "Mix focus (on Perform: hide the sidebar; with scrolling waveforms shown, five rows of tracks and bigger waveforms)") }
    static var lanes: String { L("perform.focus.lanes", en: "Waves") }
    static func lanesHelp(on: Bool) -> String {
        on ? L("perform.focus.lanes.hide", en: "Hide the scrolling waveforms: the track list gets the room and each deck's whole-track waveform grows (⌥⌘L)")
           : L("perform.focus.lanes.show", en: "Show the scrolling waveforms with the beat grid (⌥⌘L)")
    }
    static var menuLanes: String { L("perform.focus.menu.lanes", en: "Scrolling Waveforms") }
    static var lanesTitle: String { L("perform.focus.lanesToggle", en: "Scrolling waveforms") }
    static var lanesSettingHelp: String { L("perform.focus.lanesToggle.h", en: "The big waveforms across the top of Perform that scroll past the playhead, with the beat grid. Off: the track list gets their room, each deck's whole-track waveform is drawn taller, and nothing is drawn for them. The Waves key in Perform's top bar (⌥⌘L) switches it too.") }
    static var viewSettingsTitle: String { L("perform.viewSettings.title", en: "View settings") }
    static var viewSettingsHelp: String { L("perform.viewSettings.help", en: "View settings (waveforms & mixer mode)") }
    static var viewSettingsLanes: String { L("perform.viewSettings.lanes", en: "Scrolling Waveforms") }
    static var viewSettingsLanesSub: String { L("perform.viewSettings.lanes.sub", en: "Show beat-grid waveforms across top (⌥⌘L)") }
    static var viewSettingsIntMixer: String { L("perform.viewSettings.intMixer", en: "Internal Mixer") }
    static var viewSettingsIntMixerSub: String { L("perform.viewSettings.intMixer.sub", en: "Show software mixer & tempo sliders for Mac prep (⌥⌘C)") }
    // the state line
    static var sync: String { L("perform.focus.sync", en: "SYNC") }
    static var keyLock: String { L("perform.focus.keylock", en: "KEY LOCK") }
    static func loop(_ b: Double) -> String { L("perform.focus.loop", en: "LOOP {n}", ["n": PerformFocusText.beats(b)]) }
    static func cut(_ band: String) -> String { L("perform.focus.cut", en: "{b} CUT", ["b": band]) }
    static var low: String { L("perform.focus.low", en: "LOW") }
    static var mid: String { L("perform.focus.midBand", en: "MID") }
    static var high: String { L("perform.focus.high", en: "HI") }
    static var lowPass: String { L("perform.focus.lp", en: "FILTER LOW-PASS") }
    static var highPass: String { L("perform.focus.hp", en: "FILTER HIGH-PASS") }
    static var phones: String { L("perform.focus.phones", en: "PHONES") }
    static var lineHelp: String { L("perform.focus.line.h", en: "What this deck is doing. Lit: on. The outlined ones your controller has no key for: click them here.") }
}

enum PerformFocusText {
    static func beats(_ b: Double) -> String {
        guard b > 0 else { return "<1" }   // (a loop set by hand, shorter than half a beat)
        if b >= 1 { return b == b.rounded() ? String(Int(b)) : String(b) }
        let d = (1 / b).rounded()
        return d > 0 ? "1/\(Int(d))" : String(b)
    }
}

/// [mixfocus] A folded deck's state: one line of words, lit when on. Read-only except what the controller has no key for.
@MainActor final class PKDeckStateLine: PKView {
    struct Item: Equatable { var text: String; var on: Bool; var color: NSColor; var part: PerformFocus.Part?; var click = false }
    let d: Int
    let model: PerformModel
    private(set) var items: [Item] = []
    private var rects: [(CGRect, PerformFocus.Part)] = []
    private var obs: PKObservation?

    init(d: Int, model: PerformModel) {
        self.d = d; self.model = model
        super.init(frame: .zero)
        keepsContents = true
        toolTip = FocusS.lineHelp
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        uiAnchor("perf.stateLine.\(d)", fit: false)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Follows the deck only while it shows.
    var live = false {
        didSet {
            guard live != oldValue else { return }
            obs?.cancel(); obs = nil
            if live { obs = PKObservation { [weak self] in self?.refresh() } }
        }
    }

    /// The words for a deck's state (tests read this).
    static func items(deck: PerformDeckUI, masterShown: Bool, eq: (low: Double, mid: Double, high: Double), filter: Double, filterOn: Bool,
                      covered: Set<PerformFocus.Part>) -> [Item] {
        var out: [Item] = [
            Item(text: FocusS.sync, on: deck.synced, color: PKColor.green),
            Item(text: PerfS.masterTitle, on: masterShown, color: PKColor.green),
            Item(text: FocusS.keyLock, on: deck.keylock, color: PKColor.cyan, part: .keylock, click: !covered.contains(.keylock)),
            Item(text: PerfS.slipTitle, on: deck.slip, color: PKColor.cyan, part: .slip, click: !covered.contains(.slip)),
            Item(text: PerfS.quantizeTitle, on: deck.quantize, color: PKColor.cyan, part: .quantize, click: !covered.contains(.quantize)),
            Item(text: FocusS.phones, on: deck.pfl, color: PKColor.cyan),
        ]
        if let b = deck.loopBeats { out.append(Item(text: FocusS.loop(b), on: true, color: PKColor.green)) }
        for (v, name) in [(eq.low, FocusS.low), (eq.mid, FocusS.mid), (eq.high, FocusS.high)] where v < 0.04 {
            out.append(Item(text: FocusS.cut(name), on: true, color: PKColor.danger))
        }
        if filterOn, abs(filter - 0.5) > 0.02 { out.append(Item(text: filter < 0.5 ? FocusS.lowPass : FocusS.highPass, on: true, color: PKColor.violet)) }
        return out
    }

    var omitTransport = false { didSet { if omitTransport != oldValue { refresh() } } }
    private func refresh() {
        let m = model, deck = m.decks[d], k = m.decks.knobs(d)
        let masterShown = deck.master && deck.loaded && (0..<PerformModel.maxDecks).contains { $0 != d && m.decks[$0].loaded }
        var n = Self.items(deck: deck, masterShown: masterShown, eq: (k.eqLow, k.eqMid, k.eqHigh), filter: k.filter, filterOn: k.filterOn,
                           covered: PerformFocus.shared.covered)
        if omitTransport {
            // SYNC, MASTER, Q and KEY LOCK are already right beside this line in EXT MIXER mode: only show active secondary states.
            let dup: Set<String> = [FocusS.sync, PerfS.masterTitle, PerfS.quantizeTitle, FocusS.keyLock]
            n = n.filter { !dup.contains($0.text) && ($0.on || $0.click) }
        }
        if n != items {
            items = n
            setAccessibilityValue(n.filter(\.on).map(\.text).joined(separator: ", "))
            needsDisplay = true
        }
    }

    private static let font = PKFont.label(9.5)
    override func draw(_ r: NSRect) {
        rects = []
        var x: CGFloat = 0
        let mid = bounds.midY
        for i in items {
            let w = PKFont.width(i.text, Self.font, kern: 1)
            if x + w > bounds.width { break }
            let box = CGRect(x: x - 4, y: mid - 7, width: w + 8, height: 14)
            if i.click, let p = i.part {
                rects.append((box, p))
                let path = NSBezierPath(rect: box.insetBy(dx: 0.5, dy: 0.5))
                (i.on ? i.color.withAlphaComponent(0.7) : PKColor.faint.withAlphaComponent(0.5)).setStroke()
                path.lineWidth = 1; path.stroke()
            }
            PKDraw.text(i.text, Self.font, color: i.on ? i.color : PKColor.faint.withAlphaComponent(0.55), kern: 1, x: x, midY: mid)
            x += w + 14
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard let hit = rects.first(where: { $0.0.contains(p) })?.1 else { return }
        press(hit)
    }
    func press(_ part: PerformFocus.Part) {
        let deck = model.decks[d]
        switch part {
        case .keylock: model.setKeylock(d, !deck.keylock)
        case .slip: model.setSlip(d, !deck.slip)
        case .quantize: model.setQuantize(d, !deck.quantize)
        default: break
        }
    }
}

/// [mixfocus] The master's level (the mixer's own meter view, lying down) and its true peak / loudness line.
@MainActor final class PKMasterThin: PKView {
    let meter = PerformLevelMeterView(frame: .zero)
    let line: PKFidelityMaster
    var onResize: () -> Void = {}
    static let meterLength: CGFloat = 120

    init(model: PerformModel, state: PKScreenState) {
        line = PKFidelityMaster(state: state)
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        line.compact = true
        line.onResize = { [weak self] in self?.needsLayout = true; self?.onResize() }
        meter.model = model
        meter.toolTip = PerfS.masterMeterHelp
        addSubview(meter); addSubview(line)
        uiAnchor("perf.masterThin", fit: false)
    }
    required init?(coder: NSCoder) { fatalError() }

    var idealWidth: CGFloat { Self.meterLength + Tokens.s3 + line.fit.width }

    override func layout() {
        super.layout()
        let H = bounds.height, lw = min(line.fit.width, max(bounds.width - Self.meterLength - Tokens.s3, 0))
        // The meter is built upright (9 x length): turned a quarter so it fills from the left.
        let mid = CGPoint(x: Self.meterLength / 2, y: H / 2)
        if meter.frameCenterRotation != 0 { meter.frameCenterRotation = 0 }
        let r = CGRect(x: mid.x - 4.5, y: mid.y - Self.meterLength / 2, width: 9, height: Self.meterLength)
        meter.frame = r
        meter.frameCenterRotation = -90
        show(line, lw >= line.fit.width)   // whole or not at all
        place(line, CGRect(x: bounds.width - lw, y: ((H - line.fit.height) / 2).rounded(), width: lw, height: line.fit.height))
    }
}

/// Settings › Perform screen: its own rows (other agents add theirs beside these).
struct PerformFocusSection: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(FocusS.section)
            Text(FocusS.sectionHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            PerformFocusLanesRow()
            PerformFocusHideRow()
            PerformFocusMixRow()
            PerformSyncMatchesRow()
        }
    }
}

/// [sync] Settings › Perform: what SYNC matches (`AudioOutputModel.syncBeat`, which hands it to the engine).
struct PerformSyncMatchesRow: View {
    private var m: AudioOutputModel { AudioOutputModel.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: 12) {
                Text(AudioOutS.syncMatches).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { m.syncBeat }, set: { m.syncBeat = $0 }),
                          options: [(false, AudioOutS.syncTempo), (true, AudioOutS.syncTempoBeat)], compact: true)
                    .uiAnchor("settings.perform.syncMatches")
            }
            Text(AudioOutS.syncMatchesHelp(beat: m.syncBeat)).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                .uiAnchor("settings.perform.syncMatchesHelp")
        }
        .id("row.syncMatches")
    }
}

struct PerformFocusHideRow: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: 12) {
                Text(FocusS.hideTitle).font(Typo.body(12.5))
                Segmented(selection: Binding(get: { f.hide }, set: { f.hide = $0 }),
                          options: [PerformFocus.Hide.show, .auto, .hide].map { ($0, FocusS.hideOption($0)) }, compact: true)
                    .uiAnchor("settings.perform.hideControls")
            }
            Text(FocusS.hideHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .id("row.hideControls")
    }
}

struct PerformFocusMixRow: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        Toggle(FocusS.mixTitle, isOn: Binding(get: { f.mixOn }, set: { f.setMix($0) }))
            .toggleStyle(.switch).controlSize(.small).tint(Tokens.sign).font(Typo.body(12.5))
            .uiAnchor("settings.perform.mixFocus")
            .id("row.mixFocus")
    }
}

struct PerformFocusLanesRow: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Toggle(FocusS.lanesTitle, isOn: Binding(get: { f.lanesOn }, set: { if $0 != f.lanesOn { f.toggleLanes() } }))
                .toggleStyle(.switch).controlSize(.small).tint(Tokens.sign).font(Typo.body(12.5))
                .uiAnchor("settings.perform.lanes")
            Text(FocusS.lanesSettingHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
        }
        .id("row.lanes")
    }
}

/// Compact Perform header popover for toggling display options (scrolling waveforms & internal/external mixer).
struct PerformViewSettingsPopover: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(FocusS.viewSettingsTitle)
                .labelStyle(10, color: Tokens.muted, tracking: 1.4)
                .padding(.horizontal, Tokens.s3)
                .padding(.vertical, Tokens.s2)
            Rectangle().fill(Tokens.lineSoft).frame(height: 1)
            row(
                title: FocusS.viewSettingsLanes,
                subtitle: FocusS.viewSettingsLanesSub,
                anchor: "perform.viewSettings.lanes",
                isOn: Binding(get: { f.lanesOn }, set: { if $0 != f.lanesOn { f.toggleLanes() } })
            )
            Rectangle().fill(Tokens.lineSoft).frame(height: 1)
            row(
                title: FocusS.viewSettingsIntMixer,
                subtitle: FocusS.viewSettingsIntMixerSub,
                anchor: "perform.viewSettings.internalMixer",
                isOn: Binding(get: { !f.controlsHidden }, set: { if $0 != !f.controlsHidden { f.toggleControls() } })
            )
        }
        .background(Tokens.panel)
    }

    private func row(title: String, subtitle: String, anchor: String, isOn: Binding<Bool>) -> some View {
        HStack(alignment: .center, spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(Typo.body(12.5, .medium))
                    .foregroundStyle(Tokens.text)
                Text(subtitle)
                    .font(Typo.small)
                    .foregroundStyle(Tokens.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: Tokens.s2)
            Toggle("", isOn: isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(Tokens.sign)
                .accessibilityLabel(title)
                .uiAnchor(anchor)
        }
        .padding(.horizontal, Tokens.s3)
        .padding(.vertical, Tokens.s3)
    }
}
