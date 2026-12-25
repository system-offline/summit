import AppKit
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] Perform's header, alert and zoom buttons in AppKit (were SwiftUI islands: a 2 ⇄ 4 switch re-ran ~25 bodies
// in them). The record controls stay a SwiftUI island (Recording's area, popover-backed).

// MARK: - lazy tooltips

/// A tooltip computed when it shows (the output tooltip reads the engine load: refreshing it on every change would
/// make the header follow a value that ticks).
@MainActor class PKTipView: PKView, NSViewToolTipOwner {
    nonisolated func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData data: UnsafeMutableRawPointer?) -> String {
        MainActor.assumeIsolated { tip?() ?? "" }
    }
    var tip: (() -> String)? { didSet { retip() } }
    /// [int] A click (the output status opens the Audio output menu, as the SwiftUI header did in release 28).
    var onClick: (() -> Void)?
    override func mouseDown(with e: NSEvent) { if let onClick { onClick() } else { super.mouseDown(with: e) } }
    override func accessibilityPerformPress() -> Bool { guard let onClick else { return false }; onClick(); return true }
    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed, tip != nil { retip() }
    }
    private func retip() {
        removeAllToolTips()
        if tip != nil { addTip(bounds) }
    }
}

// MARK: - LED

@MainActor enum PKLED {
    /// `PerformLED`: a 7 pt dot, green with a glow when on, red when busy, faint when off.
    static func draw(center c: CGPoint, on: Bool, busy: Bool) {
        let r = CGRect(x: c.x - 3.5, y: c.y - 3.5, width: 7, height: 7)
        NSGraphicsContext.saveGraphicsState()
        if on { let s = NSShadow(); s.shadowColor = PKColor.green.withAlphaComponent(0.8); s.shadowBlurRadius = 4; s.shadowOffset = .zero; s.set() }
        (busy ? PKColor.danger : on ? PKColor.green : PKColor.faint.withAlphaComponent(0.6)).setFill()
        NSBezierPath(ovalIn: r).fill()
        NSGraphicsContext.restoreGraphicsState()
    }
}

// MARK: - flat button (SummitUI FlatButton / FlatButtonStyle)

@MainActor final class PKFlatButton: PKView {
    var kind: FlatKind { didSet { if kind != oldValue { restyle() } } }
    var active = false { didSet { if active != oldValue { restyle() } } }
    var title = "" { didSet { if title != oldValue { needsDisplay = true; setAccessibilityLabel(title.isEmpty ? help : title) } } }
    var icon: String? { didSet { if icon != oldValue { needsDisplay = true } } }
    /// A `PerformLED` before the title (the controller button).
    var led: (on: Bool, busy: Bool)? { didSet { if led?.on != oldValue?.on || led?.busy != oldValue?.busy || (led == nil) != (oldValue == nil) { needsDisplay = true } } }
    var help = "" { didSet { if help != oldValue { toolTip = help; setAccessibilityHelp(help); if title.isEmpty { setAccessibilityLabel(help) } } } }
    var action: () -> Void
    let compact: Bool
    /// `.disabled`: 40 %, no clicks.
    var enabled = true { didSet { if enabled != oldValue { alphaValue = enabled ? 1 : 0.4; setAccessibilityEnabled(enabled); if !enabled { hover = false } } } }
    private var hover = false { didSet { if hover != oldValue { restyle(animated: true) } } }
    private var pressed = false { didSet { if pressed != oldValue { restyle() } } }

    init(_ title: String, icon: String? = nil, kind: FlatKind, compact: Bool = true, action: @escaping () -> Void) {
        self.title = title; self.icon = icon; self.kind = kind; self.compact = compact; self.action = action
        super.init(frame: .zero); keepsContents = true
        layer?.cornerRadius = 0
        layer?.borderWidth = 1
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(title)
        restyle()
    }
    required init?(coder: NSCoder) { fatalError() }

    private var font: NSFont { PKFont.label(compact ? 10 : 11) }
    private var kern: CGFloat { compact ? 1.0 : 1.6 }
    private var pad: CGFloat { compact ? 8 : 12 }
    private var iconSize: CGFloat { compact ? 9 : 10.5 }
    var idealHeight: CGFloat { compact ? 22 : 28 }
    private var parts: [CGFloat] {
        var p: [CGFloat] = []
        if led != nil { p.append(7) }
        if let i = icon, let img = PKFont.symbol(i, iconSize) { p.append(img.size.width) }
        if !title.isEmpty { p.append(PKFont.width(title.uppercased(), font, kern: kern)) }
        return p
    }
    var idealWidth: CGFloat { let p = parts; return p.reduce(0, +) + CGFloat(max(p.count - 1, 0)) * 6 + 2 * pad }

    private var fg: NSColor {
        switch kind {
        case .primary: return .white
        case .danger: return PKColor.danger
        case .ghost: return active || hover ? PKColor.hi : PKColor.muted
        case .outline: return active || hover ? PKColor.hi : PKColor.tube
        }
    }
    private var fill: NSColor {
        switch kind {
        case .primary: return pressed ? PKColor.sign.withAlphaComponent(0.7) : hover ? PKColor.sign.withAlphaComponent(0.85) : PKColor.sign
        case .danger: return hover || pressed ? PKColor.danger.withAlphaComponent(0.2) : .clear
        case .ghost: return pressed ? PKColor.tint(0.1) : hover ? PKColor.tint(0.06) : .clear
        case .outline:
            if active { return PKColor.sign.withAlphaComponent(pressed ? 0.34 : 0.24) }
            return pressed ? PKColor.tube.withAlphaComponent(0.16) : hover ? PKColor.tube.withAlphaComponent(0.1) : .clear
        }
    }
    private var border: NSColor {
        switch kind {
        case .primary, .ghost: return .clear
        case .danger: return PKColor.danger.withAlphaComponent(0.6)
        case .outline: return active ? PKColor.sign : PKColor.tube.withAlphaComponent(hover ? 0.6 : 0.32)
        }
    }
    /// Back and edge on the layer (`Tokens.quick` ease-out on hover, like the style's animation).
    private func restyle(animated: Bool = false) {
        guard let l = layer else { return }
        let bg = fill.cgColor, bc = border.cgColor
        if animated {
            for (k, from, to) in [("backgroundColor", l.backgroundColor, bg), ("borderColor", l.borderColor, bc)] {
                let a = CABasicAnimation(keyPath: k)
                a.fromValue = from; a.toValue = to; a.duration = 0.12
                a.timingFunction = CAMediaTimingFunction(name: .easeOut)
                l.add(a, forKey: k)
            }
        }
        l.backgroundColor = bg
        l.borderColor = bc
        needsDisplay = true
    }

    override func draw(_ r: NSRect) {
        let p = parts
        let w = p.reduce(0, +) + CGFloat(max(p.count - 1, 0)) * 6
        var x = ((bounds.width - w) / 2).rounded()
        let mid = bounds.midY
        if let l = led { PKLED.draw(center: CGPoint(x: x + 3.5, y: mid), on: l.on, busy: l.busy); x += 7 + 6 }
        if let i = icon, let img = PKFont.symbol(i, iconSize) {
            PKDraw.symbol(i, iconSize, .semibold, color: fg, center: CGPoint(x: x + img.size.width / 2, y: mid)); x += img.size.width + 6
        }
        if !title.isEmpty { PKDraw.text(title.uppercased(), font, color: fg, kern: kern, x: x, midY: mid) }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) { if enabled { pressed = true } }
    override func mouseDragged(with e: NSEvent) { if enabled { pressed = bounds.contains(convert(e.locationInWindow, from: nil)) } }
    override func mouseUp(with e: NSEvent) {
        let inside = bounds.contains(convert(e.locationInWindow, from: nil))
        pressed = false
        if inside && enabled { action() }
    }
    override func accessibilityPerformPress() -> Bool { if enabled { action() }; return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { if enabled { hover = true } }
    override func mouseExited(with e: NSEvent) { hover = false }
}

// MARK: - header

/// The header: page hint, record controls (island), 2 | 4 decks, sound output, controller panel, playlists, audio.
@MainActor final class PKHeaderView: PKView {
    let model: PerformModel
    let ui: PerformScreenUI
    private let hint = PKLabel(PerfS.pageHint, font: PKFont.body(11.5), color: PKColor.muted)
    private let rec: PKIsland
    /// [swperf] The record controls' size as laid out: the island measured itself before the time and level were in, so the
    /// recordings button slid onto the 2 | 4 switch while recording.
    private(set) var recSize: CGSize? { didSet { if recSize != oldValue { needsLayout = true } } }
    var recFrames: (rec: CGRect, decks: CGRect) { (rec.frame, decks.frame) }
    private let turn = RowStage.Turn()
    private let decks = PKSegmented(PerformModel.deckCounts.map(String.init), compact: true)
    private let views = PKViewSwitch()   // [ctlview] FLX10 | FULL
    private var deckOptions = PerformModel.deckCounts
    private let status = PKTipView()
    private let statusText = PKLabel("", font: PKFont.body(11), color: PKColor.muted)
    private let statusLED = PKLEDView()
    private let statusChevron = PKLabel("⌄", font: PKFont.body(9), color: PKColor.faint)   // [audioout] it's a menu
    private let ctl: PKFlatButton
    /// [sampler] Shows / hides the sampler strip.
    private let samplerKey: PKFlatButton
    /// The strip is closed and a pad still sounds: says so, and stops it. Left of the rest, so nothing there moves.
    private let samplerStop = PKFlatButton(SamplerS.stopClosed, icon: "stop.fill", kind: .outline) { SamplerModel.shared.stopAll() }
    private var showStop = false
    private let sideIcon: PKIconButton
    private let sideFlat: PKFlatButton
    private let audio: PKFlatButton
    /// [mixfocus] External/Internal mixer toggle, scrolling waveforms, full-height browse, and Mix focus.
    private let controlsKey = PKFlatButton(FocusS.extMixer, icon: "slider.horizontal.3", kind: .outline) { PerformFocus.shared.toggleControls() }
    private let lanesKey = PKFlatButton(FocusS.lanes, icon: "waveform", kind: .ghost) { PerformFocus.shared.toggleLanes() }
    private let browseKey = PKFlatButton(FocusS.browse, icon: "list.bullet", kind: .ghost) { PerformFocus.shared.toggleBrowse() }
    private let focusKey = PKFlatButton(FocusS.mix, icon: "arrow.up.left.and.arrow.down.right", kind: .ghost) { PerformFocus.shared.toggleMix() }
    private var showHint = true
    private var obs: PKObservation?
    private var narrow = false
    private var showSide = true
    private var showStatusText = true

    init(model: PerformModel, ui: PerformScreenUI, state: PKScreenState) {
        self.model = model; self.ui = ui
        weak var me: PKHeaderView?
        rec = state.island(PKRecSlot(ui: ui) { s in me?.recSize = s })
        ctl = PKFlatButton("", kind: .outline) { }
        samplerKey = PKFlatButton(SamplerS.title, icon: "square.grid.4x3.fill", kind: .ghost) { CtlPads.shared.toggleStrip() }
        sideIcon = PKIconButton("sidebar.left", size: 11, help: PerfS.sidebarHelp) { }
        sideFlat = PKFlatButton(PerfS.showPlaylists, icon: "sidebar.left", kind: .ghost) { }
        audio = PKFlatButton("", kind: .primary) { }
        super.init(frame: .zero)
        me = self
        layer?.backgroundColor = PKColor.bg.cgColor
        layerContentsRedrawPolicy = .never
        hint.truncates = true
        hint.toolTip = PerfS.pageHintHelp
        hint.passThrough = false
        rec.onResize = { [weak self] in self?.needsLayout = true }
        decks.toolTip = PerfS.decksHelp
        decks.setAccessibilityLabel(PerfS.decksHelp)
        decks.onPick = { [weak model, weak me = self, turn] k in
            // [r36] The button answers in this frame, the decks (or the refusal) come in the next.
            turn.next {
                guard let model else { return }
                guard let me, me.deckOptions.indices.contains(k) else { return }
                model.setDeckCount(me.deckOptions[k])
                me.decks.selected = me.deckOptions.firstIndex(of: model.deckCount) ?? -1
            }
        }
        status.layerContentsRedrawPolicy = .never
        status.setAccessibilityElement(true)
        // [audioout] What's live ("DDJ-FLX10 · master 1–2 · phones 3–4"); click: the Audio output picker.
        status.setAccessibilityRole(.button)
        status.onClick = { [weak status] in AudioOutputMenu.show(AudioOutputModel.shared, under: status) }
        status.tip = { [weak model] in
            guard let model else { return "" }
            let o = model.output
            let dev = PerfS.deviceName(o.device) ?? PerfS.noSoundOutput
            return (o.fallback.map { $0 + "\n" } ?? "") + AudioOutS.help + "\n" + PerfS.outputHelp(dev, o.sampleRate, o.bufferFrames, o.load, o.loadMax)
        }
        status.uiAnchor("perform.audioOutput")
        status.addSubview(statusLED)
        status.addSubview(statusText)
        status.addSubview(statusChevron)
        ctl.help = PerfS.controllerButtonHelp
        ctl.action = { [weak self] in self?.setPanel(!(self?.panelOpen ?? false)) }
        let side = { withAnimation(Tokens.smooth) { PKPrefs.shared.side.toggle() } }   // [aklower] FastPrefs
        sideIcon.action = side
        sideFlat.action = side
        sideFlat.help = PerfS.sidebarHelp
        audio.action = { [weak self] in self?.audioPressed() }
        audio.uiAnchor("perform.audio")
        samplerKey.help = SamplerS.buttonHelp
        samplerKey.uiAnchor("perform.samplerKey")
        samplerStop.help = SamplerS.stopHelp
        samplerStop.active = true
        samplerStop.isHidden = true
        controlsKey.uiAnchor("perform.controlsKey"); focusKey.uiAnchor("perform.focusKey"); lanesKey.uiAnchor("perform.lanesKey"); browseKey.uiAnchor("perform.browseKey")
        for v in [hint, rec, views, decks, status, ctl, samplerKey, samplerStop, sideIcon, sideFlat, audio, controlsKey, focusKey, lanesKey, browseKey] as [NSView] { addSubview(v) }
        NotificationCenter.default.addObserver(self, selector: #selector(defaultsChanged), name: UserDefaults.didChangeNotification, object: UserDefaults.standard)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
    }

    /// [swperf] One stray click must not silence a set: while a deck plays, Stop audio asks ("Stop the music?") and only a
    /// second press within 3 s stops.
    private(set) var stopArmed = false
    private var disarm: Timer?
    func audioPressed() {
        guard model.audioOn else { arm(false); model.startAudio(); return }
        if stopArmed || !(model.decks.contains(where: { $0.playing }) || RecModel.shared.isRecording) { arm(false); model.stopAudio() } else { arm(true) }
    }
    private func arm(_ on: Bool) {
        disarm?.invalidate(); disarm = nil
        if on {
            let t = Timer(timeInterval: 3, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.arm(false) } }
            RunLoop.main.add(t, forMode: .common)
            disarm = t
        }
        if on != stopArmed { stopArmed = on; refresh() }
    }

    static var sideOpen: Bool { PKPrefs.shared.side }   // [aklower] FastPrefs (observable)
    private var panelChoice: PerformControllerPanelPref.Choice {
        PerformControllerPanelPref.Choice(rawValue: PKPrefs.shared.panel) ?? .auto
    }
    private var panelOpen: Bool {
        ui.panelOverride ?? PerformControllerPanelPref.isOpen(panelChoice, present: model.midi.connected || model.az?.live == true)
    }
    private func setPanel(_ open: Bool) {
        withAnimation(Tokens.smooth) {
            if ui.panelOverride != nil { ui.panelOverride = open }
            else { PKPrefs.shared.panel = (open ? PerformControllerPanelPref.Choice.open : .closed).rawValue }
        }
    }
    @objc nonisolated private func defaultsChanged() {   // [int] posted on the writer's thread
        if Thread.isMainThread { MainActor.assumeIsolated { self.refreshDefaults() } }
        else { DispatchQueue.main.async { MainActor.assumeIsolated { self.refreshDefaults() } } }
    }
    private var lastDefaults: (Bool, PerformControllerPanelPref.Choice)?
    private func refreshDefaults() {
        let d = (Self.sideOpen, panelChoice)
        if let l = lastDefaults, l == d { return }
        lastDefaults = d
        refresh()
    }

    private func refresh() {
        let n = ui.width < 1000
        let audioOn = model.audioOn
        let live = model.az?.live == true, connected = model.midi.connected
        let open = panelOpen
        let opts = CtlView.shared.now?.decks ?? PerformModel.deckCounts   // [ctlview]
        if opts != deckOptions { deckOptions = opts; decks.options = opts.map(String.init) }
        show(decks, opts.count > 1 || opts.first != model.deckCount)
        if !turn.pending { decks.selected = opts.firstIndex(of: model.deckCount) ?? -1 }
        // sound output
        let o = model.output
        let led = PerformOutputLED.state(audioOn: audioOn, device: o.device, error: o.error)
        statusLED.set(on: led.on, busy: led.busy)
        let dev = PerfS.deviceName(o.device) ?? PerfS.noSoundOutput
        let liveOut = AudioOutputLogic.status(device: o.device, masterPair: o.masterPair, phonesPair: o.phonesPair, fallback: o.fallback) ?? dev
        let text = audioOn ? liveOut : PerfS.audioOffStatus
        statusText.set(text, color: o.fallback != nil ? PKColor.danger : audioOn ? PKColor.muted : PKColor.faint)
        status.setAccessibilityLabel(AudioOutS.title)
        status.setAccessibilityValue(text)
        let st = !n || !audioOn
        // controller
        ctl.led = (live || connected, false)
        ctl.active = open
        ctl.icon = n ? "dial.medium" : nil
        ctl.title = n ? "" : live ? PerfS.azTitle : connected ? (model.midi.port ?? "DJControl") : PerfS.noController
        if n { ctl.setAccessibilityLabel(PerfS.controllerButtonHelp) }
        // playlists
        let side = Self.sideOpen
        sideIcon.active = side
        sideFlat.active = side
        let ss = !n || !open
        samplerKey.active = CtlPads.shared.strip
        samplerKey.title = n ? "" : SamplerS.title
        samplerStop.title = n ? "" : SamplerS.stopClosed
        let ring = SamplerModel.shared.sounding && !CtlPads.shared.strip
        if ring != showStop { showStop = ring; needsLayout = true }
        // [mixfocus]
        let pf = PerformFocus.shared, folded = pf.controlsHidden, mixOn = pf.mixOn, browseOn = pf.browseOn
        controlsKey.active = folded
        controlsKey.icon = folded ? "slider.horizontal.3" : "dial.low"
        controlsKey.help = FocusS.controlsHelp(hidden: folded)
        focusKey.active = mixOn
        focusKey.help = FocusS.mixHelp(on: mixOn)
        browseKey.active = browseOn
        browseKey.kind = browseOn ? .outline : .ghost
        browseKey.help = FocusS.browseHelp(on: browseOn)
        // The page hint teaches an empty screen; once a deck is loaded it gives its room to these keys' names.
        let teach = !(0..<model.deckCount).contains { model.decks[$0].loaded || model.loadingIDs[$0] != nil }
        let tight = n || squeezed || (teach && ui.width < 1400)
        tightByState = n || (teach && ui.width < 1400)
        controlsKey.title = tight ? "" : (folded ? FocusS.extMixer : FocusS.intMixer)
        focusKey.title = tight ? "" : FocusS.mix
        browseKey.title = tight ? "" : FocusS.browse
        let lanesOn = pf.lanesOn
        lanesKey.active = lanesOn
        lanesKey.help = FocusS.lanesHelp(on: lanesOn)
        lanesKey.title = tight ? "" : FocusS.lanes
        if teach != showHint { showHint = teach; needsLayout = true }
        // audio
        audio.title = n ? "" : audioOn ? PerfS.stopAudio : PerfS.startAudio
        audio.icon = audioOn ? "speaker.slash" : "speaker.wave.2"
        audio.kind = audioOn ? .outline : .primary
        audio.help = audioOn ? PerfS.stopAudioHelp : PerfS.startAudioHelp
        if stopArmed && audioOn { audio.title = RecModel.shared.isRecording ? PerfS.stopAudioRec : PerfS.stopAudioSure; audio.kind = .danger; audio.help = PerfS.stopAudioSureHelp }
        narrow = n; showSide = ss; showStatusText = st
        // re-laid out only when a width changed (the output state follows the engine; most changes are the load)
        let sig = [n ? 1 : 0, ss ? 1 : 0, st ? 1 : 0, controlsKey.idealWidth, focusKey.idealWidth, lanesKey.idealWidth, browseKey.idealWidth, ctl.idealWidth, samplerKey.idealWidth, audio.idealWidth, statusText.ideal.width, decks.isHidden ? 0 : decks.idealWidth, views.idealWidth]
        if sig != layoutSig { layoutSig = sig; needsLayout = true }
    }
    private var layoutSig: [CGFloat] = []
    /// [lanes] The view keys (Waves, Browse, Controls, Focus) drop their names when the bar is too full for them
    /// (e.g. "Stop sampler" showing), and take them back when there is room again.
    private var squeezed = false, tightByState = false, namedExtra: CGFloat = 0
    private func nameViewKeys(_ named: Bool) {
        let folded = PerformFocus.shared.controlsHidden
        controlsKey.title = named ? (folded ? FocusS.extMixer : FocusS.intMixer) : ""
        focusKey.title = named ? FocusS.mix : ""
        lanesKey.title = named ? FocusS.lanes : ""
        browseKey.title = named ? FocusS.browse : ""
    }
    private var viewKeysWidth: CGFloat { controlsKey.idealWidth + focusKey.idealWidth + lanesKey.idealWidth + browseKey.idealWidth }

    override func layout() {
        super.layout()
        var left = place()
        if !squeezed, !tightByState, left < Tokens.s3 {
            let w = viewKeysWidth
            squeezed = true; nameViewKeys(false); namedExtra = w - viewKeysWidth
            left = place()
        } else if squeezed, tightByState || left - namedExtra >= Tokens.s3 {
            squeezed = false
            if !tightByState { nameViewKeys(true); left = place() }
        }
    }
    /// Places everything from the right; returns the x left of the last key (below `Tokens.s3`: they don't fit).
    @discardableResult private func place() -> CGFloat {
        let W = bounds.width, H = bounds.height
        let sp = Tokens.s3
        var x = W - Tokens.s3
        func right(_ v: NSView, _ w: CGFloat, _ h: CGFloat) {
            x -= w
            place(v, CGRect(x: x, y: ((H - h) / 2).rounded(), width: w, height: h))
            x -= sp
        }
        right(audio, audio.idealWidth, audio.idealHeight)
        show(sideIcon, showSide && narrow)
        show(sideFlat, showSide && !narrow)
        if showSide {
            if narrow { right(sideIcon, sideIcon.ideal.width, sideIcon.ideal.height) } else { right(sideFlat, sideFlat.idealWidth, sideFlat.idealHeight) }
        }
        right(samplerKey, samplerKey.idealWidth, samplerKey.idealHeight)
        right(ctl, ctl.idealWidth, ctl.idealHeight)
        // status: LED · text (6 apart)
        show(statusText, showStatusText)
        let tw = showStatusText ? statusText.ideal : .zero
        let cw = statusChevron.ideal
        let sw = 7 + (showStatusText ? 6 + tw.width : 0) + 6 + cw.width
        let sh = max(7, tw.height, cw.height)
        right(status, sw, sh)
        status.place(statusLED, CGRect(x: 0, y: ((sh - 7) / 2).rounded(), width: 7, height: 7))
        if showStatusText { statusText.place(in: CGRect(x: 13, y: 0, width: tw.width, height: tw.height)) }
        statusChevron.place(in: CGRect(x: sw - cw.width, y: ((sh - cw.height) / 2).rounded(), width: cw.width, height: cw.height))
        if !decks.isHidden { right(decks, decks.idealWidth, decks.idealHeight) }
        right(views, views.idealWidth, views.idealHeight)
        right(focusKey, focusKey.idealWidth, focusKey.idealHeight)
        right(browseKey, browseKey.idealWidth, browseKey.idealHeight)
        right(controlsKey, controlsKey.idealWidth, controlsKey.idealHeight)
        right(lanesKey, lanesKey.idealWidth, lanesKey.idealHeight)
        let rf = recSize ?? rec.fit
        right(rec, rf.width, rf.height)
        show(samplerStop, showStop)
        if showStop { right(samplerStop, samplerStop.idealWidth, samplerStop.idealHeight) }
        let leftEdge = x + sp
        // the hint takes what is left (Spacer(minLength: s2) between it and the record controls)
        let avail = max(x - Tokens.s2 - sp - Tokens.s3, 0)
        let hi = hint.ideal
        hint.isHidden = !showHint || avail < hi.width   // whole or not at all
        hint.place(in: CGRect(x: Tokens.s3, y: ((H - hi.height) / 2).rounded(), width: min(hi.width, avail), height: hi.height))
        return leftEdge
    }
}

/// The LED as a view (the header's sound output).
@MainActor final class PKLEDView: PKView {
    private var on = false, busy = false
    func set(on: Bool, busy: Bool) { if on != self.on || busy != self.busy { self.on = on; self.busy = busy; needsDisplay = true } }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func draw(_ r: NSRect) { PKLED.draw(center: CGPoint(x: bounds.midX, y: bounds.midY), on: on, busy: busy) }
}

/// The record controls (Recording's area): an island, narrow below 1000 pt.
struct PKRecSlot: View {
    let ui: PerformScreenUI
    let onSize: (CGSize) -> Void
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        RecHeaderControls(narrow: ui.width < 1000)
            .onGeometryChange(for: CGSize.self, of: { $0.size }, action: { onSize($0) })
    }
}

// MARK: - alert

/// The alert under the header (engine / output / user errors); hidden when there is none.
@MainActor final class PKAlertView: PKView {
    let model: PerformModel
    private let text = NSTextField(wrappingLabelWithString: "")
    private let close: PKIconButton
    private var current: String?
    var onChange: () -> Void = {}

    init(model: PerformModel) {
        self.model = model
        close = PKIconButton("xmark", size: 10, help: PerfS.dismiss) { }
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        text.font = PKFont.body(12)
        text.textColor = PKColor.text
        text.maximumNumberOfLines = 2
        text.lineBreakMode = .byTruncatingTail
        text.cell?.truncatesLastVisibleLine = true
        text.isSelectable = false
        close.action = { [weak self] in
            guard let self, let a = self.current else { return }
            if self.model.userError == a { self.model.userError = nil } else { self.model.dismissedEngineError = self.model.output.error }
        }
        addSubview(text)
        addSubview(close)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Sets the message (nil hides); returns whether it changed.
    @discardableResult func set(_ a: String?) -> Bool {
        guard a != current else { return false }
        current = a
        text.stringValue = a ?? ""
        needsLayout = true
        return true
    }
    private static let iconSize: CGFloat = 13
    private var textX: CGFloat { Tokens.s3 + (PKFont.symbol("exclamationmark.triangle.fill", Self.iconSize, .regular)?.size.width ?? 15) + Tokens.s2 }
    private func textWidth(_ W: CGFloat) -> CGFloat { max(W - textX - Tokens.s2 - 8 - Tokens.s2 - close.ideal.width - Tokens.s3, 20) }
    /// The height at a width: ≥ 32, the text's one or two lines.
    func height(width W: CGFloat) -> CGFloat {
        guard current != nil else { return 0 }
        let th = text.cell?.cellSize(forBounds: CGRect(x: 0, y: 0, width: textWidth(W), height: 1000)).height ?? 16
        return max(32, ceil(th))
    }
    override func draw(_ r: NSRect) {
        PKColor.bg.setFill(); bounds.fill()
        PKColor.danger.withAlphaComponent(0.1).setFill(); bounds.fill(using: .sourceOver)
        if let img = PKFont.symbol("exclamationmark.triangle.fill", Self.iconSize, .regular) {
            PKDraw.symbol("exclamationmark.triangle.fill", Self.iconSize, .regular, color: PKColor.danger,
                          center: CGPoint(x: Tokens.s3 + img.size.width / 2, y: bounds.midY))
        }
    }
    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height
        let tw = textWidth(W)
        let th = ceil(text.cell?.cellSize(forBounds: CGRect(x: 0, y: 0, width: tw, height: 1000)).height ?? 16)
        place(text, CGRect(x: textX, y: ((H - th) / 2).rounded(), width: tw, height: th))
        let c = close.ideal
        place(close, CGRect(x: W - Tokens.s3 - c.width, y: ((H - c.height) / 2).rounded(), width: c.width, height: c.height))
    }
}

// MARK: - zoom buttons

/// The zoom lanes' buttons (bottom right of the strip): accents, zoom out / in (⌘− / ⌘= / ⌘+), vocal regions (⌥⌘V).
/// Keys only while Perform shows (a kept, hidden Perform must not take them).
@MainActor final class PKZoomButtons: PKView {
    let model: PerformModel
    let state: PKScreenState
    private let accents: PKIconButton
    private let out: PKIconButton
    private let zin: PKIconButton
    private let vocals: PKIconButton
    private var obs: PKObservation?

    init(model: PerformModel, state: PKScreenState) {
        self.model = model; self.state = state
        let acc = PerformAccentStore.shared.enabled
        accents = PKIconButton("burst.fill", size: 10, help: acc ? AMS.performHide : AMS.performShow) { }
        out = PKIconButton("minus.magnifyingglass", size: 10, help: PerfS.zoomOutHelp) { PerformWaveZoom.zoom(by: 1.5) }
        zin = PKIconButton("plus.magnifyingglass", size: 10, help: PerfS.zoomInHelp) { PerformWaveZoom.zoom(by: 1 / 1.5) }
        vocals = PKIconButton("music.mic", size: 10, help: nil) { VocalRegionStore.shared.toggle() }
        super.init(frame: .zero)
        layer?.backgroundColor = PKColor.bg.withAlphaComponent(0.85).cgColor
        layerContentsRedrawPolicy = .never
        accents.active = acc
        accents.action = { [weak self] in
            let on = !PerformAccentStore.shared.enabled
            PerformAccentStore.shared.setEnabled(on)
            self?.accents.active = on
            self?.accents.help = on ? AMS.performHide : AMS.performShow
        }
        vocals.setAccessibilityLabel(VRS.title)
        vocals.uiAnchor("perf.vocals")
        for v in [accents, out, zin, vocals] { addSubview(v) }
    }
    required init?(coder: NSCoder) { fatalError() }

    var ideal: CGSize { CGSize(width: 4 * 26, height: 24) }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
    }
    private func refresh() {
        let s = VocalRegionStore.shared
        vocals.active = s.enabled
        if state.shown, let core = state.app?.core.core { s.attach(core) }
        if state.shown { vocalHelp() } else { vocals.help = s.enabled ? VRS.hide : VRS.show }
    }
    /// The vocal button's tooltip lists each deck's vocal state (as PerformVocalToggle's did).
    private func vocalHelp() {
        let s = VocalRegionStore.shared
        var lines = [s.enabled ? VRS.hide : VRS.show]
        if s.enabled {
            for d in 0..<model.deckCount {
                guard let uid = model.trackIDs[d] else { continue }
                lines.append(VRS.deckLine(d, s.vocals(uid: uid), loading: s.isLoading(uid), failed: s.failed[uid]))
            }
            lines.append(VRS.legend)
        }
        vocals.help = lines.joined(separator: "\n")
    }

    override func layout() {
        super.layout()
        for (k, b) in [accents, out, zin, vocals].enumerated() { place(b, CGRect(x: CGFloat(k) * 26, y: 0, width: 26, height: 24)) }
    }

    // They lie on the last lane: zooming works over them too.
    override func scrollWheel(with e: NSEvent) { PerformWaveZoom.scroll(e) }
    override func magnify(with e: NSEvent) { PerformWaveZoom.pinch(e) }

    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard state.shown, !isHiddenOrVeiled else { return false }   // [int] akdecks shown + veil
        let f = e.modifierFlags.intersection(.deviceIndependentFlagsMask).intersection([.command, .option, .control, .shift])
        let c = e.charactersIgnoringModifiers ?? ""
        if f == [.command] && c == "-" { PerformWaveZoom.zoom(by: 1.5); return true }
        if (f == [.command] && c == "=") || (f.contains(.command) && !f.contains(.option) && !f.contains(.control) && c == "+") {
            PerformWaveZoom.zoom(by: 1 / 1.5); return true
        }
        if f == [.command, .option] && (c == "v" || c == "√" || e.keyCode == 9) { VocalRegionStore.shared.toggle(); return true }
        return false
    }
}
