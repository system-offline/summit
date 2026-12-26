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
    /// Tighter horizontal padding when the header narrows (keeps full text labels instead of stripping them).
    var tight = false { didSet { if tight != oldValue { needsDisplay = true } } }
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
    private var kern: CGFloat { tight ? 0.6 : compact ? 1.0 : 1.6 }
    private var pad: CGFloat { tight ? 6 : compact ? 8 : 12 }
    private var itemGap: CGFloat { tight ? 4 : 6 }
    private var iconSize: CGFloat { compact ? 9 : 10.5 }
    var idealHeight: CGFloat { compact ? 22 : 28 }
    private var parts: [CGFloat] {
        var p: [CGFloat] = []
        if led != nil { p.append(7) }
        if let i = icon, let img = PKFont.symbol(i, iconSize) { p.append(img.size.width) }
        if !title.isEmpty { p.append(PKFont.width(title.uppercased(), font, kern: kern)) }
        return p
    }
    var idealWidth: CGFloat { let p = parts; return p.reduce(0, +) + CGFloat(max(p.count - 1, 0)) * itemGap + 2 * pad }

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
        let gap = itemGap
        let w = p.reduce(0, +) + CGFloat(max(p.count - 1, 0)) * gap
        var x = ((bounds.width - w) / 2).rounded()
        let mid = bounds.midY
        if let l = led { PKLED.draw(center: CGPoint(x: x + 3.5, y: mid), on: l.on, busy: l.busy); x += 7 + gap }
        if let i = icon, let img = PKFont.symbol(i, iconSize) {
            PKDraw.symbol(i, iconSize, .semibold, color: fg, center: CGPoint(x: x + img.size.width / 2, y: mid)); x += img.size.width + gap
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

/// Perform's single top bar, partitioned into:
/// - Left: `[Sidebar]` | `LIVE` · `REC` (· `ECG` badge only on dropouts/issues) | `Audio Output ⌄`
/// - Right: `[2 | 4]` · `[View ⌄]` · `[Playlists]`
/// Secondary workspace toggles (`Controller`, `Sampler`, `Focus`, `Browse`, `Recordings`, `Pre-Gig Check`) live
/// inside `View ⌄`; `Stop audio` and `Audio Health` live inside `Audio Output ⌄`.
@MainActor final class PKHeaderView: PKView {
    let model: PerformModel
    let ui: PerformScreenUI
    private let state: PKScreenState
    private weak var shellState: ShellState?
    private let sidebarToggle: PKFlatButton
    private let sidebarSep = PKView()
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
    private let leftSep = PKView()
    /// The strip is closed and a pad still sounds: says so, and stops it.
    private let samplerStop = PKFlatButton(SamplerS.stopClosed, icon: "stop.fill", kind: .outline) { SamplerModel.shared.stopAll() }
    private var showStop = false
    private let sideFlat: PKFlatButton
    /// Shown only when audio is off (`Start audio`) or during the 3 s stop-confirmation window (`Stop the music?`).
    private let audio: PKFlatButton
    /// [mixfocus] View & workspace popover (waveforms, mixer mode, Controller, Sampler, Focus, Browse, Recordings, Pre-Gig Check).
    private let viewKey: PKFlatButton
    private weak var viewPopover: NSPopover?
    private var showHint = true
    private var obs: PKObservation?
    private var showSide = true
    private var showAudioButton = false

    init(model: PerformModel, ui: PerformScreenUI, state: PKScreenState) {
        self.model = model; self.ui = ui; self.state = state
        weak var me: PKHeaderView?
        sidebarToggle = PKFlatButton("", icon: "sidebar.left", kind: .ghost, compact: true) { ShellPrefs.toggleCollapsed() }
        rec = state.island(PKRecSlot(ui: ui) { s in me?.recSize = s })
        sideFlat = PKFlatButton(PerfS.showPlaylists, icon: "music.note.list", kind: .ghost) { }
        audio = PKFlatButton("", kind: .primary) { }
        viewKey = PKFlatButton(L("perform.viewMenu", en: "View ⌄"), kind: .ghost) { }
        super.init(frame: .zero)
        me = self
        layer?.backgroundColor = PKColor.bg.cgColor
        layerContentsRedrawPolicy = .never
        sidebarSep.layer?.backgroundColor = PKColor.lineSoft.cgColor
        leftSep.layer?.backgroundColor = PKColor.lineSoft.cgColor
        sidebarToggle.uiAnchor("sidebar.toggle")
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
        // [audioout] What's live ("DDJ-FLX10 · master 1–2 · phones 3–4"); click: the Audio output menu (with Audio Health & Stop/Start audio).
        status.setAccessibilityRole(.button)
        status.onClick = { [weak self] in self?.showAudioOutputMenu() }
        status.tip = { [weak model] in
            guard let model else { return "" }
            let o = model.output
            let dev = PerfS.deviceName(o.device) ?? PerfS.noSoundOutput
            return (o.fallback.map { $0 + "\n" } ?? "") + AudioOutS.help + "\n" + PerfS.outputHelp(dev, o.sampleRate, o.bufferFrames, o.load, o.loadMax)
        }
        status.uiAnchor("perform.audioOutput")
        statusText.truncates = true
        status.addSubview(statusLED)
        status.addSubview(statusText)
        status.addSubview(statusChevron)
        let side = { withAnimation(Tokens.smooth) { PKPrefs.shared.side.toggle() } }   // [aklower] FastPrefs
        sideFlat.action = side
        sideFlat.help = PerfS.sidebarHelp
        audio.action = { [weak self] in self?.audioPressed() }
        audio.uiAnchor("perform.audio")
        samplerStop.help = SamplerS.stopHelp
        samplerStop.active = true
        samplerStop.isHidden = true
        viewKey.help = FocusS.viewSettingsHelp
        viewKey.action = { [weak self] in self?.toggleViewSettings() }
        viewKey.uiAnchor("perform.viewSettings")
        for v in [sidebarToggle, sidebarSep, hint, rec, leftSep, status, audio, samplerStop, views, decks, viewKey, sideFlat] as [NSView] { addSubview(v) }
        NotificationCenter.default.addObserver(self, selector: #selector(defaultsChanged), name: UserDefaults.didChangeNotification, object: UserDefaults.standard)
    }
    required init?(coder: NSCoder) { fatalError() }

    // Empty space drags the window (the shell title bar is collapsed on Perform); double-click zooms.
    override var mouseDownCanMoveWindow: Bool { true }
    override func mouseDown(with e: NSEvent) {
        if e.clickCount == 2 { window?.performZoom(nil) } else { window?.performDrag(with: e) }
    }

    private func findShellState() -> ShellState? {
        var v: NSView? = superview
        while let cur = v {
            if let s = cur as? ShellView { return s.state }
            v = cur.superview
        }
        return nil
    }

    private func showAudioOutputMenu() {
        let menu = AudioOutputMenu.make(AudioOutputModel.shared)
        menu.addItem(.separator())
        let gaps = RecModel.shared.health?.gaps ?? 0
        let healthTitle = gaps > 0 ? "\(RecS.health) (\(gaps))" : RecS.health
        let healthItem = ClosureMenuItem(title: healthTitle) { [weak self] in
            self?.openLiveHealthPopover(from: self?.status)
        }
        healthItem.image = PKFont.symbol("waveform.path.ecg", 11, .semibold)
        if gaps > 0 || RecModel.shared.health?.recovering == true {
            healthItem.attributedTitle = NSAttributedString(
                string: healthTitle,
                attributes: [.foregroundColor: PKColor.danger, .font: NSFont.menuFont(ofSize: 0)]
            )
        }
        menu.addItem(healthItem)
        menu.addItem(.separator())
        let audioOn = model.audioOn
        let itemTitle: String
        if audioOn {
            itemTitle = stopArmed ? (RecModel.shared.isRecording ? PerfS.stopAudioRec : PerfS.stopAudioSure) : PerfS.stopAudio
        } else {
            itemTitle = PerfS.startAudio
        }
        let item = ClosureMenuItem(title: itemTitle) { [weak self] in
            self?.audioPressed()
        }
        if audioOn {
            item.image = PKFont.symbol("speaker.slash", 11, .semibold)
            if stopArmed {
                item.attributedTitle = NSAttributedString(
                    string: itemTitle,
                    attributes: [.foregroundColor: PKColor.danger, .font: NSFont.menuFont(ofSize: 0)]
                )
            }
        } else {
            item.image = PKFont.symbol("speaker.wave.2", 11, .semibold)
        }
        item.toolTip = audioOn ? (stopArmed ? PerfS.stopAudioSureHelp : PerfS.stopAudioHelp) : PerfS.startAudioHelp
        menu.addItem(item)
        AudioOutputMenu.pop(menu, under: status)
    }

    private func openLiveHealthPopover(from anchor: NSView?) {
        guard let anchor else { return }
        PKPopover.show(LiveHealthPopover(), state: state, from: anchor, below: true, width: 380)
    }

    private func openRecordingsPopover(from anchor: NSView?) {
        guard let anchor else { return }
        PKPopover.show(RecordingsPopover(), state: state, from: anchor, below: true, width: 460)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        shellState = findShellState()
        if window != nil, obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
        needsLayout = true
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
    private var controllerTitle: String {
        let live = model.az?.live == true, connected = model.midi.connected
        return live ? PerfS.azTitle : connected ? (model.midi.port ?? "DJControl") : PerfS.noController
    }
    private var controllerLive: Bool {
        model.az?.live == true || model.midi.connected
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
        let open = panelOpen
        // Track shell chrome (sidebar collapsed & macOS traffic lights) inside PKObservation.
        let collapsed = shellState?.collapsed ?? false
        let lights = shellState?.trafficLights ?? false
        sidebarToggle.help = collapsed ? L("shell.showSidebar", en: "Show the sidebar (⌃⌘S)") : L("shell.hideSidebar", en: "Hide the sidebar (⌃⌘S)")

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
        // playlists (always labeled)
        let side = Self.sideOpen
        sideFlat.active = side
        let ss = !n || !open
        samplerStop.title = SamplerS.stopClosed
        let ring = SamplerModel.shared.sounding && !CtlPads.shared.strip
        if ring != showStop { showStop = ring; needsLayout = true }
        // Subtle active highlight on View ⌄ when any workspace mode tucked inside it is active.
        let pf = PerformFocus.shared
        viewKey.active = open || CtlPads.shared.strip || pf.mixOn || pf.browseOn
        // The page hint teaches an empty screen when there is generous room between Left and Right groups.
        let teach = !(0..<model.deckCount).contains { model.decks[$0].loaded || model.loadingIDs[$0] != nil }
        if teach != showHint { showHint = teach; needsLayout = true }
        // audio: Stop audio lives inside the Audio Output menu; top-level button appears only when audio is off
        // (Start audio CTA) or during the 3-second danger confirmation window when stopping a live set/recording.
        let showAud = !audioOn || stopArmed
        if audioOn && stopArmed {
            audio.title = RecModel.shared.isRecording ? PerfS.stopAudioRec : PerfS.stopAudioSure
            audio.icon = "speaker.slash"
            audio.kind = .danger
            audio.help = PerfS.stopAudioSureHelp
        } else {
            audio.title = PerfS.startAudio
            audio.icon = "speaker.wave.2"
            audio.kind = .primary
            audio.help = PerfS.startAudioHelp
        }
        showSide = ss; showAudioButton = showAud
        // re-laid out only when a width or chrome state changed (output state follows engine; most changes are load)
        let sig: [CGFloat] = [
            shellState != nil ? 1 : 0, collapsed ? 1 : 0, lights ? 1 : 0,
            ss ? 1 : 0, showAud ? 1 : 0, ring ? 1 : 0,
            sidebarToggle.idealWidth, viewKey.idealWidth, sideFlat.idealWidth, audio.idealWidth,
            statusText.ideal.width, decks.isHidden ? 0 : decks.idealWidth, views.idealWidth
        ]
        if sig != layoutSig { layoutSig = sig; needsLayout = true }
    }
    private func toggleViewSettings() {
        if let p = viewPopover, p.isShown { p.close(); return }
        if PKPopover.justClosed(viewKey) { return }
        let pop = PKHeaderViewSettingsPopover(
            controllerTitle: controllerTitle,
            controllerLive: controllerLive,
            controllerOpen: { [weak self] in self?.panelOpen ?? false },
            toggleController: { [weak self] in self?.setPanel(!(self?.panelOpen ?? false)) },
            openRecordings: { [weak self] in
                guard let self else { return }
                self.viewPopover?.close()
                ShellRunLoop.next { [weak self] in self?.openRecordingsPopover(from: self?.viewKey) }
            },
            openGigCheck: { [weak self] in
                guard let self else { return }
                self.viewPopover?.close()
                guard let app = self.state.app else { return }
                ShellRunLoop.next { GigCheckPanel.shared.open(app) }
            }
        )
        viewPopover = PKPopover.show(pop, state: state, from: viewKey, below: true, width: 310)
    }
    private var layoutSig: [CGFloat] = []

    override func layout() {
        super.layout()
        place()
    }

    private func setButtonsTight(_ tight: Bool) {
        for b in [sidebarToggle, viewKey, sideFlat, audio, samplerStop] {
            b.tight = tight
        }
    }

    /// Clean, calm two-group layout:
    /// Left: `[Sidebar]` | `LIVE` · `REC` | `Audio Output ⌄` (plus conditional Start/Stop audio & Stop sampler).
    /// Right: `[2 | 4]` · `[View ⌄]` · `[Playlists]`.
    /// Never strips text labels from visible buttons.
    private func place() {
        let W = bounds.width, H = bounds.height
        let edge = Tokens.s3
        let minMidGap: CGFloat = 16
        let rf = recSize ?? rec.fit
        let twFull = statusText.ideal
        let cw = statusChevron.ideal
        let sepW: CGFloat = 1, sepH: CGFloat = 14
        let showSidebarBtn = shellState != nil
        let trafficLead: CGFloat = (shellState?.collapsed == true && shellState?.trafficLights == true) ? (64 + Tokens.s2) : 0

        func statusWidth(maxText: CGFloat) -> (total: CGFloat, textW: CGFloat) {
            let tw = min(twFull.width, maxText)
            let w = 7 + (tw > 0 ? 6 + tw : 0) + 6 + cw.width
            return (w, tw)
        }

        func leftWidth(sp: CGFloat, maxStatusText: CGFloat) -> CGFloat {
            var w: CGFloat = trafficLead
            if showSidebarBtn { w += sidebarToggle.idealWidth + sp + sepW + sp }
            w += rf.width + sp + sepW + sp + statusWidth(maxText: maxStatusText).total
            if showAudioButton { w += sp + audio.idealWidth }
            if showStop { w += sp + samplerStop.idealWidth }
            return w
        }

        func rightWidth(sp: CGFloat) -> CGFloat {
            var items: [CGFloat] = []
            if !decks.isHidden { items.append(decks.idealWidth) }
            if views.idealWidth > 0 { items.append(views.idealWidth) }
            items.append(viewKey.idealWidth)
            if showSide { items.append(sideFlat.idealWidth) }
            return items.reduce(0, +) + CGFloat(max(items.count - 1, 0)) * sp
        }

        let avail = max(W - 2 * edge, 0)
        var sp: CGFloat = Tokens.s2
        var maxStatusText: CGFloat = 220

        setButtonsTight(false)
        if leftWidth(sp: sp, maxStatusText: maxStatusText) + minMidGap + rightWidth(sp: sp) > avail {
            setButtonsTight(true)
            sp = 6
            maxStatusText = 140
            if leftWidth(sp: sp, maxStatusText: maxStatusText) + minMidGap + rightWidth(sp: sp) > avail {
                maxStatusText = 84
                if let f = model.output.fallback, model.audioOn {   // the warning whole, where there is any room for it
                    let need = ceil(PKFont.width(AudioOutputLogic.warning(f), statusText.font ?? PKFont.body(11))) + 4
                    let room = avail - minMidGap - rightWidth(sp: sp) - leftWidth(sp: sp, maxStatusText: 0) - 6
                    maxStatusText = max(84, min(need, room))
                }
            }
        }

        // --- Place Left group ---
        var lx = edge + trafficLead
        func putLeft(_ v: NSView, _ w: CGFloat, _ h: CGFloat) {
            place(v, CGRect(x: lx, y: ((H - h) / 2).rounded(), width: w, height: h))
            lx += w + sp
        }
        show(sidebarToggle, showSidebarBtn)
        show(sidebarSep, showSidebarBtn)
        if showSidebarBtn {
            putLeft(sidebarToggle, sidebarToggle.idealWidth, sidebarToggle.idealHeight)
            putLeft(sidebarSep, sepW, sepH)
        }

        putLeft(rec, rf.width, rf.height)
        show(leftSep, true)
        putLeft(leftSep, sepW, sepH)

        let st = statusWidth(maxText: maxStatusText)
        let sh = max(7, twFull.height, cw.height)
        putLeft(status, st.total, sh)
        status.place(statusLED, CGRect(x: 0, y: ((sh - 7) / 2).rounded(), width: 7, height: 7))
        show(statusText, st.textW > 0)
        if st.textW > 0 { statusText.place(in: CGRect(x: 13, y: 0, width: st.textW, height: twFull.height)) }
        statusChevron.place(in: CGRect(x: st.total - cw.width, y: ((sh - cw.height) / 2).rounded(), width: cw.width, height: cw.height))

        show(audio, showAudioButton)
        if showAudioButton { putLeft(audio, audio.idealWidth, audio.idealHeight) }
        show(samplerStop, showStop)
        if showStop { putLeft(samplerStop, samplerStop.idealWidth, samplerStop.idealHeight) }
        let leftEnd = lx - sp

        // --- Place Right group ---
        var rx = W - edge
        func putRight(_ v: NSView, _ w: CGFloat, _ h: CGFloat) {
            rx -= w
            place(v, CGRect(x: rx, y: ((H - h) / 2).rounded(), width: w, height: h))
            rx -= sp
        }
        show(sideFlat, showSide)
        if showSide { putRight(sideFlat, sideFlat.idealWidth, sideFlat.idealHeight) }
        putRight(viewKey, viewKey.idealWidth, viewKey.idealHeight)
        show(views, views.idealWidth > 0)
        if views.idealWidth > 0 { putRight(views, views.idealWidth, views.idealHeight) }
        if !decks.isHidden { putRight(decks, decks.idealWidth, decks.idealHeight) }
        let rightStart = rx + sp

        // --- Middle gap: page hint only when no decks are loaded and there is generous room ---
        let midAvail = max(rightStart - leftEnd - 2 * Tokens.s3, 0)
        let hi = hint.ideal
        hint.isHidden = !showHint || midAvail < hi.width
        if !hint.isHidden {
            let hx = (leftEnd + Tokens.s3 + (midAvail - hi.width) / 2).rounded()
            hint.place(in: CGRect(x: hx, y: ((H - hi.height) / 2).rounded(), width: hi.width, height: hi.height))
        }
    }
}

/// View & Workspace popover anchored under `View ⌄`:
/// `Scrolling Waveforms`, `Internal Mixer`, plus `Controller`, `Sampler`, `Focus`, `Browse`, `Recordings`, and `Pre-Gig Check`.
private struct PKHeaderViewSettingsPopover: View {
    let controllerTitle: String
    let controllerLive: Bool
    let controllerOpen: () -> Bool
    let toggleController: () -> Void
    let openRecordings: () -> Void
    let openGigCheck: () -> Void

    @State private var rec = RecModel.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PerformViewSettingsPopover()
            Rectangle().fill(Tokens.lineSoft).frame(height: 1)
            Text("WORKSPACE")
                .labelStyle(10, color: Tokens.muted, tracking: 1.4)
                .padding(.horizontal, Tokens.s3)
                .padding(.vertical, Tokens.s2)
            toggleRow(controllerTitle, ledOn: controllerLive, isOn: Binding(get: controllerOpen, set: { _ in toggleController() }))
            toggleRow(SamplerS.title, isOn: Binding(get: { CtlPads.shared.strip }, set: { _ in CtlPads.shared.toggleStrip() }))
            toggleRow(FocusS.mix, isOn: Binding(get: { PerformFocus.shared.mixOn }, set: { _ in PerformFocus.shared.toggleMix() }))
            toggleRow(FocusS.browse, isOn: Binding(get: { PerformFocus.shared.browseOn }, set: { _ in PerformFocus.shared.toggleBrowse() }))
            actionRow(
                L("rec.recordingsTitle", en: "Recordings"),
                icon: "list.bullet.rectangle",
                badge: rec.recordings.isEmpty ? nil : "\(rec.recordings.count)",
                warn: false,
                action: openRecordings
            )
            actionRow(
                GigCheckPanel.menu,
                icon: "checklist",
                badge: "⇧⌘G",
                warn: false,
                action: openGigCheck
            )
        }
        .background(Tokens.panel)
    }

    private func toggleRow(_ title: String, ledOn: Bool? = nil, isOn: Binding<Bool>) -> some View {
        VStack(spacing: 0) {
            Rectangle().fill(Tokens.lineSoft).frame(height: 1)
            HStack(alignment: .center, spacing: Tokens.s2) {
                if let ledOn {
                    Circle()
                        .fill(ledOn ? Tokens.green : Tokens.faint.opacity(0.6))
                        .frame(width: 6, height: 6)
                }
                Text(title)
                    .font(Typo.body(12.5, .medium))
                    .foregroundStyle(Tokens.text)
                Spacer(minLength: Tokens.s2)
                Toggle("", isOn: isOn)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(Tokens.sign)
                    .accessibilityLabel(title)
            }
            .padding(.horizontal, Tokens.s3)
            .padding(.vertical, Tokens.s2)
        }
    }

    private func actionRow(_ title: String, icon: String, badge: String?, warn: Bool, action: @escaping () -> Void) -> some View {
        VStack(spacing: 0) {
            Rectangle().fill(Tokens.lineSoft).frame(height: 1)
            Button(action: action) {
                HStack(alignment: .center, spacing: Tokens.s2) {
                    Image(systemName: icon)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(warn ? Tokens.danger : Tokens.muted)
                        .frame(width: 14)
                    Text(title)
                        .font(Typo.body(12.5, .medium))
                        .foregroundStyle(warn ? Tokens.danger : Tokens.text)
                    Spacer(minLength: Tokens.s2)
                    if let badge {
                        Text(badge)
                            .font(Typo.mono(10.5))
                            .foregroundStyle(warn ? Tokens.danger : Tokens.muted)
                    }
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(Tokens.faint)
                }
                .padding(.horizontal, Tokens.s3)
                .padding(.vertical, Tokens.s2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }
}

/// The LED as a view (the header's sound output).
@MainActor final class PKLEDView: PKView {
    private var on = false, busy = false
    func set(on: Bool, busy: Bool) { if on != self.on || busy != self.busy { self.on = on; self.busy = busy; needsDisplay = true } }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func draw(_ r: NSRect) { PKLED.draw(center: CGPoint(x: bounds.midX, y: bounds.midY), on: on, busy: busy) }
}

/// Perform header recording & live-mode controls: `LIVE` · `REC` (plus inline `ECG` badge only when dropouts/issues occur).
struct PKRecSlot: View {
    let ui: PerformScreenUI
    let onSize: (CGSize) -> Void
    @Environment(AppModel.self) private var app
    @State private var rec = RecModel.shared
    @State private var live = LiveMode.shared
    @State private var showHealth = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let gaps = rec.health?.gaps ?? 0
        let hasIssue = gaps > 0 || rec.health?.recovering == true
        HStack(spacing: 6) {
            Button { live.toggle() } label: {
                HStack(spacing: 5) {
                    Circle().fill(live.isOn ? Tokens.danger : Tokens.faint).frame(width: 6, height: 6)
                    Text(RecS.live).font(Typo.label(10)).tracking(1.4)
                }
            }
            .buttonStyle(FlatButtonStyle(live.isOn ? .danger : .ghost, active: live.isOn, compact: true))
            .help(RecS.liveHelp)
            .accessibilityLabel(RecS.liveMode)

            if hasIssue {
                Button { showHealth.toggle() } label: {
                    HStack(spacing: 3) {
                        Image(systemName: "waveform.path.ecg").font(.system(size: 10))
                        if gaps > 0 { Text("\(gaps)").font(Typo.mono(10)) }
                    }
                    .foregroundStyle(Tokens.danger)
                    .padding(.horizontal, 4)
                }
                .buttonStyle(.plain)
                .help(gaps > 0 ? RecS.dropouts(gaps) : RecS.health)
                .framedPopover("live health", isPresented: $showHealth) { LiveHealthPopover() }
            }

            recButton
        }
        .fixedSize()
        .ignoresSafeArea()
        .onAppear {
            rec.toasts = app.toasts
            LiveMode.shared.attach(core: app.core, toasts: app.toasts)
            rec.ensurePolling()
            if PerformModel.isSnapshot, ProcessInfo.processInfo.environment["SUMMIT_REC_DEMO"] == "1" {
                LiveMode.shared.set(true, announce: false)
                Task { try? await Task.sleep(for: .seconds(1.5)); rec.start(); rec.wantFast(seconds: 30) }
            }
        }
        .onGeometryChange(for: CGSize.self, of: { $0.size }, action: { onSize($0) })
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
                } else {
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
            guard let self, self.current != nil else { return }
            self.model.dismissedEngineError = self.model.output.error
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
