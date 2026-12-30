import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [aklight2] Lighting's deck row in AppKit (no SwiftUI): the mini decks, their rig strips and role tags, the
// crossfader. Same look and behaviour as the SwiftUI `LightDeckRow` it replaces; laid out by frames from the deck
// count and the size class (no measuring), discrete state through `PKObservation` (one scope per deck, one for the
// role tag's 4 Hz mix state), everything that moves at frame rate (BPM, time left, tempo / volume / crossfader
// sliders, the rig strip) drawn by Perform's frame loop. Built in well under a frame; no SwiftUI body ever runs here.

/// What the Lighting regions need from the app (the router for "open on Lighting", the library for titles).
@MainActor final class LightRegionContext {
    weak var app: AppModel?
    weak var router: Router?
    init(app: AppModel?, router: Router?) { self.app = app; self.router = router }
}

/// The frame sinks under a view (suspended while the screen is hidden: KeepAlive).
@MainActor enum LightSinks {
    static func collect(_ v: NSView, into out: inout [PerformFrameSink]) {
        if let s = v as? PerformFrameSink { out.append(s) }
        for c in v.subviews { collect(c, into: &out) }
    }
    static func suspend(_ v: NSView, _ off: Bool) {
        var out: [PerformFrameSink] = []
        collect(v, into: &out)
        for s in out { PerformModel.shared.setSink(s, suspended: off) }
    }
}

// MARK: - deck row

/// All decks side by side (2) or in a 2×2 grid (4), the crossfader on the right (`LightDeckRow`).
@MainActor final class LightDeckRowView: PKView {
    private let ctx: LightRegionContext
    private var model: PerformModel { PerformModel.shared }
    var compact = false { didSet { if compact != oldValue { for d in decks { d.compact = compact || count > 2 }; needsLayout = true } } }
    private var decks: [LightMiniDeckView] = []
    private var lines: [PKHairline] = []
    private let xfLine = PKHairline()
    private let xfColumn = PKView()
    private let xfTitle = PKLabel(L("light.xf", en: "Crossfader").uppercased(), font: PKFont.label(8.5), color: PKColor.muted, kern: 1.4)
    private let xfA = PKLabel(performDeckLetter(0), font: PKFont.label(9), color: PKColor.deck(0))
    private let xfB = PKLabel(performDeckLetter(1), font: PKFont.label(9), color: PKColor.deck(1))
    private let xf = LightSlider.make(tint: PKColor.sign)
    private let audioOff = PKLabel(L("light.audioOff", en: "Audio off: loading a track starts it"), font: PKFont.body(11), color: PKColor.faint, align: .center)
    private var obs: PKObservation?
    private var count = 2
    private var audioOn = true
    /// UI QA: refreshes of the row's own state.
    static var refreshes = 0

    /// Every deck made (layout waits for it).
    private(set) var complete = false

    /// `staged`: the decks come one per `buildStep()` call (the screen's hidden prewarm: no pass over a few ms).
    init(ctx: LightRegionContext, staged: Bool = false) {
        self.ctx = ctx
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        addSubview(xfLine)
        addSubview(xfColumn)
        xf.get = { PerformModel.shared.mixerNow.crossfader }
        xf.set = { PerformModel.shared.setCrossfader($0) }
        xf.defaultValue = 0.5
        xf.reset = .notFromEnds
        xf.toolTip = L("light.xf.help2", en: "Crossfader. The lights don't need it: a deck it takes out of the audio just leaves the lights too.")
        xf.setAccessibilityLabel(L("light.xf", en: "Crossfader"))
        audioOff.usesSingleLineMode = false
        audioOff.cell?.wraps = true
        audioOff.lineBreakMode = .byWordWrapping
        audioOff.maximumNumberOfLines = 2
        for v in [xfTitle, xfA, xf, xfB, audioOff] as [NSView] { xfColumn.addSubview(v) }
        xfColumn.uiAnchor("light.xf")
        uiAnchor("light.deckRow")
        count = model.deckCount
        if !staged { while buildStep() {} }
    }

    private var settled = false
    /// Makes the next deck; false when the row is complete.
    @discardableResult func buildStep() -> Bool {
        guard !complete else { return false }
        let n = max(2, count)
        if decks.count < n {
            let v = LightMiniDeckView(d: decks.count, ctx: ctx)
            addSubview(v)
            decks.append(v)
            return true
        }
        if !settled { settled = true; ensureDecks(); refresh(); return true }   // [r38] apart from the first layout
        complete = true
        obs = PKObservation { [weak self] in self?.follow() }
        needsLayout = true
        return false
    }
    required init?(coder: NSCoder) { fatalError() }

    /// The crossfader column's fixed width (`LightDeckRow.xfWidth`).
    static func xfWidth(_ compact: Bool) -> CGFloat { compact ? 120 : 140 }

    private func ensureDecks() {
        let n = max(2, count)
        while decks.count < n {
            let v = LightMiniDeckView(d: decks.count, ctx: ctx)
            addSubview(v)
            decks.append(v)
        }
        for (i, v) in decks.enumerated() { show(v, i < n); v.compact = compact || n > 2 }
        let nl = n > 2 ? n - 1 : 1
        while lines.count < nl { let l = PKHairline(); addSubview(l); lines.append(l) }
        for (i, l) in lines.enumerated() { show(l, i < nl) }
    }

    private func refresh() {
        Self.refreshes += 1
        let n = model.deckCount
        let on = model.audioOn
        if n != count { count = n; ensureDecks(); needsLayout = true }
        audioOn = on
        // [fixlight] always laid out (hidden while audio runs), so turning lighting on doesn't move the strip
        if alphaValue != (on ? 1 : 0.85) { alphaValue = on ? 1 : 0.85 }
        if audioOff.alphaValue != (on ? 0 : 1) { audioOff.alphaValue = on ? 0 : 1 }
        audioOff.setAccessibilityElement(!on)
    }

    /// Shown / hidden with the screen: frame sinks stop while hidden.
    func setActive(_ on: Bool) {
        active = on
        if on, stale { stale = false; refresh() }
        LightSinks.suspend(self, !on)
    }
    private var active = false, stale = false
    /// [r32] Hidden: at an idle moment (a deck switch in Perform made and placed these decks in the same frame).
    private func follow() {
        guard !active, Prewarm.enabled else { refresh(); return }
        _ = (model.deckCount, model.audioOn)   // still watched
        guard !stale else { return }
        stale = true
        Prewarm.idleLater("lighting deck row follows") { [weak self] in
            if let self, self.stale { self.stale = false; self.refresh() }
            return false
        }
    }

    override func layout() {
        super.layout()
        guard complete else { return }
        let b = bounds
        let px = PKHairline.px(self)
        let four = count > 2
        let xfW = Self.xfWidth(compact)
        let colW = Tokens.s2 + xfW + Tokens.s4
        let decksW = b.width - px - colW
        place(xfLine, CGRect(x: decksW, y: 0, width: px, height: b.height))
        let col = CGRect(x: decksW + px + Tokens.s2, y: 0, width: xfW, height: b.height)
        layoutXF(col)
        let dw = (decksW - px) / 2
        if four {
            // [r36] Two rows of two, or of three: the row keeps its height.
            let cols = max(2, count / 2)
            let dw = ((decksW - CGFloat(cols - 1) * px) / CGFloat(cols)), dh = (b.height - px) / 2
            for i in 0..<count {
                let r = i / cols, c = i % cols
                place(decks[i], CGRect(x: CGFloat(c) * (dw + px), y: r == 0 ? 0 : dh + px, width: dw, height: dh))
            }
            place(lines[0], CGRect(x: 0, y: dh, width: decksW, height: px))
            for c in 1..<cols {
                let x = CGFloat(c) * (dw + px) - px
                place(lines[2 * c - 1], CGRect(x: x, y: 0, width: px, height: dh))
                place(lines[2 * c], CGRect(x: x, y: dh + px, width: px, height: dh))
            }
        } else {
            place(decks[0], CGRect(x: 0, y: 0, width: dw, height: b.height))
            place(lines[0], CGRect(x: dw, y: 0, width: px, height: b.height))
            place(decks[1], CGRect(x: dw + px, y: 0, width: dw, height: b.height))
        }
    }

    /// VStack(spacing 4) { title, A · slider · B, the audio-off note (30 pt) }, centred in the row's height.
    private func layoutXF(_ col: CGRect) {
        let compact = self.compact
        let t = CGSize(width: xfTitle.trackedWidth, height: xfTitle.ideal.height)
        let sw: CGFloat = compact ? 70 : 96
        let sh = LightSlider.height
        let ah = xfA.ideal, bh = xfB.ideal
        let rowH = max(sh, ah.height, bh.height)
        let total = t.height + 4 + rowH + 4 + 30
        let y0 = ((col.height - total) / 2).rounded(.toNearestOrEven)
        place(xfColumn, CGRect(x: col.minX, y: col.minY + y0, width: col.width, height: total))
        let w = col.width
        xfTitle.place(in: CGRect(x: ((w - t.width) / 2).rounded(.toNearestOrEven), y: 0, width: t.width, height: t.height))
        let rw = ah.width + 4 + sw + 4 + bh.width
        var x = ((w - rw) / 2).rounded(.toNearestOrEven)
        let ry = t.height + 4
        xfA.place(in: CGRect(x: x, y: ry + (rowH - ah.height) / 2, width: ah.width, height: ah.height)); x += ah.width + 4
        placeAligned(xf, CGRect(x: x, y: ry + ((rowH - sh) / 2).rounded(), width: sw, height: sh)); x += sw + 4
        xfB.place(in: CGRect(x: x, y: ry + (rowH - bh.height) / 2, width: bh.width, height: bh.height))
        let lh = PKFont.lineHeight(audioOff.font!)
        place(audioOff, CGRect(x: -2, y: ry + rowH + 4, width: w + 4, height: min(30, lh * 2 + 1)))
    }
}

// MARK: - mini deck

/// One deck (`LightMiniDeck`): title, overview waveform (click jumps), cue / play / sync / grid, time left, tempo and
/// volume. Drop a track on it to load it; drag the title out.
@MainActor final class LightMiniDeckView: PKView {
    let d: Int
    private let ctx: LightRegionContext
    private var model: PerformModel { PerformModel.shared }
    var compact = false { didSet { if compact != oldValue { needsLayout = true; refreshSoon() } } }

    private let letter: PKLabel
    private let title = PKLabel("", font: PKFont.body(12, .semibold), color: PKColor.muted)
    private let artist = PKLabel("", font: PKFont.body(11), color: PKColor.muted)
    private let titleHit = LightTitleHit()
    private let bpm = PerformLiveLabel(font: LiveFont.mono(12), align: .right)
    private let strip: LightDeckStripView
    private let overview: PerformWaveView
    private let cue = PKKey()
    private let play = PKKey()
    private let sync = PKKey()
    private let grid = PKKey()
    private let left = PerformLiveLabel(font: .monospacedDigitSystemFont(ofSize: 11, weight: .medium), align: .left)
    private let tempoLabel = PKLabel(L("light.deck.tempo", en: "Tempo").uppercased(), font: PKFont.label(8.5), color: PKColor.muted, kern: 1.4)
    /// Made the first time the deck shows it (the 4-deck row never does: an NSSlider costs ~0.5 ms to make).
    private var tempo: LightFaderView?
    private var tempoHelp = ""
    private func makeTempo() -> LightFaderView {
        if let t = tempo { return t }
        let d = self.d
        let t = LightSlider.make(tint: PKColor.tube)
        t.get = { PerformModel.shared.decks.knobs(d).peek(.pitch) }
        t.set = { PerformModel.shared.setPitch(d, $0) }
        t.minValue = -1; t.maxValue = 1
        t.defaultValue = 0
        t.setAccessibilityLabel(L("light.deck.tempo", en: "Tempo"))
        t.toolTip = tempoHelp
        addSubview(t)
        tempo = t
        return t
    }
    private let volLabel = PKLabel(L("light.deck.vol", en: "Vol").uppercased(), font: PKFont.label(8.5), color: PKColor.muted, kern: 1.4)
    private let vol: LightFaderView
    private let dropBG = CALayer()
    private var obs: PKObservation?
    private let practiceNotes = NoteObservers()
    private var bpmSample = "—"
    private var targeted = false { didSet { if targeted != oldValue { dropBG.isHidden = !targeted } } }
    static var refreshes = 0

    init(d: Int, ctx: LightRegionContext) {
        self.d = d; self.ctx = ctx
        letter = PKLabel(performDeckLetter(d), font: PKFont.display(13), color: PKColor.deck(d))
        strip = LightDeckStripView(deck: d, compact: true, ctx: ctx)
        overview = PerformWaveView(kind: .overview, deck: d)
        vol = LightSlider.make(tint: PKColor.deck(d))
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        build()
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
        practiceNotes.on(PracticeMode.changedNotification, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func build() {
        let m = PerformModel.shared, d = d
        dropBG.backgroundColor = PKColor.deck(d).withAlphaComponent(0.10).cgColor
        dropBG.isHidden = true
        dropBG.actions = ["hidden": NSNull(), "bounds": NSNull(), "position": NSNull()]
        layer?.addSublayer(dropBG)
        if let l = letter.layer { l.shadowColor = PKColor.deck(d).withAlphaComponent(0.7).cgColor; l.shadowRadius = 5; l.shadowOpacity = 1; l.shadowOffset = .zero }
        title.truncates = true
        artist.truncates = true
        titleHit.owner = self
        bpm.model = m
        bpm.provider = { m in
            if PracticeMode.shared.enabled { return (PracticeMode.placeholder, NSTokens.muted) }
            return (m.decks.knobs(d).peekBPM().map { String(format: "%.1f", $0) } ?? "—", m.decks[d].synced ? NSColor(Tokens.green) : NSTokens.hi)
        }
        overview.model = m
        overview.toolTip = L("light.deck.wave", en: "Click to jump there")
        let loadFirst = L("light.deck.loadFirst", en: "Load a track first")
        cue.face = PKKey.Face(title: PerfS.cueTitle, color: PKColor.cue, width: 36, height: 22, heroKey: true)
        cue.help = L("light.deck.cue", en: "Cue: hold to preview, release to go back")
        cue.a11yLabel = PerfS.cueTitle
        cue.hold = { down in m.cue(d, down: down) }
        cue.reason = loadFirst
        play.face = PKKey.Face(icon: "play.fill", role: .play, color: PKColor.deck(d), height: 22)
        play.help = L("light.deck.play", en: "Play / pause")
        play.action = { m.togglePlay(d) }
        sync.face = PKKey.Face(title: PerfS.syncTitle, role: .toggle, color: PKColor.green, height: 22)
        sync.help = L("light.deck.sync", en: "Match this deck's tempo to the other deck")
        sync.action = { m.sync(d) }
        grid.action = { m.setSyncGrid(d, dynamic: !m.decks[d].gridDynamic) }
        grid.uiAnchor("perf.grid.\(d)")
        left.model = m
        left.provider = { m in
            let dk = m.decks[d]
            let left = (dk.duration - m.playhead[d]) / max(dk.rate, 0.01)
            return ("-" + PerformTimeText.short(dk.loaded ? left : 0), dk.playing && left < 30 ? NSColor(Tokens.danger) : NSTokens.muted)
        }
        vol.get = { PerformModel.shared.decks.knobs(d).peek(.volume) }
        vol.set = { PerformModel.shared.setVolume(d, $0) }
        vol.toolTip = L("light.deck.vol.help", en: "Channel volume (also weights this deck's lights)")
        vol.setAccessibilityLabel(L("light.deck.vol", en: "Vol"))
        for v in [letter, title, artist, titleHit, bpm, strip, overview, cue, play, sync, grid, left, tempoLabel, volLabel, vol] as [NSView] { addSubview(v) }
        registerForDraggedTypes([TrackDrag.pasteboardType])
        uiAnchor("light.deck.\(d)")
    }

    private var refreshQueued = false
    private func refreshSoon() {
        guard !refreshQueued else { return }
        refreshQueued = true
        PKObservation.next { [weak self] in self?.refreshQueued = false; self?.refresh() }
    }

    /// The deck's discrete state (tracked): runs once per change.
    private func refresh() {
        Self.refreshes += 1
        let m = model, d = d
        let deck = m.decks[d]
        let id = m.trackIDs[d]
        let track = id.flatMap { ctx.app?.library.track(id: $0) }
        let ready = deck.loaded
        let titleText = track?.title ?? (m.loadingIDs[d] != nil ? L("light.deck.loading", en: "Loading…") : L("light.deck.empty", en: "Empty deck"))
        title.set(titleText, color: ready ? PKColor.hi : PKColor.muted)
        title.setAccessibilityValue(titleText)
        artist.set(track?.artist ?? L("light.deck.drop", en: "Drag a track here or double-click one"))
        let sample = (deck.bpm == nil || PracticeMode.shared.enabled) ? "—" : "000.0"
        if sample != bpmSample { bpmSample = sample; needsLayout = true }
        bpm.render(m)
        strip.trackID = id

        let reason: String? = ready ? nil : L("light.deck.loadFirst", en: "Load a track first")
        cue.reason = reason
        var cf = cue.face
        cf.lit = deck.atCue; cf.blink = reason == nil && deck.loaded && !deck.playing && !deck.atCue
        cue.face = cf
        play.reason = reason
        var pf = play.face
        pf.icon = deck.playing ? "pause.fill" : "play.fill"; pf.lit = deck.playing; pf.blink = ready && !deck.playing
        play.face = pf
        sync.reason = reason
        var sf = sync.face; sf.lit = deck.synced; sync.face = sf

        // PerformGridToggle (height 22, the word)
        let dynamic = deck.gridDynamic && deck.hasDynamicGrid
        let gridReason: String? = !deck.loaded ? L("light.deck.loadFirst", en: "Load a track first") : (deck.hasDynamicGrid || deck.gridDynamic ? nil : PerfS.gridNoDynamic)
        let poor: Double? = deck.loaded && d < m.poorStaticFit.count ? m.poorStaticFit[d] : nil
        var g = PKKey.Face(title: dynamic ? PerfS.gridDynamic : PerfS.gridStatic, lit: dynamic,
                           color: dynamic && deck.gridUnsure ? PKColor.violet : PKColor.cyan, height: 22, dimmed: poor != nil && !dynamic)
        g.enabled = gridReason == nil
        if g.title != grid.face.title { needsLayout = true }
        grid.face = g
        grid.reason = gridReason
        grid.help = (poor.map { PerfS.gridStaticPoor($0, showing: !dynamic) + "\n" } ?? "") + PerfS.gridHelp + (dynamic && deck.gridUnsure ? "\n" + PerfS.gridUnsureHelp : "")
        tempoHelp = L("light.deck.tempo.help", en: "Tempo ±{r}% (double-click the Perform fader to reset)", ["r": Int(deck.pitchRange)])
        if let tempo, tempo.toolTip != tempoHelp { tempo.toolTip = tempoHelp }
        titleHit.toolTip = id == nil ? nil : titleText
    }

    override func layout() {
        super.layout()
        let b = bounds
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dropBG.frame = b
        CATransaction.commit()
        let x0 = Tokens.s3, w = b.width - 2 * Tokens.s3
        // header (HStack spacing 8, centred in 20 / 30 pt); the stack centred in the cell, 6 pt from the top at least
        let hh: CGFloat = compact ? 20 : 30
        var y: CGFloat = max(6, (b.height - (hh + 4 + (compact ? 20 : 24) + 4 + cue.idealHeight)) / 2)
        let lt = letter.ideal
        letter.place(in: CGRect(x: x0, y: y + (hh - lt.height) / 2, width: lt.width, height: lt.height))
        var r = x0 + w
        strip.trackIDChanged = { [weak self] in self?.needsLayout = true }
        let ss = strip.size
        show(strip, ss.width > 0)
        if ss.width > 0 {
            r -= ss.width
            place(strip, CGRect(x: r, y: y + ((hh - ss.height) / 2).rounded(.toNearestOrEven), width: ss.width, height: ss.height))
            r -= Tokens.s2
        }
        // the BPM readout (PerformLiveReadout: the Text's box; the label 4 pt wider and 2 pt higher)
        let f = LiveFont.mono(12)
        let bw = PKFont.liveWidth(bpmSample, f), bh = PKFont.lineHeight(LiveFont.mono(12))
        r -= bw
        place(bpm, CGRect(x: r - 2, y: y + ((hh - bh) / 2).rounded(.toNearestOrEven) - 2, width: bw + 4, height: bh))
        r -= Tokens.s2
        let tx = x0 + lt.width + Tokens.s2
        let tw = max(0, r - tx)
        let th = title.ideal.height
        if compact {
            show(artist, false)
            title.place(in: CGRect(x: tx, y: y + (hh - th) / 2, width: tw, height: th))
        } else {
            show(artist, true)
            let ah = artist.ideal.height
            let top = y + (hh - th - ah) / 2
            title.place(in: CGRect(x: tx, y: top, width: tw, height: th))
            artist.place(in: CGRect(x: tx, y: top + th, width: tw, height: ah))
        }
        place(titleHit, CGRect(x: tx, y: y, width: tw, height: hh))
        y += hh + 4
        // overview
        let oh: CGFloat = compact ? 20 : 24
        place(overview, CGRect(x: x0, y: y, width: w, height: oh))
        y += oh + 4
        // controls (HStack spacing 6, centred on the hero keys' 26 pt)
        let rowH = cue.idealHeight
        func cy(_ h: CGFloat) -> CGFloat { y + ((rowH - h) / 2).rounded(.toNearestOrEven) }
        var x = x0
        for k in [cue, play, sync, grid] {
            let kw = Self.keyWidth(k)
            place(k, CGRect(x: x, y: cy(k.idealHeight), width: kw, height: k.idealHeight))
            x += kw + 6
        }
        place(left, CGRect(x: x, y: cy(14), width: 40, height: 14))
        x += 40 + 6
        // right side: [Tempo label · slider] · Vol label · slider (sliders up to their widest, the spacer takes the rest)
        let sh = LightSlider.height
        let vl = CGSize(width: volLabel.trackedWidth, height: volLabel.ideal.height), tl = CGSize(width: tempoLabel.trackedWidth, height: tempoLabel.ideal.height)
        var avail = x0 + w - x - 2 - 6   // the spacer's minimum and its spacing
        avail -= vl.width + 6 + 6
        show(tempoLabel, !compact)
        if let tempo { show(tempo, !compact) }
        var tw2: CGFloat = 0, vw: CGFloat = 0
        if compact {
            vw = min(80, max(44, avail))
        } else {
            avail -= tl.width + 6 + 6
            if avail >= 170 { tw2 = 90; vw = 80 } else { let e = max(0, avail - 94); tw2 = 50 + e / 2; vw = 44 + e / 2 }
        }
        var rx = x0 + w - vw
        placeAligned(vol, CGRect(x: rx, y: cy(sh), width: vw, height: sh))
        rx -= 6 + vl.width
        volLabel.place(in: CGRect(x: rx, y: cy(vl.height), width: vl.width, height: vl.height))
        if !compact {
            rx -= 6 + tw2
            placeAligned(makeTempo(), CGRect(x: rx, y: cy(sh), width: tw2, height: sh))
            rx -= 6 + tl.width
            tempoLabel.place(in: CGRect(x: rx, y: cy(tl.height), width: tl.width, height: tl.height))
        }
    }

    /// A key's width as SwiftUI lays it out: the title's tracking after its last glyph included.
    static func keyWidth(_ k: PKKey) -> CGFloat {
        let f = k.face
        guard !f.title.isEmpty else { return k.idealWidth }
        if f.hero { return max(f.width ?? 44, PKKey.labelWidth(f) + 1 + 16) }
        if f.width != nil { return k.idealWidth }
        return PKKey.width(f) + 1
    }

    // MARK: drop a track / drag the title out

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

    fileprivate func startTitleDrag(_ e: NSEvent, from v: NSView) {
        guard let id = model.trackIDs[d] else { return }
        let item = NSDraggingItem(pasteboardWriter: TrackDrag.pasteboardItem(ids: [id], titles: title.stringValue))
        let img = NSImage(size: CGSize(width: max(title.frame.width, 40), height: 18), flipped: false) { [title] r in
            PKDraw.text(title.stringValue, PKFont.body(12, .semibold), color: PKColor.hi, x: 0, midY: r.midY); return true
        }
        let p = v.convert(e.locationInWindow, from: nil)
        item.setDraggingFrame(CGRect(x: p.x - 10, y: p.y - 9, width: img.size.width, height: 18), contents: img)
        v.beginDraggingSession(with: [item], event: e, source: PKDragSource.shared)
    }
}

/// The title block: drag the deck's track out.
@MainActor final class LightTitleHit: PKView {
    weak var owner: LightMiniDeckView?
    private var down: NSEvent?
    override func mouseDown(with e: NSEvent) { down = e }
    override func mouseDragged(with e: NSEvent) {
        guard let d = down else { return }
        let a = d.locationInWindow, b = e.locationInWindow
        if hypot(a.x - b.x, a.y - b.y) > 3 { down = nil; owner?.startTitleDrag(d, from: self) }
    }
    override func mouseUp(with e: NSEvent) { down = nil }
}

// MARK: - sliders

/// The look of SwiftUI's `Slider` (`.controlSize(.mini)` / `.small`) on this dark UI, drawn with two layers and driven
/// by the frame loop. [aklight2] Not an NSSlider: the first NSSlider in a process costs ~90 ms (its artwork), which
/// no prewarm pass may take. Measured from the native one: track 3 pt (mini) / 4 pt (small) #43464C the full width,
/// a white knob 13 / 16 pt across, its centre travelling between the ends less its radius; no value fill shows.
@MainActor final class LightFaderView: PKView, PerformFrameSink {
    var get: () -> Double = { 0 }
    var set: (Double) -> Void = { _ in }
    var defaultValue: Double?
    var reset = PerformReset.always
    var minValue = 0.0 { didSet { place() } }
    var maxValue = 1.0 { didSet { place() } }
    private(set) var doubleValue = 0.0
    let small: Bool
    private let track = CALayer()
    private let knob = CALayer()
    private var dragging = false

    private var knobD: CGFloat { small ? 16 : 13 }
    private var trackH: CGFloat { small ? 4 : 3 }

    init(small: Bool) {
        self.small = small
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        track.backgroundColor = NSColor(srgbRed: 0x43 / 255, green: 0x46 / 255, blue: 0x4c / 255, alpha: 1).cgColor
        knob.backgroundColor = NSColor.white.cgColor
        knob.shadowColor = NSColor.black.cgColor
        knob.shadowOpacity = 0.35
        knob.shadowRadius = 1
        knob.shadowOffset = CGSize(width: 0, height: 0.5)
        for l in [track, knob] {
            l.actions = ["position": NSNull(), "bounds": NSNull(), "frame": NSNull()]
            layer?.addSublayer(l)
        }
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { PerformModel.shared.addSink(self); render(PerformModel.shared) } else { PerformModel.shared.removeSink(self) }
    }
    func render(_ m: PerformModel) {
        guard !dragging else { return }
        let v = get()
        if v != doubleValue { doubleValue = v; place() }
    }
    override func layout() { super.layout(); place() }
    private var span: CGFloat { max(0, bounds.width - knobD) }
    private var fraction: CGFloat { maxValue > minValue ? CGFloat((min(max(doubleValue, minValue), maxValue) - minValue) / (maxValue - minValue)) : 0 }
    private func place() {
        let b = bounds
        CATransaction.begin(); CATransaction.setDisableActions(true)
        track.frame = CGRect(x: 0, y: (b.height - trackH) / 2, width: b.width, height: trackH)
        track.cornerRadius = trackH / 2
        knob.frame = CGRect(x: fraction * span, y: (b.height - knobD) / 2, width: knobD, height: knobD)
        knob.cornerRadius = knobD / 2
        CATransaction.commit()
        setAccessibilityValue(doubleValue)
    }
    private func value(atKnobX x: CGFloat) -> Double {
        let f = span > 0 ? Double(min(max(x / span, 0), 1)) : 0
        return minValue + f * (maxValue - minValue)
    }
    private func setValue(_ v: Double) { doubleValue = v; place(); set(v) }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    private var hand = PerformHand()
    private var before = 0.0
    override func mouseDown(with e: NSEvent) {
        before = doubleValue
        let p = convert(e.locationInWindow, from: nil)
        let kx = fraction * span
        // on the knob: drag from where it was taken; on the track: the knob jumps there (NSSlider)
        let place = e.clickCount != 2 && (p.x < kx || p.x > kx + knobD)
        if place { setValue(value(atKnobX: p.x - knobD / 2)) }
        hand.begin(Double(fraction), at: Double(p.x), clicks: defaultValue == nil ? 1 : e.clickCount, fine: e.modifierFlags.contains(.shift),
                   placed: place && reset != .always)   // (the tempo still goes back to 0 from anywhere)
        dragging = true
        PerformHold.follow(self, active: { dragging }, drag: { mouseDragged(with: $0) }, end: { how in   // [r37]
            if how == .cancelled { setValue(before) }
            letGo()
        })
    }
    override func mouseDragged(with e: NSEvent) {
        let x = Double(convert(e.locationInWindow, from: nil).x)
        guard dragging, let f = hand.move(to: x, now: Double(fraction), per: Double(max(span, 1)), fine: e.modifierFlags.contains(.shift)) else { return }
        setValue(minValue + f * (maxValue - minValue))
    }
    override func mouseUp(with e: NSEvent) { letGo() }
    private func letGo() {
        guard dragging else { return }
        dragging = false
        if hand.end(), let d = defaultValue, reset.allows(from: Double(fraction), to: (d - minValue) / (maxValue - minValue)) { setValue(d) }
    }
    override func accessibilityPerformIncrement() -> Bool { setValue(min(maxValue, doubleValue + (maxValue - minValue) / 20)); return true }
    override func accessibilityPerformDecrement() -> Bool { setValue(max(minValue, doubleValue - (maxValue - minValue) / 20)); return true }
}

@MainActor enum LightSlider {
    static func make(tint: NSColor, size: NSControl.ControlSize = .mini) -> LightFaderView {
        LightFaderView(small: size == .small)
    }
    /// The box SwiftUI gave the mini / small slider (the knob centred in it).
    static let height: CGFloat = 15
    static let smallHeight: CGFloat = 19
}

// MARK: - deck strip (role tag · show state · rig colours)

/// The deck header's lights strip (`LightDeckStrip`) in AppKit: the role tag (LEAD / BLEND / LAYER menu), what the
/// lights do for this deck (SCRIPT / GENERATED / AUTOLOOP; click opens its show on Lighting) and, while Lighting is
/// on, the rig's live colours. Nothing while there is no track or no light for it.
@MainActor final class LightDeckStripView: PKView {
    let deck: Int
    let compact: Bool
    private let ctx: LightRegionContext
    private let role: LightRoleTagView
    private let button = LightStripButton()
    private let rig = LightRigStripView(frame: .zero)
    private var obs: PKObservation?
    private(set) var size: CGSize = .zero
    var trackID: String? { didSet { if trackID != oldValue { refreshSoon() } } }
    var trackIDChanged: () -> Void = {}

    init(deck: Int, compact: Bool, ctx: LightRegionContext) {
        self.deck = deck; self.compact = compact; self.ctx = ctx
        role = LightRoleTagView(deck: deck)
        super.init(frame: .zero)
        rig.deck = deck
        addSubview(role); addSubview(button); button.addSubview(rig)
        button.action = { [weak self] in
            guard let self, let id = self.trackID else { return }
            LightModel.shared.selectedID = id
            self.ctx.router?.go(.lighting)
        }
        role.onResize = { [weak self] in self?.relayout() }
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private var queued = false
    private func refreshSoon() {
        guard !queued else { return }
        queued = true
        PKObservation.next { [weak self] in self?.queued = false; self?.refresh() }
    }

    private func refresh() {
        let m = LightModel.shared
        guard let id = trackID, m.isOn || m.shows[id] != nil else {
            button.face = nil
            relayout()
            return
        }
        let label: String = {
            if m.isOn, m.deckLight.indices.contains(deck), m.deckLight[deck] == .autoloop { return L("light.deck.auto", en: "AUTOLOOP") }
            switch m.shows[id] {
            case .soundswitch: return L("light.deck.ss", en: "SCRIPT")
            case .generated, .other: return L("light.deck.gen", en: "GENERATED")
            case nil: return L("light.deck.auto", en: "AUTOLOOP")
            }
        }()
        let color: NSColor = {
            switch m.shows[id] {
            case .soundswitch: return PKColor.cyan
            case .generated, .other: return PKColor.violet
            case nil: return PKColor.muted
            }
        }()
        let s = LightNames.state(m.shows[id], available: m.ssAvailable.contains(id))
        button.face = LightStripButton.Face(text: label, color: color, rig: m.isOn, rigWidth: compact ? 44 : 60)
        button.toolTip = L("light.deck.help", en: "Lights for this deck: {s}. Click to open its show.", ["s": s])
        button.setAccessibilityLabel(label)
        button.setAccessibilityHelp(button.toolTip)
        relayout()
    }

    private func relayout() {
        let bs = button.face == nil ? .zero : button.size
        let rs = button.face == nil ? .zero : role.size
        show(role, rs.width > 0); show(button, bs.width > 0)
        let w = bs.width == 0 ? 0 : (rs.width > 0 ? rs.width + 4 : 0) + bs.width
        let new = CGSize(width: w, height: bs.width == 0 ? 0 : max(bs.height, rs.height))
        if new != size { size = new; trackIDChanged(); superview?.needsLayout = true }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        // HStack(alignment: .top, spacing: 4)
        var x: CGFloat = 0
        if !role.isHidden { place(role, CGRect(x: 0, y: 0, width: role.size.width, height: role.size.height)); x = role.size.width + 4 }
        if !button.isHidden { place(button, CGRect(x: x, y: 0, width: button.size.width, height: button.size.height)) }
        let f = button.rigFrame
        if rig.frame != f { rig.frame = f }
        rig.isHidden = button.face?.rig != true
    }
}

/// The SCRIPT / GENERATED / AUTOLOOP button (icon + label, the rig strip under it, right-aligned).
@MainActor final class LightStripButton: PKView {
    struct Face: Equatable { var text: String; var color: NSColor; var rig: Bool; var rigWidth: CGFloat }
    var face: Face? { didSet { if face != oldValue { needsDisplay = true } } }
    var action: () -> Void = {}
    private let font = PKFont.label(8.5)

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    private var lineW: CGFloat {
        guard let f = face else { return 0 }
        return (PKFont.symbol("light.beacon.max.fill", 8, .regular)?.size.width ?? 8) + 3 + PKFont.width(f.text, font, kern: 0.8) + 0.8
    }
    private var lineH: CGFloat { PKFont.lineHeight(font) }
    var size: CGSize {
        guard let f = face else { return .zero }
        let w = max(lineW, f.rig ? f.rigWidth : 0)
        return CGSize(width: ceil(w), height: lineH + (f.rig ? 2 + 6 : 0))
    }
    var rigFrame: CGRect {
        guard let f = face, f.rig else { return .zero }
        return CGRect(x: size.width - f.rigWidth, y: lineH + 2, width: f.rigWidth, height: 6)
    }

    override func draw(_ r: NSRect) {
        guard let f = face else { return }
        let x = bounds.width - lineW
        let img = PKFont.symbol("light.beacon.max.fill", 8, .regular)
        let iw = img?.size.width ?? 8
        PKDraw.symbol("light.beacon.max.fill", 8, .regular, color: f.color, center: CGPoint(x: x + iw / 2, y: lineH / 2))
        PKDraw.text(f.text, font, color: f.color, kern: 0.8, x: x + iw + 3, midY: lineH / 2)
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { action() } }
    override func accessibilityPerformPress() -> Bool { action(); return true }
}

/// The deck's lights role tag (`LightRoleMenu`): LEAD / BLEND / LAYER / HELD in the tint, a pin when held, "*" when
/// overridden; click opens the role menu (built when it opens). Reads the 4 Hz mix state in its own observation
/// scope and redraws only when what it shows changed.
@MainActor final class LightRoleTagView: PKView {
    let deck: Int
    private var face: LightRoleFace?
    private var obs: PKObservation?
    private(set) var size: CGSize = .zero
    var onResize: () -> Void = {}
    private let font = PKFont.label(8.5)

    init(deck: Int) {
        self.deck = deck
        super.init(frame: .zero)
        setAccessibilityElement(true)
        setAccessibilityRole(.popUpButton)
        read()
        obs = PKObservation { [weak self] in self?.read() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func read() {
        let m = LightModel.shared
        let s = m.mix
        let f: LightRoleFace? = m.isOn && s.mode == .auto && s.roles.indices.contains(deck)
            ? LightRoleFace(role: s.roles[deck], tag: LightMixText.tag(s, deck), held: s.hold == deck, choice: s.choices[deck]) : nil
        guard f != face else { return }
        face = f
        needsDisplay = true
        let new = f.map { CGSize(width: ceil(contentWidth($0)) + 8, height: 13) } ?? .zero
        if let f {
            toolTip = help(f.role)
            setAccessibilityLabel(f.tag ?? "·")
            setAccessibilityHelp(toolTip)
        }
        if new != size { size = new; onResize() }
    }

    private func contentWidth(_ f: LightRoleFace) -> CGFloat {
        var w = PKFont.width(f.tag ?? "·", font, kern: 0.8) + 0.8
        if f.held { w += (PKFont.symbol("pin.fill", 7, .regular)?.size.width ?? 6) + 2 }
        if f.choice != .auto { w += 2 + PKFont.width("*", font) }
        return w
    }

    override func draw(_ r: NSRect) {
        guard let f = face else { return }
        var x: CGFloat = 4
        let mid = bounds.midY
        if f.held, let img = PKFont.symbol("pin.fill", 7, .regular) {
            PKDraw.symbol("pin.fill", 7, .regular, color: PKColor.sign, center: CGPoint(x: x + img.size.width / 2, y: mid))
            x += img.size.width + 2
        }
        let t = f.tag ?? "·"
        PKDraw.text(t, font, color: PKColor.sign, kern: 0.8, x: x, midY: mid)
        x += PKFont.width(t, font, kern: 0.8) + 0.8 + 2
        if f.choice != .auto { PKDraw.text("*", font, color: PKColor.sign, x: x, midY: mid) }
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { open() }
    override func accessibilityPerformPress() -> Bool { open(); return true }

    private func open() {
        guard let face else { return }
        let m = LightModel.shared, deck = deck
        let menu = NSMenu(); menu.autoenablesItems = false
        menu.addItem(LMenu.header(L("light.mix.role", en: "This deck in the lights")))
        for (c, t) in [(Lighting.RoleChoice.auto, LightMixText.auto), (.primary, LightMixText.primary), (.layer, LightMixText.layerChoice), (.off, LightMixText.offChoice)] {
            menu.addItem(LMenu.item(t, checked: face.choice == c) { m.setRole(deck, c) })
        }
        menu.addItem(LMenu.divider)
        menu.addItem(face.held ? LMenu.item(LightMixText.release) { m.setHold(nil) } : LMenu.item(LightMixText.holdOn(deck)) { m.setHold(deck) })
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 2), in: self)
    }

    private func help(_ role: Lighting.MixRole) -> String {
        let what: String
        switch role {
        case .lead: what = L("light.mix.help.lead", en: "This deck leads the lights: its colors, sections, builds and drops.")
        case .second: what = L("light.mix.help.second", en: "Blending in: its show is on part of the rig. It takes the lead when its bass takes over.")
        case .layer: what = L("light.mix.help.layer", en: "Layer: adds pulses on top in the lead's colors, never takes the lead.")
        case .off: what = L("light.mix.help.off", en: "Not in the lights: you can't hear this deck (fader down, cut or stopped).")
        }
        return what + " " + L("light.mix.help.click", en: "Click to choose its role or hold the lights on it.")
    }
}
