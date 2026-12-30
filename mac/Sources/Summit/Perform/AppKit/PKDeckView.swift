import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] One Perform deck in AppKit (was PerformDeckPanel, SwiftUI): header (letter, art, title / artist, pairs
// badge, BPM, fidelity dot, key, light strip, grid editor, eject), overview waveform, time row, transport, feature row
// (slip / Q / master / grid / memory cues), hot cues, loops + beat jump, stems, and the tempo fader. Same look,
// gestures, tooltips, accessibility and UIQA anchors. Discrete state is read in `refresh()` under observation (once per
// change, coalesced); frame-rate values (times, BPM, tempo %, the fader, the waveform) are frame sinks. The layout is
// arithmetic on cached text widths in `layout()`: it runs on a size / deck-count / content change, never per frame.

@MainActor final class PKDeckView: PKView, ShellSlicedInsert {
    let d: Int
    let model: PerformModel
    let state: PKScreenState

    /// Set by the screen: 4-deck layout, compact (short window / 4 decks), the feature row shown.
    var four = false { didSet { if four != oldValue { modeChanged() } } }
    var compact = false { didSet { if compact != oldValue { modeChanged() } } }
    /// [r36] Six decks: no row of its own for the times.
    var dense = false { didSet { if dense != oldValue { needsLayout = true } } }
    var features = true { didSet { if features != oldValue { modeChanged() } } }
    /// [mixfocus] The controls a controller has are folded: title, overview, times and one line of state.
    var slim = false { didSet { if slim != oldValue { slimChanged() } } }
    let stateLine: PKDeckStateLine
    /// [mixfocus] No scrolling lanes: the whole-track waveform is the deck's only one, drawn twice as tall.
    var tallOverview = false { didSet { if tallOverview != oldValue { needsLayout = true } } }
    static func overviewHeight(four: Bool, compact: Bool, tall: Bool) -> CGFloat { (four ? 22 : compact ? 30 : 38) * (tall ? 2 : 1) }
    private var slimHid: [NSView] = []

    // header
    private let onAirBar = CALayer()
    private let letter: PKLabel
    private let onAirBadge = PKDeckStatusTag()
    private let art = PKArtView(size: 38)
    private let title = PKLabel("", font: PKFont.body(13, .semibold), color: PKColor.hi)
    private let subtitle = PKLabel("", font: PKFont.body(11.5), color: PKColor.muted)
    private let pair: PKPairBadge
    private let titleHit = PKTitleHit()
    private let bpm = PerformLiveLabel(font: PKFont.mono(17), align: .right)
    private let bpmHit = PKBPMHit()
    private let bpmSub = PKLabel("", font: PKFont.mono(9.5), color: PKColor.faint)
    private let fidelity: PKFidelityDot
    private let key = PKLabel("", font: PKFont.mono(13), color: PKColor.tube, align: .right)
    private let keySub = PKLabel("", font: PKFont.mono(9.5), color: PKColor.cyan, align: .right)
    private let keyHit = PKView()
    private let signalMeter: PKDeckSignalMeter
    private var light: PKLightStrip?
    private let gridIcon: PKIconButton
    private let eject: PKIconButton

    // overview + time
    private let overview: PerformWaveView
    private let elapsed = PerformLiveLabel(font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left)
    private let remaining = PerformLiveLabel(font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left)
    private let status = PKLabel("", font: PKFont.label(9.5), color: PKColor.cyan, kern: 1)
    private let rate = PerformLiveLabel(font: PKFont.mono(11), align: .right)
    /// [swperf] "BREAK · DROP in 8 bars" and the song's sections under the overview.
    let section = PerformLiveLabel(font: PKFont.label(11), align: .right)
    let countdown = PerformSectionCountdown()
    let ribbon = PKSectionRibbon()

    // transport
    private let cueKey = PKKey()
    private let playKey = PKKey()
    private let tRail = PKRail()
    private let syncKey = PKKey()
    private let tMaster = PKKey()
    private let tQKey = PKKey()
    private let tResetKey = PKKey()
    private let pflKey = PKKey()
    private let lockIcon = PKKey()
    private let lockWord = PKKey()
    private let tGrid = PKKey()
    private let overflow: PKIconButton
    private let rangePicker: PKRangePicker
    private let moreButton: PKIconButton

    // feature row
    private let fRail = PKRail()
    private let slipKey = PKKey()
    private let qKey = PKKey()
    private let fMaster = PKKey()
    private let fGrid = PKKey()
    private let memRail = PKRail()
    private let memPrev = PKKey()
    private let memKey = PKKey()
    private let memNext = PKKey()
    private let memCount = PKLabel("", font: PKFont.mono(9), color: PKColor.faint)

    // pads, loops, jump
    private let padsLabel = PKLabel(PerfS.hotCuesTitle, font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    private let padRail = PKRail()
    private var pads: [PKPad] = []
    /// [ctlview] The unit's pad mode and its pads.
    private let padKey: PKPadModeKey, modePads: PKModePads
    private let loopsRow = PKView()
    private let loopLabel = PKLabel(PerfS.loopTitle, font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    private let loopIcon = PKSymbolView("repeat", size: 10, color: PKColor.faint)
    private let loopRail = PKRail()
    private var loopKeys: [PKKey] = []
    private let loopHalveKey = PKKey()
    private let loopDoubleKey = PKKey()
    private let exitKey = PKKey()
    private let jumpRail = PKRail()
    private let jumpBack = PKKey()
    private let jumpSize = PKKey()
    private let jumpFwd = PKKey()
    private let stems: PKStemsRow

    // tempo column
    private let tempoTitle = PKLabel(PerfS.tempoTitle, font: PKFont.label(8), color: PKColor.faint, kern: 0.4)
    private let fader = PerformLiveFaderView(frame: .zero)
    private let pitchReadout = PerformLiveLabel(font: PKFont.mono(9), align: .center)
    private let rangeButton = PKRangeButton()
    private let resetButton = PKRangeButton()

    // Rekordbox EXT MIXER (`slim = true`) deck body views
    private let jogRing: PKJogRingView
    private let headerMeta = PKLabel("", font: PKFont.mono(11), color: PKColor.text)
    private let slimSlipKey = PKKey()
    private let slimQKey = PKKey()
    private let slimMTKey = PKKey()
    private let slimRstKey = PKKey()
    /// Shown while the deck loops: says so, and lets go.
    private let slimLoopKey = PKKey()
    private var slimOnlyViews: [NSView] { [jogRing, headerMeta, slimSlipKey, slimQKey, slimMTKey, slimRstKey, slimLoopKey] }

    // drop target
    private let dropBar = CALayer()
    private var targeted = false { didSet { if targeted != oldValue { updateTarget() } } }

    private var obs: PKObservation?
    private var syncHelpBeat: Bool?
    private var lastShake = 0
    private weak var overflowPopover: NSPopover?
    private weak var tempoPopover: NSPopover?
    /// Snapshot of what the last refresh read (the layout uses it; widths change only through it).
    private(set) var s = Snap()

    struct Snap {
        var loaded = false, hasID = false, playing = false, synced = false, master = false, masterShown = false
        var bpmKnown = false, keylock = false, pfl = false, slip = false, quantize = false, memory = 0
        var loopBeats: Double?
        var pitchRange = 6.0
        var dynamic = false
        var gridCheck: String?   // [onebar]
        var more = true
        var jump = 4.0
        var lightShown = false
        var emptyHint = false
        var audioOn = false
        var hideSlip = false, hideQ = false, hideLock = false, hideGrid = false   // [ctlview]
        var padMode: PadMode?   // [ctlview] nil: FULL's hot cues
    }

    init(d: Int, model: PerformModel, state: PKScreenState, overview: PerformWaveView? = nil) {
        self.d = d; self.model = model; self.state = state
        letter = PKLabel(performDeckLetter(d), font: PKFont.display(15), color: PKColor.deck(d), align: .center)
        signalMeter = PKDeckSignalMeter(d: d)
        pair = PKPairBadge(d: d, model: model)
        fidelity = PKFidelityDot(d: d, state: state)
        self.overview = overview ?? PerformWaveView(kind: .overview, deck: d)   // [warmups] made ahead by a sliced build
        stems = PKStemsRow(d: d, model: model, state: state)
        rangePicker = PKRangePicker(d: d, model: model)
        padKey = PKPadModeKey(d: d); modePads = PKModePads(d: d, model: model)
        stateLine = PKDeckStateLine(d: d, model: model)
        jogRing = PKJogRingView(d: d)
        weak var me: PKDeckView?
        gridIcon = PKIconButton("slider.horizontal.below.rectangle", size: 11, help: GES.deckHelp) {
            if let id = me?.model.trackIDs[d] { GridEditorWindows.shared.open(uid: id) }
        }
        eject = PKIconButton("eject", size: 11, help: PerfS.ejectHelp) { me?.model.ejectButton(d) }
        overflow = PKIconButton("ellipsis", size: 11, help: PerfS.moreDeckHelp) { me?.toggleOverflow() }
        moreButton = PKIconButton("chevron.up", size: 10, help: PerfS.lessHelp) {
            PKPrefs.shared.more.toggle()   // every deck follows (PKObservation)
        }
        super.init(frame: .zero)
        me = self
        layerContentsRedrawPolicy = .never
        build()
        stateLine.isHidden = true
        addSubview(stateLine)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// [margins] One of each of a deck's part classes, made and dropped: their first-use costs (class set-up, fonts,
    /// symbols) in a slice of their own ahead of the first deck (the first deck alone was 3.6 ms; a later one ~1.3).
    static func warmParts() {
        _ = (PKArtView(size: 38), PKTitleHit(), PKKey(), PKRail(), PKView(), PKRangeButton(), PerformLiveFaderView(frame: .zero),
             PerformLiveLabel(font: PKFont.mono(17), align: .right), PerformLiveLabel(font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left),
             PKLabel("", font: PKFont.body(13, .semibold), color: PKColor.hi), PKLabel("", font: PKFont.mono(9.5), color: PKColor.faint),
             PKLabel("", font: PKFont.label(9.5), color: PKColor.cyan, kern: 1), PKSymbolView("repeat", size: 10, color: PKColor.faint))
    }

    // MARK: build

    private func build() {
        let refuse: (String) -> Void = { [weak self] r in guard let self else { return }; self.model.refuse(self.d, r) }
        let m = model, d = d

        // header
        // The glow (`.shadow(color: deck 70 %, radius: 6)`): NSView.shadow, not the layer's (AppKit owns a view's layer
        // shadow and resets it).
        let glow = NSShadow(); glow.shadowColor = PKColor.deck(d).withAlphaComponent(0.7); glow.shadowBlurRadius = 6; glow.shadowOffset = .zero
        letter.shadow = glow
        title.truncates = true
        subtitle.truncates = true
        bpm.toolTip = PerfS.bpmHelp
        bpm.provider = { m in
            let b = m.decks.knobs(d)
            return (b.peekBPM().map { String(format: "%.1f", $0) } ?? "—", m.decks[d].synced ? PKColor.green : NSTokens.hi)
        }
        bpm.model = m
        bpmHit.owner = self
        bpmHit.toolTip = PerfS.bpmHelp + "\nClick to edit target BPM"
        keyHit.toolTip = PerfS.keyHelp
        titleHit.owner = self
        onAirBar.actions = ["bounds": NSNull(), "position": NSNull(), "hidden": NSNull(), "backgroundColor": NSNull()]
        onAirBar.isHidden = true
        onAirBar.zPosition = 5
        signalMeter.model = m
        for v in [letter, onAirBadge, art, title, subtitle, pair, titleHit, bpm, bpmHit, bpmSub, fidelity, key, keySub, keyHit, signalMeter, gridIcon, eject] as [NSView] { addSubview(v) }

        // overview + time
        overview.model = m
        overview.toolTip = PerfS.overviewHelp
        addSubview(overview)
        elapsed.model = m
        elapsed.turnOf = d; remaining.turnOf = d
        elapsed.provider = { m in (PerformTimeText.precise(m.playhead[d]), NSTokens.text) }
        elapsed.toolTip = PerfS.elapsedHelp
        remaining.model = m
        remaining.provider = { m in
            let deck = m.decks[d]
            let left = (deck.duration - m.playhead[d]) / max(deck.rate, 0.01)
            let warn = deck.playing && left < 30
            return ("-" + PerformTimeText.precise(deck.loaded ? left : 0), warn ? NSColor(Tokens.danger) : NSTokens.muted)
        }
        remaining.toolTip = PerfS.remainingHelp
        rate.model = m
        rate.provider = { [weak self] m in
            let r = m.decks.knobs(d).peekRate()
            let pct = (r - 1) * 100
            if self?.slim == true {
                let deck = m.decks[d]
                guard deck.loaded else { return ("", NSTokens.faint) }
                return (String(format: "%+.1f%% ±%d", pct, Int(deck.pitchRange)), abs(r - 1) < 0.0001 ? NSTokens.muted : NSTokens.tube)
            }
            return (String(format: "%+.2f%%", pct), abs(r - 1) < 0.0001 ? NSTokens.faint : NSTokens.tube)
        }
        rate.toolTip = PerfS.tempoReadoutHelp
        section.model = m
        section.provider = { [countdown] m in countdown.text(at: m.playhead[d], bpm: m.decks[d].bpm, looping: m.decks[d].loopBeats != nil) }
        section.toolTip = PerfSectionS.help
        section.uiAnchor("perf.section.\(d)")
        for v in [elapsed, remaining, status, section, rate, ribbon] as [NSView] { addSubview(v) }

        // transport
        cueKey.face = PKKey.Face(color: PKColor.cue, heroKey: true)
        cueKey.face.title = PerfS.cueTitle
        cueKey.help = PerfS.cueHelp
        cueKey.a11yLabel = PerfS.cueTitle
        cueKey.onRefuse = refuse
        cueKey.hold = { down in m.cue(d, down: down) }
        playKey.face = PKKey.Face(role: .play, color: PKColor.deck(d))
        playKey.help = PerfS.playHelp
        playKey.onRefuse = refuse
        playKey.action = { m.togglePlay(d) }
        playKey.uiAnchor("perf.play.\(d)")
        syncKey.face = PKKey.Face(title: PerfS.syncTitle, role: .toggle, color: PKColor.green)
        syncKey.help = PerfS.syncHelp
        syncKey.onRefuse = refuse
        syncKey.action = { m.sync(d) }
        syncKey.uiAnchor("perf.sync.\(d)")
        for k in [tMaster, fMaster] {
            k.face = PKKey.Face(role: .toggle, color: PKColor.green)
            k.help = PerfS.masterDeckHelp
            k.onRefuse = refuse
            k.action = { m.makeMaster(d) }
        }
        for k in [tQKey, qKey] {
            k.face = PKKey.Face(title: PerfS.quantizeTitle, role: .toggle, color: PKColor.cyan, height: 22)
            k.help = PerfS.quantizeHelp
            k.onRefuse = refuse
            k.action = { m.setQuantize(d, !m.decks[d].quantize) }
        }
        tResetKey.face = PKKey.Face(title: PerfS.tempoResetTitle, role: .toggle, color: PKColor.cyan, height: 22)
        tResetKey.help = PerfS.tempoResetHelp
        tResetKey.onRefuse = refuse
        tResetKey.action = { m.resetTempo(d) }
        pflKey.face = PKKey.Face(icon: "headphones", role: .toggle, color: PKColor.cyan)
        pflKey.help = PerfS.pflHelp
        pflKey.onRefuse = refuse
        pflKey.action = { m.setPFL(d, !m.decks[d].pfl) }
        for k in [lockIcon, lockWord] {
            k.face = PKKey.Face(role: .toggle)
            k.help = PerfS.keylockHelp
            k.onRefuse = refuse
            k.action = { m.setKeylock(d, !m.decks[d].keylock) }
        }
        lockWord.face.title = PerfS.keylockTitle
        for k in [tGrid, fGrid] {
            k.onRefuse = refuse
            k.action = { m.setSyncGrid(d, dynamic: !m.decks[d].gridDynamic) }
        }
        rangePicker.onRefuse = refuse
        overflow.uiAnchor("perf.more.\(d)")
        for v in [cueKey, playKey, tRail, tGrid, overflow, rangePicker, moreButton] as [NSView] { addSubview(v) }

        // feature row
        slipKey.face = PKKey.Face(title: PerfS.slipTitle, role: .toggle, color: PKColor.violet, height: 22)
        slipKey.help = PerfS.slipHelp
        slipKey.onRefuse = refuse
        slipKey.action = { m.setSlip(d, !m.decks[d].slip) }
        fRail.set([slipKey, qKey, fMaster])
        memPrev.face = PKKey.Face(icon: "chevron.left", width: 24, height: 22)
        memPrev.help = PerfS.memoryHelp
        memPrev.onRefuse = refuse
        memPrev.action = { m.callCue(d, -1) }
        memKey.face = PKKey.Face(title: PerfS.memoryTitle, color: PKColor.cue, height: 22)
        memKey.help = PerfS.memoryHelp
        memKey.onRefuse = refuse
        memKey.action = { m.memoryCue(d) }
        memKey.menu = NSMenu()
        memKey.menu?.delegate = MemoryMenu.shared
        memKey.menu?.identifier = NSUserInterfaceItemIdentifier("mem.\(d)")
        memNext.face = PKKey.Face(icon: "chevron.right", width: 24, height: 22)
        memNext.help = PerfS.memoryHelp
        memNext.onRefuse = refuse
        memNext.action = { m.callCue(d, 1) }
        memRail.set([memPrev, memKey, memNext])
        for v in [fRail, fGrid, memRail, memCount] as [NSView] { addSubview(v) }

        // pads
        padsLabel.maximumNumberOfLines = 2
        padsLabel.lineBreakMode = .byWordWrapping
        padsLabel.cell?.wraps = true
        pads = (0..<8).map { PKPad(d: d, i: $0, model: m) }
        padRail.fill = true
        padRail.set(pads)
        addSubview(padsLabel)
        addSubview(padRail)
        addSubview(modePads)
        addSubview(padKey)

        // loops + jump (in one row container for the anchor)
        let activeLoopMenu = NSMenu()
        activeLoopMenu.delegate = ActiveLoopMenu.shared
        activeLoopMenu.identifier = NSUserInterfaceItemIdentifier("activeloop.\(d)")
        loopKeys = [1.0, 2.0, 4.0, 8.0].map { b in
            let k = PKKey()
            k.face = PKKey.Face(title: "\(Int(b))", role: .toggle, color: PKColor.deck(d), height: 22)
            k.help = PerfS.loopHelp(Int(b))
            k.onRefuse = refuse
            k.action = { m.loop(d, beats: b) }
            k.menu = activeLoopMenu
            return k
        }
        slimLoopKey.face = PKKey.Face(role: .toggle, color: PKColor.green, height: 22)
        slimLoopKey.help = PerfS.loopExitHelp
        slimLoopKey.onRefuse = refuse
        slimLoopKey.action = { m.send(.loop(deck: d, beats: 0)) }
        slimLoopKey.uiAnchor("perf.loopexit.\(d)")
        loopHalveKey.face = PKKey.Face(title: PerfS.loopHalveTitle, height: 22)
        loopHalveKey.help = PerfS.loopHalveHelp
        loopHalveKey.onRefuse = refuse
        loopHalveKey.action = { m.halveLoop(d) }
        loopHalveKey.uiAnchor("perf.loop.halve.\(d)")
        loopDoubleKey.face = PKKey.Face(title: PerfS.loopDoubleTitle, height: 22)
        loopDoubleKey.help = PerfS.loopDoubleHelp
        loopDoubleKey.onRefuse = refuse
        loopDoubleKey.action = { m.doubleLoop(d) }
        loopDoubleKey.uiAnchor("perf.loop.double.\(d)")
        exitKey.face = PKKey.Face(title: PerfS.exitTitle, height: 22)
        exitKey.help = PerfS.loopExitHelp
        exitKey.onRefuse = refuse
        exitKey.action = { m.send(.loop(deck: d, beats: 0)) }
        exitKey.menu = activeLoopMenu
        loopRail.set(loopKeys + [loopHalveKey, loopDoubleKey, exitKey])
        jumpBack.face = PKKey.Face(icon: "chevron.backward.2", width: 26, height: 22)
        jumpBack.onRefuse = refuse
        jumpBack.action = { m.beatJump(d, -1) }
        jumpBack.uiAnchor("perf.jump.back.\(d)")
        jumpSize.face = PKKey.Face(width: 34, height: 22)
        jumpSize.help = PerfS.jumpSizeHelp
        jumpSize.action = { m.cycleJump(d) }
        jumpSize.menu = NSMenu()
        jumpSize.menu?.delegate = JumpMenu.shared
        jumpSize.menu?.identifier = NSUserInterfaceItemIdentifier("jump.\(d)")
        jumpFwd.face = PKKey.Face(icon: "chevron.forward.2", width: 26, height: 22)
        jumpFwd.onRefuse = refuse
        jumpFwd.action = { m.beatJump(d, 1) }
        jumpFwd.uiAnchor("perf.jump.fwd.\(d)")
        jumpRail.set([jumpBack, jumpSize, jumpFwd])
        loopIcon.toolTip = PerfS.loopTitle
        for v in [loopLabel, loopIcon, loopRail, jumpRail] as [NSView] { loopsRow.addSubview(v) }
        loopsRow.uiAnchor("perfrow.loops.\(d)")
        addSubview(loopsRow)
        addSubview(stems)

        // tempo column
        fader.get = { -m.pitchDisplayPos(d) }
        fader.set = { m.setPitchFromFader(d, -$0) }
        fader.jumps = false
        fader.range = -1...1
        fader.hardware = {
            if let hw = CtlPickups.shared.hardware("deck.pitch", d) { return (1 - hw) / 2 }
            if let target = m.pitchPickupTarget(d) { return (1 - target) / 2 }
            return nil
        }
        fader.defaultValue = 0
        fader.onReset = { m.centerTempoFader(d) }
        fader.color = PKColor.deck(d)
        pitchReadout.model = m
        pitchReadout.provider = { m in (String(format: "%+.1f", (m.decks.knobs(d).peekRate() - 1) * 100), NSTokens.muted) }
        rangeButton.toolTip = PerfS.rangeHelp
        rangeButton.action = { [weak self] in
            guard let self else { return }
            let r = m.decks[d].pitchRange
            let all = self.rangePicker.choices, next = all.first { $0 > r + 0.5 } ?? all[0]
            if m.audioOn { m.setPitchRange(d, next) } else { self.model.refuse(d, PerfS.audioOffHint) }
        }
        resetButton.text = PerfS.tempoResetTitle
        resetButton.setAccessibilityLabel(PerfS.tempoResetTitle)
        resetButton.toolTip = PerfS.tempoResetHelp
        resetButton.action = { m.resetTempo(d) }
        for v in [tempoTitle, fader, pitchReadout, rangeButton, resetButton] as [NSView] { addSubview(v) }

        // Rekordbox EXT MIXER (`slim`) deck body views
        jogRing.model = m
        jogRing.onEditBPM = { [weak self] in
            guard let self else { return }
            self.toggleTempoEdit(from: self.jogRing)
        }
        slimSlipKey.face = PKKey.Face(title: PerfS.slipTitle, role: .toggle, color: PKColor.cyan, width: 44, height: 20, matte: true)
        slimSlipKey.help = PerfS.slipHelp
        slimSlipKey.onRefuse = refuse
        slimSlipKey.action = { m.setSlip(d, !m.decks[d].slip) }

        slimQKey.face = PKKey.Face(title: PerfS.quantizeTitle, role: .toggle, color: PKColor.cyan, width: 44, height: 20, matte: true)
        slimQKey.help = PerfS.quantizeHelp
        slimQKey.onRefuse = refuse
        slimQKey.action = { m.setQuantize(d, !m.decks[d].quantize) }

        slimMTKey.face = PKKey.Face(title: "MT", role: .toggle, color: PKColor.cyan, width: 44, height: 20, matte: true)
        slimMTKey.help = PerfS.keylockHelp
        slimMTKey.onRefuse = refuse
        slimMTKey.action = { m.setKeylock(d, !m.decks[d].keylock) }

        slimRstKey.face = PKKey.Face(title: PerfS.tempoResetTitle, role: .toggle, color: PKColor.cyan, width: 44, height: 20, matte: true)
        slimRstKey.help = PerfS.tempoResetHelp
        slimRstKey.onRefuse = refuse
        slimRstKey.action = { m.resetTempo(d) }

        for v in slimOnlyViews { v.isHidden = true; addSubview(v) }

        // drop target
        dropBar.actions = ["bounds": NSNull(), "position": NSNull(), "hidden": NSNull()]
        dropBar.backgroundColor = PKColor.deck(d).cgColor
        dropBar.shadowColor = PKColor.deck(d).cgColor
        dropBar.shadowRadius = 6; dropBar.shadowOpacity = 1; dropBar.shadowOffset = .zero
        dropBar.isHidden = true
        registerForDraggedTypes([TrackDrag.pasteboardType])
        uiAnchor("perf.deck.\(d)")
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
        if window != nil, light == nil { makeLight() }
    }

    /// (Also ahead of the window: PKScreenView's sliced build.)
    func makeLight() {
        guard light == nil else { return }
        let i = PKLightStrip(d: d, model: model, state: state)
        i.compact = compact
        i.onResize = { [weak self] in self?.needsLayout = true }
        light = i
        addSubview(i)
    }

    private func modeChanged() {
        needsLayout = true
        refreshSoon()
    }
    /// [mixfocus] External Hardware (`EXT MIXER`) mode shows the Rekordbox-fidelity deck layout: compact 34 pt header
    /// (numeral, 28×28 art, bold title, artist + orig BPM/Key, remaining, signal meter, SYNC + MASTER), full-width
    /// overview + phrase ribbon, and ~96 pt deck body (circular CUE/PLAY + 84×84 jog ring + SLIP/Q/MT/RST stack +
    /// 2×4 A–H hot cue table). Switching back to `INT MIXER` restores every view cleanly.
    private func slimChanged() {
        let only = slimOnlyViews
        if slim {
            let keep: [NSView] = [letter, art, title, subtitle, titleHit, signalMeter, eject,
                                  overview, ribbon, remaining,
                                  cueKey, playKey, tRail, padRail, modePads, padKey] + only
            slimHid = subviews.filter { v in !v.isHidden && !keep.contains { $0 === v } }
            for v in slimHid { v.isHidden = true }
            for v in only { show(v, true) }
            letter.shadow = nil
            padRail.gridColumns = 2
            for p in pads { p.tableRow = true }
        } else {
            for v in slimHid { v.isHidden = false }
            slimHid = []
            for v in only { show(v, false) }
            let glow = NSShadow()
            glow.shadowColor = PKColor.deck(d).withAlphaComponent(0.7)
            glow.shadowBlurRadius = 6; glow.shadowOffset = .zero
            letter.shadow = glow
            padRail.gridColumns = 0
            for p in pads { p.tableRow = false }
        }
        stateLine.omitTransport = slim
        stateLine.isHidden = true
        stateLine.live = false
        modeChanged()
    }
    private var refreshQueued = false
    func refreshSoon() {
        guard !refreshQueued else { return }
        refreshQueued = true
        PKObservation.next { [weak self] in self?.refreshQueued = false; self?.refresh() }
    }

    // MARK: state

    private var emptyReason: String?

    /// Reads the deck's discrete state (tracked) and updates every control. Runs once per change.
    func refresh() {
        let m = model, d = d
        let beat = AudioOutputModel.shared.syncBeat   // [sync] the key says what it does in the chosen way
        if beat != syncHelpBeat { syncHelpBeat = beat; syncKey.help = PerfS.syncHelp(beat: beat) }
        let deck = m.decks[d]
        let app = state.app
        let library = app?.library
        let id = m.trackIDs[d]
        let track = id.flatMap { library?.track(id: $0) }
        let loading = m.loadingIDs[d] != nil || deck.status == .loading
        let audioOn = m.audioOn
        let reason: String? = !audioOn ? PerfS.audioOffHint : loading ? PerfS.stillLoading : deck.status == .error ? PerfS.didntLoad
            : deck.loaded ? nil : PerfS.loadFirst
        emptyReason = reason
        let more = PKPrefs.shared.more
        let four = self.four, compact = self.compact

        var n = Snap()
        n.loaded = deck.loaded; n.hasID = id != nil; n.playing = deck.playing; n.synced = deck.synced; n.master = deck.master
        n.bpmKnown = deck.bpm != nil; n.keylock = deck.keylock; n.pfl = deck.pfl; n.slip = deck.slip; n.quantize = deck.quantize
        n.memory = deck.memoryCues.count; n.loopBeats = deck.loopBeats; n.pitchRange = deck.pitchRange
        n.dynamic = deck.gridDynamic && deck.hasDynamicGrid; n.gridCheck = deck.loaded && d < m.gridCheck.count ? m.gridCheck[d] : nil; n.more = more; n.audioOn = audioOn
        n.masterShown = deck.master && deck.loaded && (0..<PerformModel.maxDecks).contains { $0 != d && m.decks[$0].loaded }
        n.jump = PerformModel.jumpSizes.first { abs($0 - m.jumpBeats[d]) < 1e-6 } ?? 4.0

        let cv = CtlView.shared
        n.hideSlip = cv.hides(d, .slip, active: deck.slip); n.hideQ = cv.hides(d, .quantize, active: deck.quantize)
        n.hideLock = cv.hides(d, .keylock, active: deck.keylock); n.hideGrid = cv.hides(d, .grid, active: n.dynamic)
        n.padMode = cv.forDeck[d].table == nil ? nil : CtlPads.shared.mode[d]
        if n.hideSlip != s.hideSlip || n.hideQ != s.hideQ { fRail.set((n.hideSlip ? [] : [slipKey]) + (n.hideQ ? [] : [qKey]) + [fMaster]) }

        // header
        art.cache = app?.art
        art.set(id: id)
        letter.set(performDeckLetter(d),
                   color: slim ? (deck.playing ? PKColor.deck(d) : PKColor.muted) : PKColor.deck(d),
                   font: slim ? Typo.nsMono(12, weight: .semibold) : PKFont.display(15))
        let titleText: String = {
            if let t = track { return t.title.isEmpty ? PerfS.untitled : t.title }
            if let lid = m.loadingIDs[d], let t = library?.track(id: lid) { return t.title }
            return PerfS.emptyDeck
        }()
        title.set(titleText, color: deck.loaded ? PKColor.hi : PKColor.muted, font: slim ? PKFont.body(13.5, .bold) : PKFont.body(13, .semibold))
        let sub: String = loading ? PerfS.loading : m.deckErrors[d].map { PerfS.wouldntPlay($0) } ?? track?.artist ?? PerfS.emptyDeckHint
        n.emptyHint = sub == PerfS.emptyDeckHint
        subtitle.set(sub, font: slim ? PKFont.body(11) : PKFont.body(11.5))
        titleHit.toolTip = id == nil ? PerfS.emptyDeckHint : (titleText + "\n" + PerfS.dragDeckHelp)
        title.setAccessibilityValue(titleText)
        pair.refresh(app: app)
        bpm.font = slim ? Typo.nsMono(20, weight: .semibold) : PKFont.mono(compact ? 14 : 17)
        rate.font = PKFont.mono(slim ? 10 : 11)
        remaining.font = .monospacedDigitSystemFont(ofSize: slim ? 12.5 : 12, weight: slim ? .semibold : .medium)
        let onAir = m.onAir[d]
        onAirBadge.set(loaded: deck.loaded, playing: deck.playing, onAir: onAir, looping: deck.loopBeats != nil, color: PKColor.deck(d))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if onAirBar.superlayer == nil { layer?.addSublayer(onAirBar) }
        onAirBar.isHidden = !deck.loaded
        onAirBar.backgroundColor = (onAir ? PKColor.deck(d) : PKColor.deck(d).withAlphaComponent(0.22)).cgColor
        CATransaction.commit()
        bpmLiveSample = deck.bpm == nil ? "—" : "000.0"
        if n.masterShown {
            bpmSub.set(PerfS.masterTitle, color: PKColor.green, font: PKFont.label(slim ? 9 : 8.5))
            bpmSub.setKern(1)
            bpmSub.toolTip = PerfS.masterBadgeHelp
        } else {
            bpmSub.set(deck.bpm.map { PerfS.orig(String(format: "%.1f", $0)) } ?? PerfS.noBPM, color: slim ? PKColor.muted : PKColor.faint, font: PKFont.mono(9.5))
            bpmSub.setKern(0)
            bpmSub.toolTip = nil
        }
        let k = m.key(of: d)
        key.set(k.key ?? "—")
        var metaParts: [String] = []
        if let origBPM = deck.bpm { metaParts.append(String(format: "%.2f", origBPM)) }
        if let ks = k.key, !ks.isEmpty { metaParts.append(ks) }
        headerMeta.set(metaParts.joined(separator: "  "), color: deck.loaded ? PKColor.hi.withAlphaComponent(0.82) : PKColor.faint, font: PKFont.mono(11))
        if let sh = k.shifted {
            keySub.set("→ \(sh)", color: PKColor.cyan, font: PKFont.mono(9.5))
            let n = Int(k.semitones.rounded())
            keySub.toolTip = deck.keyShift != 0 ? PerfS.keyMovedHelp(n) : PerfS.keyShiftHelp(n)
        } else {
            keySub.set(PerfS.keyLabel, color: PKColor.faint, font: PKFont.label(8.5))
            keySub.toolTip = nil
        }
        n.lightShown = id != nil && (LightModel.shared.isOn || LightModel.shared.shows[id!] != nil)

        // time row
        let statusText = loading ? PerfS.loading : deck.loopBeats.map { PerfS.looping($0) } ?? (deck.synced ? PerfS.synced : "")
        status.set(slim && !loading ? "" : statusText, color: deck.synced ? PKColor.green : PKColor.cyan)   // [mixfocus] folded: the state line says it

        let tl = deck.loaded ? PerformSectionStore.shared.timeline(deck: d, uid: id, gen: deck.loadGen, core: app?.core.core) : nil
        countdown.timeline = tl
        ribbon.set(tl, duration: deck.duration)

        // transport
        let h: CGFloat = four ? 22 : 26
        cueKey.reason = reason
        let atCue = deck.atCue
        let cueBlink = reason == nil && deck.loaded && !deck.playing && !atCue
        var cf = cueKey.face
        cf.lit = atCue; cf.blink = cueBlink; cf.enabled = reason == nil
        cf.circular = slim
        cf.color = slim ? PKColor.hex(0xF5A623) : PKColor.cue
        cf.width = slim ? 34 : cf.width
        cf.height = slim ? 34 : h
        cueKey.face = cf
        playKey.reason = reason
        var pf = playKey.face
        pf.icon = deck.playing ? "pause.fill" : "play.fill"; pf.lit = deck.playing; pf.blink = deck.loaded && !deck.playing
        pf.circular = slim
        pf.color = slim ? PKColor.hex(0x32C458) : PKColor.deck(d)
        pf.width = slim ? 34 : pf.width
        pf.height = slim ? 34 : h
        playKey.face = pf
        let syncReason: String? = {
            if let r = reason { return r }
            if deck.bpm == nil { return PerfS.syncNoBPM }
            let others = (0..<PerformModel.maxDecks).filter { $0 != d }.map { m.decks[$0] }
            if !others.contains(where: \.loaded) { return PerfS.syncOtherEmpty }
            if !others.contains(where: { $0.loaded && $0.bpm != nil }) { return PerfS.syncOtherNoBPM }
            return nil
        }()
        syncKey.reason = syncReason
        var sf = syncKey.face; sf.lit = deck.synced; sf.badge = deck.synced && deck.master ? "crown.fill" : nil; sf.height = slim ? 22 : h; syncKey.face = sf
        // (Beside one that plays, a deck that stands can't lead: the engine takes no MASTER there, so the key says so.)
        let leads = deck.playing || deck.master ? nil : (0..<PerformModel.maxDecks).first { $0 != d && m.decks[$0].playing && m.decks[$0].bpm != nil }
        let masterReason = reason ?? (deck.bpm == nil ? PerfS.syncNoBPM : leads.map(PerfS.masterStands))
        for (key, short, kh) in [(tMaster, !slim, slim ? CGFloat(22) : h), (fMaster, false, CGFloat(22))] {
            key.reason = masterReason
            var f = key.face; f.lit = deck.master; f.height = kh
            f.color = (key === tMaster && slim) ? PKColor.cue : PKColor.green
            f.title = short ? "" : PerfS.masterTitle; f.icon = short ? "crown" : nil
            key.face = f
        }
        let offReason = audioOn ? nil : PerfS.audioOffHint
        tQKey.reason = offReason
        var tqf = tQKey.face; tqf.lit = deck.quantize; tqf.height = slim ? 22 : h; tQKey.face = tqf
        tResetKey.reason = offReason
        var trf = tResetKey.face; trf.lit = m.decks.knobs(d).pitchOn; trf.height = slim ? 22 : h; tResetKey.face = trf

        // Rekordbox EXT MIXER mode stack (SLIP / Q / MT / RST)
        slimSlipKey.reason = reason
        var ssf = slimSlipKey.face; ssf.lit = deck.slip; slimSlipKey.face = ssf
        slimQKey.reason = offReason
        var sqf = slimQKey.face; sqf.lit = deck.quantize; slimQKey.face = sqf
        slimMTKey.reason = offReason
        var smf = slimMTKey.face; smf.lit = deck.keylock; slimMTKey.face = smf
        slimRstKey.reason = offReason
        var srf = slimRstKey.face; srf.lit = m.decks.knobs(d).pitchOn || m.decks.knobs(d).pitchPickup; slimRstKey.face = srf
        if slim { jogRing.render(m) }
        pflKey.reason = offReason
        var plf = pflKey.face; plf.lit = deck.pfl; plf.height = h; pflKey.face = plf
        lockIcon.reason = offReason
        var lif = lockIcon.face; lif.icon = deck.keylock ? "lock.fill" : "lock.open"; lif.lit = deck.keylock; lif.height = h; lockIcon.face = lif
        lockWord.reason = offReason
        var lwf = lockWord.face; lwf.lit = deck.keylock; lockWord.face = lwf
        // grid toggle (PerformGridToggle)
        let gridReason: String? = !deck.loaded ? L("light.deck.loadFirst", en: "Load a track first") : (deck.hasDynamicGrid || deck.gridDynamic ? nil : PerfS.gridNoDynamic)
        let poor: Double? = deck.loaded && d < m.poorStaticFit.count ? m.poorStaticFit[d] : nil
        let gridHelp = (n.gridCheck.map { PerfS.gridNotChecked($0) + "\n" } ?? "") + (poor.map { PerfS.gridStaticPoor($0, showing: !n.dynamic) + "\n" } ?? "") + PerfS.gridHelp + (n.dynamic && deck.gridUnsure ? "\n" + PerfS.gridUnsureHelp : "")
        for (g, short, gh) in [(tGrid, true, h), (fGrid, false, CGFloat(22))] {
            var f = PKKey.Face(title: short ? "" : (n.dynamic ? PerfS.gridDynamic : PerfS.gridStatic) + (n.gridCheck == nil ? "" : "?"),
                               icon: short ? (n.gridCheck != nil ? "questionmark" : n.dynamic ? "waveform.path" : "minus") : nil, lit: n.dynamic,
                               color: n.dynamic && deck.gridUnsure ? PKColor.violet : PKColor.cyan, height: gh, dimmed: poor != nil && !n.dynamic)
            f.enabled = gridReason == nil
            g.face = f
            g.reason = gridReason.map { r in (n.gridCheck.map { PerfS.gridNotChecked($0) + "\n" } ?? "") + r }   // [onebar]
            g.help = gridHelp
        }
        let ranges = cv.forDeck[d].table?.ranges ?? PKRangePicker.full
        if rangePicker.choices != ranges || rangePicker.range != deck.pitchRange { needsLayout = true }
        rangePicker.choices = ranges
        rangePicker.range = deck.pitchRange
        overflow.active = overflowPopover?.isShown == true || PerformStemsModel.shared.deck[d].active
        moreButton.symbol = more ? "chevron.up" : "chevron.down"
        moreButton.help = more ? PerfS.lessHelp : PerfS.moreHelp

        // feature row
        slipKey.reason = reason
        var slf = slipKey.face; slf.lit = deck.slip; slipKey.face = slf
        qKey.reason = offReason
        var qf = qKey.face; qf.lit = deck.quantize; qKey.face = qf
        let memReason = reason ?? (deck.memoryCues.isEmpty ? PerfS.memoryHelp : nil)
        memPrev.reason = memReason
        memNext.reason = memReason
        memKey.reason = reason
        memCount.set(PerfS.memoryCount(deck.memoryCues.count))

        // pads
        for (i, p) in pads.enumerated() {
            p.at = deck.hotcues[i]
            p.reason = reason
            p.tableRow = slim
            p.compact = four && !slim
        }

        if let k = n.padMode {
            padKey.table = cv.forDeck[d].table; padKey.mode = k
            modePads.table = cv.forDeck[d].table; modePads.reason = reason; modePads.mode = k
            modePads.refresh()
        }

        // loops + jump
        let loopReason = reason ?? (deck.bpm == nil ? PerfS.loopNoBPM : nil)
        for (i, b) in [1.0, 2.0, 4.0, 8.0].enumerated() {
            loopKeys[i].reason = loopReason
            var f = loopKeys[i].face; f.lit = deck.isLooping(b); loopKeys[i].face = f
        }
        slimLoopKey.reason = reason
        var lkf = slimLoopKey.face; lkf.title = PerfS.loopExitKey(deck.loopBeats.map(PerformFocusText.beats) ?? ""); lkf.lit = deck.loopBeats != nil; slimLoopKey.face = lkf
        let noLoopReason = deck.loopBeats == nil ? (loopReason ?? PerfS.noLoop) : nil
        loopHalveKey.reason = noLoopReason
        loopDoubleKey.reason = noLoopReason
        exitKey.reason = noLoopReason
        let jl = PerformFocusText.beats(n.jump)
        jumpBack.reason = loopReason
        jumpBack.help = PerfS.jumpBackHelp(jl)
        jumpFwd.reason = loopReason
        jumpFwd.help = PerfS.jumpFwdHelp(jl)
        var jf = jumpSize.face; jf.title = jl; jumpSize.face = jf

        // stems
        stems.emptyReason = reason

        // tempo column
        fader.label = ""
        fader.toolTip = PerfS.tempoHelp(Int(deck.pitchRange))
        rangeButton.text = PKRangePicker.format(deck.pitchRange)
        resetButton.active = m.decks.knobs(d).pitchOn || m.decks.knobs(d).pitchPickup
        let colAlpha: CGFloat = audioOn ? 1 : 0.4
        for v in [tempoTitle, fader, pitchReadout, rangeButton, resetButton] as [NSView] where v.alphaValue != colAlpha { v.alphaValue = colAlpha }

        // shake on a refused action
        let shake = m.shake[d]
        if shake != lastShake { lastShake = shake; shakeNow() }
        targetedDemo = m.demoDrag && d == 0

        s = n
        let lk = LayoutKey(
            loaded: n.loaded, hasID: n.hasID, masterShown: n.masterShown, lightShown: n.lightShown,
            emptyHint: n.emptyHint, more: n.more, hideSlip: n.hideSlip, hideQ: n.hideQ,
            hideLock: n.hideLock, hideGrid: n.hideGrid, dynamic: n.dynamic, gridCheck: n.gridCheck,
            padMode: n.padMode, hasLoop: n.loopBeats != nil, hasMemory: n.memory > 0,
            pitchRange: n.pitchRange, title: title.stringValue, subtitle: subtitle.stringValue,
            bpmLiveSample: bpmLiveSample, bpmSub: bpmSub.stringValue, key: key.stringValue,
            keySub: keySub.stringValue, headerMeta: headerMeta.stringValue, status: status.stringValue,
            memCount: memCount.stringValue, badgeW: onAirBadge.idealWidth, pairW: pair.idealWidth,
            syncW: syncKey.idealWidth, slimLoopW: slim && n.loopBeats != nil ? slimLoopKey.idealWidth : 0
        )
        if lk != lastLayoutKey {
            lastLayoutKey = lk
            needsLayout = true
        }
    }

    private struct LayoutKey: Equatable {
        var loaded, hasID, masterShown, lightShown, emptyHint, more: Bool
        var hideSlip, hideQ, hideLock, hideGrid: Bool
        var dynamic: Bool
        var gridCheck: String?
        var padMode: PadMode?
        var hasLoop, hasMemory: Bool
        var pitchRange: Double
        var title, subtitle, bpmLiveSample, bpmSub, key, keySub, headerMeta, status, memCount: String
        var badgeW, pairW, syncW, slimLoopW: CGFloat
    }
    private var lastLayoutKey: LayoutKey?
    private var bpmLiveSample = "—"
    private var targetedDemo = false { didSet { if targetedDemo != oldValue { updateTarget() } } }

    // MARK: layout

    /// Total calls to `layout()` (used by ContractLatencyTests to verify zero relayout on visual-only flips).
    private(set) var layoutCount = 0
    /// [r38] The layout stops after this many of its parts (Prewarm: the first one with new sizes is 11 ms in all).
    var layoutParts = 4
    override func layout() {
        super.layout()
        layoutCount += 1
        let W = bounds.width, H = bounds.height
        let compact = self.compact, four = self.four
        let padH: CGFloat = compact ? Tokens.s2 : Tokens.s3
        let padV: CGFloat = dense ? 4 : compact ? 6 : Tokens.s2
        let colW: CGFloat = compact ? 34 : 42
        let left = d % 2 == 0
        if slim {   // [mixfocus] External Hardware (`EXT MIXER`) TRUE Rekordbox-fidelity deck layout
            let padX: CGFloat = 8
            let padTop: CGFloat = four ? 3 : 6
            let padBot: CGFloat = four ? 4 : 6
            let cw = max(W - 2 * padX, 0)
            let onAirH: CGFloat = 3
            var y = onAirH + padTop

            // 1. Deck Header (34 pt)
            y += layoutSlimHeader(x: padX, y: y, w: cw) + 4

            // 2. Full-Width Overview (28 pt, or 56 pt if tallOverview) + Phrase Ribbon (7 pt) = 36 pt
            let oh: CGFloat = tallOverview ? 56 : 28
            let ribH: CGFloat = 7
            place(overview, CGRect(x: padX, y: y, width: cw, height: oh))
            place(ribbon, CGRect(x: padX, y: y + oh + 1, width: cw, height: ribH))
            y += oh + 1 + ribH + (four ? 5 : 8)

            // 3. Rekordbox Deck Body (~90–96 pt tall)
            let bodyH = max(H - y - padBot, 84)
            let bodyMidY = y + bodyH / 2

            // Left Transport: stacked circular 34×34 CUE above 34×34 PLAY
            var cf = cueKey.face; cf.circular = true; cf.width = 34; cf.height = 34; cueKey.face = cf
            var pf = playKey.face; pf.circular = true; pf.width = 34; pf.height = 34; playKey.face = pf
            show(cueKey, true); show(playKey, true)
            let btnSize: CGFloat = 34
            let btnGap: CGFloat = 6
            let stackH = btnSize * 2 + btnGap
            let stackY = (bodyMidY - stackH / 2).rounded()
            var lx = padX
            place(cueKey, CGRect(x: lx, y: stackY, width: btnSize, height: btnSize))
            place(playKey, CGRect(x: lx, y: stackY + btnSize + btnGap, width: btnSize, height: btnSize))
            lx += btnSize + 4

            // Circular Jog / Status Ring with small paired top-right 45° tangent nudge triangles
            let jogH: CGFloat = min(PKJogRingView.idealSize + 6, bodyH)
            let jogW: CGFloat = jogH
            show(jogRing, true)
            place(jogRing, CGRect(x: lx, y: (bodyMidY - jogH / 2).rounded(), width: jogW, height: jogH))
            lx += jogW + 8

            // Center-Left Mode Stack: 4 sharp 0px buttons (SLIP / Q / MT / RST)
            let modeW: CGFloat = 44
            let modeGap: CGFloat = 3
            let modeBtnH: CGFloat = min(20, ((bodyH - modeGap * 3) / 4).rounded(.down))
            let modeTotalH = modeBtnH * 4 + modeGap * 3
            var my = (bodyMidY - modeTotalH / 2).rounded()
            for k in [slimSlipKey, slimQKey, slimMTKey, slimRstKey] {
                var f = k.face; f.width = modeW; f.height = modeBtnH; k.face = f
                show(k, true)
                place(k, CGRect(x: lx, y: my, width: modeW, height: modeBtnH))
                my += modeBtnH + modeGap
            }
            lx += modeW + 10

            // Right 2-Column × 4-Row A–H Hot Cue Table
            show(elapsed, false); show(status, false); show(section, false); show(stateLine, false)
            if let light { show(light, false) }
            let unitPads = s.padMode != nil, other = unitPads && s.padMode != .hotCue
            show(padRail, !other); show(modePads, other); show(padKey, other)
            for p in pads { p.tableRow = true; p.compact = false }
            padRail.gridColumns = 2; padRail.gridRowGap = 2; padRail.gridColGap = 6
            let tableH = min(bodyH, 4 * 21 + 3 * 2)   // 90 pt ideal (4 × 21 pt + 3 × 2 pt gap)
            let tableY = (bodyMidY - tableH / 2).rounded()
            let kw = other ? PKPadModeKey.oneLine + 4 : 0
            if other { place(padKey, CGRect(x: lx, y: tableY, width: PKPadModeKey.oneLine, height: 22)) }
            let pr = other ? modePads : padRail
            place(pr, CGRect(x: lx + kw, y: tableY, width: max(padX + cw - lx - kw, 0), height: tableH))
            pr.needsLayout = true

            CATransaction.begin(); CATransaction.setDisableActions(true)
            onAirBar.frame = CGRect(x: 0, y: 0, width: W, height: onAirH)
            dropBar.frame = CGRect(x: 0, y: 0, width: W, height: 2)
            CATransaction.commit()
            return
        }
        show(elapsed, true); show(remaining, true); show(status, true); show(cueKey, true); show(playKey, true); show(tRail, true)
        let cx0 = left ? padH + colW + Tokens.s3 : padH
        let cw = max(W - 2 * padH - colW - Tokens.s3, 0)
        layoutPitch(x: left ? padH : W - padH - colW, w: colW, top: padV, bottom: H - padV)

        if layoutParts < 1 { return }
        let gap: CGFloat = four ? 4 : 7
        var y = padV
        // header
        let hh = layoutHeader(x: cx0, y: y, w: cw)
        y += hh + gap
        if layoutParts < 2 { return }
        let oh = Self.overviewHeight(four: four, compact: compact, tall: tallOverview)
        place(overview, CGRect(x: cx0, y: y, width: cw, height: oh))
        place(ribbon, CGRect(x: cx0, y: y + oh + 1, width: cw, height: 3))   // in the gap under the overview: moves nothing
        y += oh + gap
        show(rate, !dense)
        if !dense { y += layoutTime(x: cx0, y: y, w: cw) + gap }
        if layoutParts < 3 { return }
        let th = layoutTransport(x: cx0, y: y, w: cw)
        if dense { layoutTimeBeside(y: y, h: th) }
        y += th + gap
        if layoutParts < 4 { return }
        let showFeatures = !four && features && !compact
        let showMore = !four && s.more && !compact
        for v in [fRail, fGrid, memRail] as [NSView] { show(v, showFeatures && !(v === fGrid && s.hideGrid)) }
        if !showFeatures { show(memCount, false) }
        if showFeatures { y += layoutFeature(x: cx0, y: y, w: cw) + gap }
        let padsShown = four || showMore
        let unitPads = s.padMode != nil, other = unitPads && s.padMode != .hotCue
        show(padRail, padsShown && !other)
        show(modePads, padsShown && other)
        show(padsLabel, showMore && !unitPads)
        show(padKey, padsShown && unitPads)
        show(loopsRow, padsShown)
        show(stems, showMore)
        if four {
            for p in pads { p.compact = true }
            let kw = unitPads ? PKPadModeKey.oneLine + 4 : 0
            place(padKey, CGRect(x: cx0, y: y, width: PKPadModeKey.oneLine, height: 20))
            place(other ? modePads : padRail, CGRect(x: cx0 + kw, y: y, width: cw - kw, height: 20))
            y += 20 + gap
            y += layoutLoops(x: cx0, y: y, w: cw, fourRow: true) + gap
        } else if showMore {
            for p in pads { p.compact = false }
            let lh = padsLabelHeight()
            let rh = max(24, lh)
            padsLabel.place(in: CGRect(x: cx0, y: y + ((rh - lh) / 2).rounded(), width: 38, height: lh))
            place(padKey, CGRect(x: cx0, y: y + ((rh - 24) / 2).rounded(), width: PKPadModeKey.twoLines, height: 24))
            place(other ? modePads : padRail, CGRect(x: cx0 + 42, y: y + ((rh - 24) / 2).rounded(), width: cw - 42, height: 24))
            y += rh + gap
            y += layoutLoops(x: cx0, y: y, w: cw, fourRow: false) + gap
            place(stems, CGRect(x: cx0, y: y, width: cw, height: 25))
            y += 25
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        onAirBar.frame = CGRect(x: 0, y: 0, width: W, height: 3)
        dropBar.frame = CGRect(x: 0, y: 0, width: W, height: 2)
        CATransaction.commit()
    }

    private func padsLabelHeight() -> CGFloat {
        let f = PKFont.label(9)
        let lines: CGFloat = PKFont.width(PerfS.hotCuesTitle, f, kern: 1.2) > 38 ? 2 : 1
        return PKFont.box(f) * lines
    }

    /// The tempo column, centred vertically (an HStack's default alignment).
    private func layoutPitch(x: CGFloat, w: CGFloat, top: CGFloat, bottom: CGFloat) {
        let compact = self.compact
        let len: CGFloat = compact ? 70 : 136
        let tt = tempoTitle.ideal
        let rh = LiveFont.textHeight(9)
        let rw = PKFont.liveWidth("+00.0", PKFont.mono(9))
        let btnH = PKFont.box(PKFont.mono(9))
        let rangeH: CGFloat = compact ? 4 + btnH : 0
        let resetGap: CGFloat = compact ? 3 : 4
        let total = tt.height + 4 + len + 4 + rh + rangeH + resetGap + btnH
        var y = (top + (bottom - top - total) / 2).rounded()
        let mid = x + w / 2
        tempoTitle.place(in: CGRect(x: (mid - tt.width / 2).rounded(), y: y, width: tt.width, height: tt.height))
        y += tt.height + 4
        place(fader, CGRect(x: (mid - 13).rounded(), y: y, width: 26, height: len))
        y += len + 4
        place(pitchReadout, CGRect(x: (mid - rw / 2).rounded() - 2, y: y - 2, width: rw + 4, height: rh))
        y += rh
        show(rangeButton, compact)
        if compact {
            y += 4
            let bw = rangeButton.idealWidth
            place(rangeButton, CGRect(x: (mid - bw / 2).rounded(), y: y, width: bw, height: btnH))
            y += btnH
        }
        y += resetGap
        show(resetButton, true)
        let rbw = resetButton.idealWidth
        place(resetButton, CGRect(x: (mid - rbw / 2).rounded(), y: y, width: rbw, height: btnH))
    }

    /// Rekordbox `EXT MIXER` (`slim = true`) 34 pt deck header:
    /// Left: Deck numeral (`1`–`4`), `28×28` square album art, bold `13.5 pt` Title over muted `11 pt` Artist + inline original BPM & Camelot Key (`121.00  9B`).
    /// Right: Remaining time (`-04:28.5`), signal meter, `SYNC` + `MASTER` toggle keys, and compact eject when loaded.
    private func layoutSlimHeader(x: CGFloat, y: CGFloat, w: CGFloat) -> CGFloat {
        let hh: CGFloat = 34
        func cy(_ h: CGFloat) -> CGFloat { y + ((hh - h) / 2).rounded() }

        // Right-aligned controls: [eject] [SYNC | MASTER] [signalMeter] [remaining]
        var r = x + w
        show(eject, s.hasID)
        if s.hasID {
            r -= 22
            place(eject, CGRect(x: r, y: cy(22), width: 22, height: 22))
            r -= 6
        }
        tRail.set([syncKey, tMaster])
        tRail.uiAnchor("perf.syncmaster.\(d)")
        tMaster.uiAnchor("perf.master.\(d)")
        show(tRail, true)
        let railW = tRail.idealWidth
        r -= railW
        place(tRail, CGRect(x: r, y: cy(22), width: railW, height: 22))
        tRail.needsLayout = true
        r -= 8

        let sigW = PKDeckSignalMeter.idealWidth
        show(signalMeter, true)
        r -= sigW
        place(signalMeter, CGRect(x: r, y: cy(PKDeckSignalMeter.idealHeight), width: sigW, height: PKDeckSignalMeter.idealHeight))
        r -= 8

        let remW: CGFloat = 66
        show(remaining, true)
        r -= remW
        place(remaining, CGRect(x: r, y: cy(16), width: remW, height: 16))
        r -= 10

        show(slimLoopKey, s.loopBeats != nil)
        if s.loopBeats != nil {   // (the title gives the room)
            let lw = slimLoopKey.idealWidth
            r -= lw
            place(slimLoopKey, CGRect(x: r, y: cy(22), width: lw, height: 22))
            r -= 10
        }

        // Left side: numeral (14 pt) + 28×28 square art + Title / (Artist + orig BPM & Key)
        var lx = x
        let numW: CGFloat = 14
        letter.place(in: CGRect(x: lx, y: y + 2, width: numW, height: 14))
        lx += numW + 4

        let artSize: CGFloat = 28
        show(art, true)
        place(art, CGRect(x: lx, y: cy(artSize), width: artSize, height: artSize))
        lx += artSize + 8

        let tw = max(r - lx, 0)
        let titleH = PKFont.box(PKFont.body(13.5, .bold))
        let subH = PKFont.box(PKFont.body(11))
        let blockH = titleH + 1 + subH
        let ty = cy(blockH)
        title.place(in: CGRect(x: lx, y: ty, width: min(title.ideal.width, tw), height: titleH))

        let sy = ty + titleH + 1
        let metaW = headerMeta.stringValue.isEmpty ? 0 : headerMeta.ideal.width
        let showMeta = metaW > 0 && tw >= metaW + 24
        show(headerMeta, showMeta)
        let subRoom = max(tw - (showMeta ? metaW + 10 : 0), 0)
        if s.emptyHint {
            let long = PerfS.emptyDeckHint
            let txt = PKFont.width(long, PKFont.body(11)) <= subRoom ? long : PerfS.emptyDeckHintShort
            subtitle.set(txt, font: PKFont.body(11))
        }
        let subW = min(subtitle.ideal.width, subRoom)
        subtitle.place(in: CGRect(x: lx, y: sy, width: subW, height: subH))
        if showMeta {
            let metaH = headerMeta.ideal.height
            headerMeta.place(in: CGRect(x: lx + subW + 10, y: sy + ((subH - metaH) / 2).rounded(), width: metaW, height: metaH))
        }
        place(titleHit, CGRect(x: lx, y: ty, width: tw, height: blockH))
        return hh
    }

    /// Header: picks the first level whose ideal width fits (0 everything, 1 no art, 2 no light strip, 3 no grid icon).
    private func layoutHeader(x: CGFloat, y: CGFloat, w: CGFloat) -> CGFloat {
        let compact = self.compact, four = self.four
        let bpmSize: CGFloat = slim ? 20 : compact ? 14 : 17
        let bpmFont = slim ? Typo.nsMono(bpmSize, weight: .semibold) : PKFont.mono(bpmSize)
        let bpmW = PKFont.liveWidth(bpmLiveSample, bpmFont)
        let bpmH = LiveFont.textHeight(bpmSize)
        let bs = bpmSub.ideal
        let showSlimRate = slim && s.loaded && !s.masterShown
        let rateSubW = showSlimRate ? PKFont.liveWidth("+00.0% ±\(Int(s.pitchRange))", PKFont.mono(10)) : 0
        let rateSubH = showSlimRate ? LiveFont.textHeight(10) : 0
        let bpmSubW = showSlimRate ? rateSubW : bs.width
        let bpmSubH = showSlimRate ? rateSubH : bs.height
        let bpmBlockW = max(bpmW, bpmSubW)
        let ks = key.ideal, kss = keySub.ideal
        let keyW = max(30, ks.width, kss.width)
        let badgeW = onAirBadge.idealWidth
        let showHeaderRem = slim
        let remW: CGFloat = showHeaderRem ? 68 : 0
        let sigW: CGFloat = slim ? PKDeckSignalMeter.idealWidth : 0
        if let l = light, l.compact != compact { l.compact = compact }
        let lightFit = light?.fit ?? .zero
        let lightOn = s.lightShown && lightFit.width > 0
        func width(_ level: Int) -> CGFloat {
            var items: [CGFloat] = [18]
            if badgeW > 0 { items.append(badgeW) }
            if !compact && !slim && level < 1 { items.append(38) }
            items.append(level < 3 ? 110 : 60)
            items += [bpmBlockW, 16, keyW]
            if showHeaderRem { items.append(remW) }
            if sigW > 0 { items.append(sigW) }
            if level < 2 && lightOn { items.append(lightFit.width) }
            if !four && !slim && level < 3 && s.hasID { items.append(27) }
            if s.hasID { items.append(27) }
            return items.reduce(0, +) + CGFloat(items.count - 1) * Tokens.s2
        }
        var level = 3
        for l in 0..<4 where width(l) <= w { level = l; break }
        let showArt = !compact && !slim && level < 1
        let showLight = level < 2 && lightOn
        let showGrid = !four && !slim && level < 3 && s.hasID
        // height: the tallest item
        let titleBlockH = PKFont.box(PKFont.body(13, .semibold)) + 2 + max(PKFont.box(PKFont.body(11.5)), pair.other == nil ? 0 : PKFont.box(PKFont.body(10.5, .medium)))
        let bpmBlockH = bpmH + 1 + bpmSubH
        let keyBlockH = ks.height + 1 + kss.height
        let hh = ceil(max(showArt ? 38 : 0, titleBlockH, bpmBlockH, keyBlockH, 22, PKFont.box(PKFont.display(15)), s.hasID ? 25 : 0, showLight ? lightFit.height : 0))
        func cy(_ h: CGFloat) -> CGFloat { y + ((hh - h) / 2).rounded() }

        // right-hand items first (fixed), then the title takes what's left
        var r = x + w
        show(eject, s.hasID)
        if s.hasID { r -= 27; place(eject, CGRect(x: r, y: cy(25), width: 27, height: 25)); r -= Tokens.s2 }
        show(gridIcon, showGrid)
        if showGrid { r -= 27; place(gridIcon, CGRect(x: r, y: cy(25), width: 27, height: 25)); r -= Tokens.s2 }
        if let light {
            show(light, showLight)
            if showLight { r -= lightFit.width; place(light, CGRect(x: r, y: cy(lightFit.height), width: lightFit.width, height: lightFit.height)); r -= Tokens.s2 }
        }
        show(signalMeter, slim)
        if slim {
            r -= sigW
            place(signalMeter, CGRect(x: r, y: cy(PKDeckSignalMeter.idealHeight), width: sigW, height: PKDeckSignalMeter.idealHeight))
            r -= Tokens.s2
        }
        if showHeaderRem {
            show(remaining, true)
            r -= remW
            place(remaining, CGRect(x: r, y: cy(18), width: remW, height: 18))
            r -= Tokens.s2
        }
        r -= keyW
        let ky = cy(keyBlockH)
        key.place(in: CGRect(x: r + keyW - ks.width, y: ky, width: ks.width, height: ks.height))
        keySub.place(in: CGRect(x: r + keyW - kss.width, y: ky + ks.height + 1, width: kss.width, height: kss.height))
        place(keyHit, CGRect(x: r, y: ky, width: keyW, height: keyBlockH))
        r -= Tokens.s2 + 16
        place(fidelity, CGRect(x: r, y: cy(22), width: 16, height: 22))
        r -= Tokens.s2 + bpmBlockW
        let by = cy(bpmBlockH)
        // PerformLiveReadout: the label overhangs its text box by 2 pt each side and sits 2 pt higher
        let bpmRect = CGRect(x: r + bpmBlockW - bpmW - 2, y: by - 2, width: bpmW + 4, height: bpmH)
        place(bpm, bpmRect)
        place(bpmHit, bpmRect)
        show(bpmSub, !showSlimRate)
        if slim { show(rate, showSlimRate) }
        if showSlimRate {
            place(rate, CGRect(x: r + bpmBlockW - rateSubW - 2, y: by + bpmH + 1 - 2, width: rateSubW + 4, height: rateSubH))
        } else {
            bpmSub.place(in: CGRect(x: r + bpmBlockW - bs.width, y: by + bpmH + 1, width: bs.width, height: bs.height))
        }
        r -= Tokens.s2

        var lx = x
        letter.place(in: CGRect(x: lx, y: cy(15), width: 18, height: 15))
        lx += 18 + Tokens.s2
        show(onAirBadge, badgeW > 0)
        if badgeW > 0 {
            place(onAirBadge, CGRect(x: lx, y: cy(16), width: badgeW, height: 16))
            lx += badgeW + Tokens.s2
        }
        show(art, showArt)
        if showArt { place(art, CGRect(x: lx, y: cy(38), width: 38, height: 38)); lx += 38 + Tokens.s2 }
        let tw = max(r - lx, 0)
        let th = PKFont.box(PKFont.body(13, .semibold))
        let ty = cy(titleBlockH)
        title.place(in: CGRect(x: lx, y: ty, width: min(title.ideal.width, tw), height: th))
        let sy = ty + th + 2
        let pw = pair.idealWidth
        show(pair, pw > 0)
        var subRoom = tw - (pw > 0 ? pw + 6 : 0)
        // [uilint] the empty-deck hint: the short one where the long one would end in "…"
        if s.emptyHint {
            let long = PerfS.emptyDeckHint
            let txt = PKFont.width(long, PKFont.body(11.5)) <= subRoom ? long : PerfS.emptyDeckHintShort
            subtitle.set(txt)
        }
        let ss = subtitle.ideal
        subRoom = max(subRoom, 0)
        let subH = PKFont.box(PKFont.body(11.5))
        subtitle.place(in: CGRect(x: lx, y: sy, width: min(ss.width, subRoom), height: subH))
        if pw > 0 {
            let px = lx + min(ss.width, subRoom) + 6
            place(pair, CGRect(x: px, y: sy, width: pw, height: subH))
        }
        place(titleHit, CGRect(x: lx, y: ty, width: tw, height: titleBlockH))
        return hh
    }

    /// Where the transport row has room left (see `layoutTransport`).
    private var transportRoom: (from: CGFloat, to: CGFloat) = (0, 0)
    /// The times and the status after the transport keys; the tempo change shows under the tempo fader.
    private func layoutTimeBeside(y: CGFloat, h: CGFloat) {
        let st = status.ideal, from = transportRoom.from + Tokens.s2, to = transportRoom.to - Tokens.s2
        func cy(_ hh: CGFloat) -> CGFloat { y + ((h - hh) / 2).rounded() }
        place(elapsed, CGRect(x: from, y: cy(16), width: 54, height: 16))
        place(remaining, CGRect(x: from + 54 + Tokens.s2, y: cy(16), width: 58, height: 16))
        let sx = from + 54 + 58 + 2 * Tokens.s2
        status.place(in: CGRect(x: sx, y: cy(st.height), width: max(min(st.width, to - sx), 0), height: st.height))
        show(section, false)
    }

    private func layoutTime(x: CGFloat, y: CGFloat, w: CGFloat) -> CGFloat {
        let compact = self.compact
        let rh = LiveFont.textHeight(11)
        let rw = PKFont.liveWidth("+00.00%", PKFont.mono(11))
        let st = status.ideal
        let h = max(16, rh, st.height)
        func cy(_ hh: CGFloat) -> CGFloat { y + ((h - hh) / 2).rounded() }
        let ew: CGFloat = compact ? 54 : 62, rmw: CGFloat = compact ? 58 : 66
        place(elapsed, CGRect(x: x, y: cy(16), width: ew, height: 16))
        place(remaining, CGRect(x: x + ew + Tokens.s2, y: cy(16), width: rmw, height: 16))
        let sx = x + ew + rmw + 2 * Tokens.s2
        let rx = x + w - rw
        status.place(in: CGRect(x: sx, y: cy(st.height), width: max(min(st.width, rx - sx - Tokens.s2), 0), height: st.height))
        place(rate, CGRect(x: rx - 2, y: cy(rh) - 2, width: rw + 4, height: rh))
        // The countdown takes the room between the status and the tempo change; hidden where it can't fit whole.
        let secFont = PKFont.label(11), secH = PKFont.box(secFont)
        let from = sx + (st.width > 0 ? st.width + Tokens.s2 : 0), room = rx - Tokens.s2 - from
        show(section, room >= PKFont.width("CHORUS · CHORUS in 128 bars", secFont) + 4)
        if !section.isHidden { place(section, CGRect(x: from, y: cy(secH), width: room, height: secH)) }
        return h
    }

    /// Transport: hero keys, then one rail (sync · master · phones · key lock); grid toggle on narrow decks; ⋯,
    /// range picker and the more / less chevron on the right. Wide variants first.
    private func layoutTransport(x: CGFloat, y: CGFloat, w: CGFloat) -> CGFloat {
        let compact = self.compact, four = self.four
        struct V { var compactRow: Bool; var rangeLabel = true; var keylockIcon = false; var smallKeys = false }
        let variants: [V] = compact ? [V(compactRow: true)]
            : [V(compactRow: false), V(compactRow: false, rangeLabel: false), V(compactRow: false, rangeLabel: false, keylockIcon: true),
               V(compactRow: false, rangeLabel: false, keylockIcon: true, smallKeys: true), V(compactRow: true)]
        let showMaster = four || compact
        let showGridT = (four || compact) && !s.hideGrid
        func setup(_ v: V) -> CGFloat {
            let kw: CGFloat = v.compactRow || v.smallKeys ? 38 : 44
            var cf = cueKey.face; cf.circular = false; cf.color = PKColor.cue; cf.width = kw; cueKey.face = cf
            var pf = playKey.face; pf.circular = false; pf.color = PKColor.deck(d); pf.width = kw; playKey.face = pf
            let iconLock = v.compactRow || v.keylockIcon
            tRail.set([syncKey] + (showMaster ? [tMaster, tQKey] : []) + [pflKey] + (s.hideLock ? [] : [iconLock ? lockIcon : lockWord]))
            rangePicker.label = v.rangeLabel
            rangePicker.narrow = v.smallKeys
            var items: [CGFloat] = [cueKey.idealWidth + 6 + playKey.idealWidth, tRail.idealWidth]
            if showGridT { items.append(tGrid.idealWidth) }
            if four { items.append(overflow.ideal.width) }
            if !v.compactRow { items.append(rangePicker.idealWidth) }
            if !compact { items.append(moreButton.ideal.width) }
            return items.reduce(0, +) + CGFloat(items.count - 1) * 6
        }
        var chosen = variants.last!
        for v in variants where setup(v) <= w { chosen = v; break }
        _ = setup(chosen)
        let iconLock = chosen.compactRow || chosen.keylockIcon
        (iconLock ? lockIcon : lockWord).uiAnchor("perfctl.keylock.\(d)")
        let heroH = cueKey.idealHeight
        let railH = tRail.idealHeight
        let h = max(heroH, railH, chosen.compactRow ? 0 : 20, four ? 0 : 0, overflow.ideal.height * (four ? 1 : 0), compact ? 0 : moreButton.ideal.height)
        func cy(_ hh: CGFloat) -> CGFloat { y + ((h - hh) / 2).rounded() }
        var lx = x
        place(cueKey, CGRect(x: lx, y: cy(heroH), width: cueKey.idealWidth, height: heroH)); lx += cueKey.idealWidth + 6
        place(playKey, CGRect(x: lx, y: cy(heroH), width: playKey.idealWidth, height: heroH)); lx += playKey.idealWidth + 6
        place(tRail, CGRect(x: lx, y: cy(railH), width: tRail.idealWidth, height: railH)); tRail.needsLayout = true; lx += tRail.idealWidth + 6
        show(tGrid, showGridT)
        if showGridT { place(tGrid, CGRect(x: lx, y: cy(tGrid.idealHeight), width: tGrid.idealWidth, height: tGrid.idealHeight)); lx += tGrid.idealWidth + 6 }
        var r = x + w
        show(moreButton, !compact)
        if !compact { r -= moreButton.ideal.width; place(moreButton, CGRect(x: r, y: cy(moreButton.ideal.height), width: moreButton.ideal.width, height: moreButton.ideal.height)); r -= 6 }
        show(rangePicker, !chosen.compactRow)
        if !chosen.compactRow { r -= rangePicker.idealWidth; place(rangePicker, CGRect(x: r, y: cy(20), width: rangePicker.idealWidth, height: 20)); r -= 6 }
        show(overflow, four)
        if four { r -= overflow.ideal.width; place(overflow, CGRect(x: r, y: cy(overflow.ideal.height), width: overflow.ideal.width, height: overflow.ideal.height)) }
        transportRoom = (lx, r)
        if showGridT { tGrid.uiAnchor("perf.grid.\(d)") }
        (showMaster ? tMaster : fMaster).uiAnchor("perf.master.\(d)")
        return h
    }

    private func layoutFeature(x: CGFloat, y: CGFloat, w: CGFloat) -> CGFloat {
        fGrid.uiAnchor("perf.grid.\(d)")
        func setup(short: Bool) -> CGFloat {
            var f = fMaster.face; f.title = short ? "" : PerfS.masterTitle; f.icon = short ? "crown" : nil; fMaster.face = f
            var g = fGrid.face
            g.title = short ? "" : (s.dynamic ? PerfS.gridDynamic : PerfS.gridStatic) + (s.gridCheck == nil ? "" : "?")
            g.icon = short ? (s.gridCheck != nil ? "questionmark" : s.dynamic ? "waveform.path" : "minus") : nil
            fGrid.face = g
            var items = [fRail.idealWidth, s.hideGrid ? 0 : fGrid.idealWidth, memRail.idealWidth]
            if !short && s.memory > 0 { items.append(memCount.ideal.width) }
            return items.reduce(0, +) + CGFloat(items.count - 1) * 4 + 4   // + Spacer(minLength: 4)
        }
        let short = setup(short: false) > w
        _ = setup(short: short)
        let h: CGFloat = 22
        var lx = x
        place(fRail, CGRect(x: lx, y: y, width: fRail.idealWidth, height: h)); fRail.needsLayout = true; lx += fRail.idealWidth + 4
        place(fGrid, CGRect(x: lx, y: y, width: fGrid.idealWidth, height: h))
        let showCount = !short && s.memory > 0
        show(memCount, showCount)
        var r = x + w
        if showCount {
            let mc = memCount.ideal
            r -= mc.width
            memCount.place(in: CGRect(x: r, y: y + ((h - mc.height) / 2).rounded(), width: mc.width, height: mc.height))
            r -= 4
        }
        r -= memRail.idealWidth
        place(memRail, CGRect(x: r, y: y, width: memRail.idealWidth, height: h)); memRail.needsLayout = true
        return h
    }

    /// 2 decks: LOOP label, 1 2 4 8 ½× 2× EXIT, beat jump (or compact variants when narrow);
    /// 4 decks: loop glyph, 1 2 4 8 ½× 2× (EXIT), beat jump.
    private func layoutLoops(x: CGFloat, y: CGFloat, w: CGFloat, fourRow: Bool) -> CGFloat {
        enum Kind { case labelled, full, noExit, short }
        let candidates: [Kind] = fourRow ? [.full, .noExit, .short] : [.labelled, .noExit, .short]
        func setup(_ k: Kind) -> (CGFloat, CGFloat) {
            let kh: CGFloat = k == .labelled ? 22 : 20
            for key in loopKeys + [loopHalveKey, loopDoubleKey, exitKey, jumpBack, jumpSize, jumpFwd] { var f = key.face; f.height = kh; key.face = f }
            switch k {
            case .labelled, .full: loopRail.set(loopKeys + [loopHalveKey, loopDoubleKey, exitKey])
            case .noExit: loopRail.set(loopKeys + [loopHalveKey, loopDoubleKey])
            case .short: loopRail.set(loopKeys)
            }
            let lead: CGFloat = k == .labelled ? 38 + 4 : k == .full ? (loopIcon.ideal.width + 4) : 0
            let need = lead + loopRail.idealWidth + 4 + jumpRail.idealWidth
            return (need, kh)
        }
        var chosen = candidates.last!
        for c in candidates where setup(c).0 <= w { chosen = c; break }
        let (_, kh) = setup(chosen)
        place(loopsRow, CGRect(x: x, y: y, width: w, height: kh))
        var lx: CGFloat = 0
        show(loopLabel, chosen == .labelled)
        show(loopIcon, chosen == .full)
        if chosen == .labelled {
            let t = loopLabel.ideal
            loopLabel.place(in: CGRect(x: 0, y: ((kh - t.height) / 2).rounded(), width: t.width, height: t.height))
            lx = 42
        } else if chosen == .full {
            let i = loopIcon.ideal
            loopsRow.place(loopIcon, CGRect(x: 0, y: ((kh - i.height) / 2).rounded(), width: i.width, height: i.height))
            lx = i.width + 4
        }
        loopsRow.place(loopRail, CGRect(x: lx, y: 0, width: loopRail.idealWidth, height: kh)); loopRail.needsLayout = true
        loopsRow.place(jumpRail, CGRect(x: w - jumpRail.idealWidth, y: 0, width: jumpRail.idealWidth, height: kh)); jumpRail.needsLayout = true
        return kh
    }

    // MARK: inline BPM / tempo editor

    func toggleTempoEdit(from anchor: NSView) {
        if let p = tempoPopover, p.isShown { p.close(); return }
        if PKPopover.justClosed(anchor) { return }
        guard model.audioOn else { model.refuse(d, PerfS.audioOffHint); return }
        guard model.decks[d].loaded, model.decks[d].bpm != nil else { return }
        if let m = model.syncLeader(of: d) {
            model.refuse(d, PerfS.syncedFader(m))
            return
        }
        tempoPopover = PKPopover.show(
            PKTempoEditPopover(d: d, model: model) { [weak self] in
                self?.tempoPopover?.close()
            },
            state: state,
            from: anchor,
            below: true,
            width: 224
        )
    }

    // MARK: overflow (4 decks): slip / Q / master / memory cues, stems, grid editor

    private func toggleOverflow() {
        if let p = overflowPopover, p.isShown { p.close(); return }
        if PKPopover.justClosed(overflow) { return }
        let vc = PKOverflowController(deck: self)
        let p = NSPopover()
        p.behavior = .transient
        p.contentViewController = vc
        p.appearance = NSAppearance(named: .darkAqua)
        PKPopover.opened(p, from: overflow)
        p.show(relativeTo: overflow.bounds, of: overflow, preferredEdge: .maxY)
        overflowPopover = p
        refreshSoon()
    }

    // MARK: shake + drop target

    private func shakeNow() {
        guard let l = layer else { return }
        let a = CAKeyframeAnimation(keyPath: "transform.translation.x")
        let n = 24
        a.values = (0...n).map { i in 6 * sin(Double(i) / Double(n) * .pi * 4) }
        a.duration = 0.35
        a.isAdditive = true
        l.add(a, forKey: "shake")
    }

    private func updateTarget() {
        let on = targeted || targetedDemo
        layer?.backgroundColor = on ? PKColor.deck(d).withAlphaComponent(0.10).cgColor : nil
        if dropBar.superlayer == nil { layer?.addSublayer(dropBar) }
        dropBar.isHidden = !on
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard !TrackDrag.ids(from: sender.draggingPasteboard).isEmpty else { return [] }
        targeted = true
        return .copy
    }
    override func draggingExited(_ sender: NSDraggingInfo?) { targeted = false }
    override func draggingEnded(_ sender: NSDraggingInfo) { targeted = false }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        targeted = false
        guard let id = TrackDrag.ids(from: sender.draggingPasteboard).first else { return false }
        model.load(id, deck: d)
        return true
    }

    // MARK: title: drag out, right-click menu

    fileprivate func titleMenu() -> NSMenu {
        let m = NSMenu()
        let model = self.model, d = self.d
        for o in (0..<model.deckCount) where o != d && model.decks[o].loaded {
            m.addItem(PKMenuItem(PerfS.doubleFrom(o)) { model.instantDouble(d, from: o) })
        }
        if let id = model.trackIDs[d] {
            m.addItem(PKMenuItem(GES.deckHelp) { GridEditorWindows.shared.open(uid: id) })
            m.addItem(.separator())
            for i in TagsUI.shared.menuItems([id], surface: "deck") { m.addItem(TrackTable.Coordinator.nsItem(i)) }
        }
        return m
    }

    fileprivate func startTitleDrag(_ e: NSEvent, from v: NSView) {
        guard let id = model.trackIDs[d] else { return }
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: [id], titles: title.stringValue))
        let img = NSImage(size: CGSize(width: max(title.frame.width, 40), height: 18), flipped: false) { [title] r in
            PKDraw.text(title.stringValue, PKFont.body(13, .semibold), color: PKColor.hi, x: 0, midY: r.midY); return true
        }
        let p = v.convert(e.locationInWindow, from: nil)
        item.setDraggingFrame(CGRect(x: p.x - 10, y: p.y - 9, width: img.size.width, height: 18), contents: img)
        v.beginDraggingSession(with: [item], event: e, source: PKDragSource.shared)
    }

    // MARK: overflow content (used by PKOverflowController)

    fileprivate var overflowEmptyReason: String? { emptyReason }
}

/// Clickable hit target over the INT MIXER header BPM readout: opens the inline BPM / tempo editor.
@MainActor final class PKBPMHit: PKView {
    weak var owner: PKDeckView?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        guard bounds.contains(convert(e.locationInWindow, from: nil)) else { return }
        owner?.toggleTempoEdit(from: self)
    }
}

/// The title / artist block: tooltip, drag the deck's track out, right-click menu (instant doubles, grid editor, tags).
@MainActor final class PKTitleHit: PKView {
    weak var owner: PKDeckView?
    private var down: NSEvent?
    override func mouseDown(with e: NSEvent) { down = e }
    override func mouseDragged(with e: NSEvent) {
        guard let d = down else { return }
        let a = d.locationInWindow, b = e.locationInWindow
        if hypot(a.x - b.x, a.y - b.y) > 3 { down = nil; owner?.startTitleDrag(d, from: self) }
    }
    override func mouseUp(with e: NSEvent) { down = nil }
    override func menu(for event: NSEvent) -> NSMenu? { owner?.titleMenu() }
}

@MainActor final class PKDragSource: NSObject, NSDraggingSource {
    static let shared = PKDragSource()
    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
}

/// Sharp 0px mini button under the tempo fader (e.g. ±range or RST).
@MainActor final class PKRangeButton: PKView {
    var text = "±6" { didSet { if text != oldValue { needsDisplay = true; setAccessibilityValue(text) } } }
    var active = false { didSet { if active != oldValue { needsDisplay = true } } }
    var activeColor: NSColor = PKColor.cyan { didSet { if activeColor != oldValue { needsDisplay = true } } }
    var action: () -> Void = {}
    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(PerfS.rangeTitle)
    }
    required init?(coder: NSCoder) { fatalError() }
    var idealWidth: CGFloat { PKFont.width(text, PKFont.mono(9)) + 6 }
    override func draw(_ r: NSRect) {
        if active {
            activeColor.withAlphaComponent(0.18).setFill()
            bounds.fill()
            activeColor.setStroke()
        } else {
            PKColor.line.setStroke()
        }
        let b = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)); b.lineWidth = 1; b.stroke()
        PKDraw.text(text, PKFont.mono(9), color: active ? activeColor : PKColor.tube, x: 3, midY: bounds.midY)
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { action() } }
    override func accessibilityPerformPress() -> Bool { action(); return true }
}

/// An SF Symbol (Image(systemName:)) at a size and colour.
@MainActor final class PKSymbolView: PKView {
    let name: String, size: CGFloat, color: NSColor
    init(_ name: String, size: CGFloat, color: NSColor) {
        self.name = name; self.size = size; self.color = color
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError() }
    var ideal: CGSize { PKFont.symbol(name, size)?.size ?? CGSize(width: size, height: size) }
    override func draw(_ r: NSRect) { PKDraw.symbol(name, size, .semibold, color: color, center: CGPoint(x: bounds.midX, y: bounds.midY)) }
}

/// Memory cue key's right-click menu: delete a memory cue (built when it opens).
@MainActor final class MemoryMenu: NSObject, NSMenuDelegate {
    static let shared = MemoryMenu()
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let s = menu.identifier?.rawValue.split(separator: ".").last, let d = Int(s), PerformModel.isDeck(d) else { return }
        let m = PerformModel.shared
        for t in m.decks[d].memoryCues {
            menu.addItem(PKMenuItem(PerfS.deleteMemory(PerformTimeText.precise(t))) { m.deleteMemoryCue(d, at: t) })
        }
    }
}

/// Loop buttons' right-click menu: mark or clear Active Loop.
@MainActor final class ActiveLoopMenu: NSObject, NSMenuDelegate {
    static let shared = ActiveLoopMenu()
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let s = menu.identifier?.rawValue.split(separator: ".").last, let d = Int(s), PerformModel.isDeck(d) else { return }
        let m = PerformModel.shared
        menu.addItem(PKMenuItem(PerfS.activeLoopSet) { m.setActiveLoop(d, on: true) })
        menu.addItem(PKMenuItem(PerfS.activeLoopClear) { m.setActiveLoop(d, on: false) })
    }
}

/// Beat-jump size key's right-click menu: pick a size.
@MainActor final class JumpMenu: NSObject, NSMenuDelegate {
    static let shared = JumpMenu()
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let s = menu.identifier?.rawValue.split(separator: ".").last, let d = Int(s), PerformModel.isDeck(d) else { return }
        let m = PerformModel.shared
        for b in PerformModel.jumpSizes {
            menu.addItem(PKMenuItem(PerfS.jumpBeats(PerformFocusText.beats(b))) { m.jumpBeats[d] = b })
        }
    }
}


/// The deck's lights role tag (LEAD / BLEND / LAYER menu). The mix state changes at 4 Hz while mixing; this reads it
/// in AppKit and hands SwiftUI a new `LightRoleMenu` only when what the tag shows changes (no SwiftUI body per step).

/// The 4-deck ⋯ popover: feature row, stems and the grid editor, in a SwiftUI popover (low frequency) that uses the
/// same SwiftUI pieces as before.
@MainActor final class PKOverflowController: NSViewController {
    weak var deck: PKDeckView?
    init(deck: PKDeckView) { self.deck = deck; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError() }
    override func loadView() {
        guard let deck else { view = NSView(); return }
        let host = NSHostingView(rootView: AnyView(PKIslandRoot(state: deck.state, content: AnyView(
            PKOverflowContent(d: deck.d, model: deck.model, emptyReason: deck.overflowEmptyReason) { [weak self] in
                self?.view.window?.close()
            }))))
        host.frame.size = host.fittingSize
        view = host
        preferredContentSize = host.fittingSize
    }
}

struct PKOverflowContent: View {
    let d: Int
    let model: PerformModel
    let emptyReason: String?
    let close: () -> Void
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 8) {
            PerformFeatureRow(d: d, model: model, emptyReason: emptyReason)
            PerformStemPads(d: d, model: model, emptyReason: emptyReason)
            if let id = model.trackIDs[d] {
                FlatButton(GES.deckHelp, icon: "slider.horizontal.below.rectangle", kind: .ghost, compact: true) {
                    close()
                    GridEditorWindows.shared.open(uid: id)
                }
            }
        }
        .padding(12)
        .frame(width: 400)
    }
}

/// Sharp 0px status badge (`ON AIR` / `ON AIR LOOP` / `CUED`) beside the deck letter.
@MainActor final class PKDeckStatusTag: PKView {
    private var text = ""
    private var filled = false
    private var color: NSColor = PKColor.cyan
    private static let font = PKFont.label(8.5)
    private static let baseWidth = PKFont.width("PLAYING", font, kern: 0.8) + 10

    override init(frame: NSRect) {
        super.init(frame: frame)
        keepsContents = true
    }
    required init?(coder: NSCoder) { fatalError() }

    var idealWidth: CGFloat {
        guard !text.isEmpty else { return 0 }
        return max(Self.baseWidth, PKFont.width(text, Self.font, kern: 0.8) + 10)
    }

    func set(loaded: Bool, playing: Bool, onAir: Bool, looping: Bool, color: NSColor) {
        let nextText = !loaded ? "" : playing ? (onAir ? "ON AIR" : "PLAYING") + (looping ? " LOOP" : "") : "CUED"
        let nextFill = loaded && playing && onAir
        if nextText == text && nextFill == filled && color == self.color { return }
        text = nextText; filled = nextFill; self.color = color
        needsDisplay = true
    }

    override func draw(_ r: NSRect) {
        guard !text.isEmpty else { return }
        let tw = PKFont.width(text, Self.font, kern: 0.8)
        let x = ((bounds.width - tw) / 2).rounded(.toNearestOrEven)
        if filled {
            color.setFill(); bounds.fill()
            PKDraw.text(text, Self.font, color: PKColor.ink, kern: 0.8, x: x, midY: bounds.midY)
        } else {
            PKColor.railBorder.setStroke()
            let p = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)); p.lineWidth = 1; p.stroke()
            PKDraw.text(text, Self.font, color: PKColor.muted, kern: 0.8, x: x, midY: bounds.midY)
        }
    }
}

/// Zero-allocation 10-segment horizontal signal bar for External Hardware (`EXT MIXER`) mode: the sound in the deck's
/// channel before its fader, as measured by the engine (what an external mixer gets).
@MainActor final class PKDeckSignalMeter: NSView, PerformFrameSink {
    static let idealWidth: CGFloat = 48
    static let idealHeight: CGFloat = 10
    private static let segments = 10
    let d: Int
    weak var model: PerformModel?
    private var segLayers: [CALayer] = []
    private var lastLit = -1
    private var smooth = 0.0

    init(d: Int) {
        self.d = d
        super.init(frame: .zero)
        wantsLayer = true
        layer = CALayer()
        layerContentsRedrawPolicy = .never
        for i in 0..<Self.segments {
            let l = CALayer()
            l.actions = ["opacity": NSNull(), "bounds": NSNull(), "position": NSNull()]
            let col: NSColor = i >= 8 ? PKColor.danger : i >= 6 ? PKColor.caution : PKColor.green
            l.backgroundColor = col.cgColor
            l.opacity = 0.14
            layer?.addSublayer(l)
            segLayers.append(l)
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { model?.addSink(self); model.map(render) } else { model?.removeSink(self) }
    }

    override func layout() {
        super.layout()
        let gap: CGFloat = 1.5
        let sw = max((bounds.width - gap * CGFloat(Self.segments - 1)) / CGFloat(Self.segments), 2)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for (i, l) in segLayers.enumerated() {
            l.frame = CGRect(x: CGFloat(i) * (sw + gap), y: 1, width: sw, height: max(bounds.height - 2, 2))
        }
        CATransaction.commit()
    }

    func render(_ m: PerformModel) {
        let target = isHidden ? 0 : m.channelLevel(d)
        smooth = target > smooth ? target : max(0, smooth * 0.86)
        let lit = smooth < 0.02 ? 0 : min(Self.segments, Int((smooth * Double(Self.segments)).rounded(.up)))
        guard lit != lastLit else { return }
        lastLit = lit
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for (i, l) in segLayers.enumerated() {
            l.opacity = i < lit ? 0.95 : 0.14
        }
        CATransaction.commit()
    }
}
