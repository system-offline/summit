import AppKit
import PerformEngine
import QuartzCore
import SummitUI
import UniformTypeIdentifiers

// [sampler] The sampler: one bank of 16 pads in two rows of eight, laid out as on the controllers (left deck's pads
// 1–8, right deck's 9–16), with bank, level, headphones and stop at the left. Hidden until asked for (header).

@MainActor final class PKSamplerView: PKView, PerformFrameSink {
    /// `room`: what is left under the FX strip. Six decks in a low window: smaller pads, all of them in reach.
    static func height(room: CGFloat) -> CGFloat { room >= full ? full : low }
    static let full: CGFloat = 74, low: CGFloat = 54
    private let model = SamplerModel.shared
    private let title = PKLabel(SamplerS.title.uppercased(), font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    let banks = PKSegmented(["A", "B", "C", "D"], compact: true)
    let level = PerformKnobView()
    let cue: PKFlatButton, stop: PKFlatButton
    private(set) var pads: [PKSamplerPad] = []
    private var obs: PKObservation?
    private var lit: UInt64 = 0

    init() {
        cue = PKFlatButton(SamplerS.cue, icon: "headphones", kind: .outline) { SamplerModel.shared.toggleCue() }
        stop = PKFlatButton(SamplerS.stop, icon: "stop.fill", kind: .outline) { SamplerModel.shared.stopAll() }
        super.init(frame: .zero)
        layerContentsRedrawPolicy = .never
        cue.help = SamplerS.cueHelp
        stop.help = SamplerS.stopHelp
        banks.toolTip = SamplerS.bankHelp
        banks.setAccessibilityLabel(SamplerS.bankHelp)
        banks.onPick = { SamplerModel.shared.setBank($0) }
        level.configure(label: SamplerS.level, get: { SamplerModel.shared.volume }, set: { SamplerModel.shared.setVolume($0) },
                        defaultValue: 0.8, size: 26, color: PKColor.sign, format: { "\(Int(($0 * 100).rounded()))%" })
        level.reset = .lowersOnly
        for i in 0..<SamplerModel.perBank { pads.append(PKSamplerPad(i)) }
        for v in [title, banks, level, cue, stop] as [NSView] { addSubview(v) }
        pads.forEach(addSubview)
        uiAnchor("perform.sampler")
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            PerformModel.shared.addSink(self)
            if obs == nil { obs = PKObservation { [weak self] in self?.refresh() } }
        } else { PerformModel.shared.removeSink(self) }
    }

    /// [ctlview] A controller's view: only the sampler controls it has; headphones stay while they are on.
    private var has: Set<CtlLayout.SamplerKey>? { didSet { if has != oldValue { needsLayout = true } } }
    private func refresh() {
        let t = CtlView.shared.forMixer
        has = t.map { model.cue ? $0.sampler.union([.cue]) : $0.sampler }
        title.set(t != nil && !has!.contains(.bank) ? "\(SamplerS.title.uppercased()) \(["A", "B", "C", "D"][model.bank])" : SamplerS.title.uppercased(), color: PKColor.faint)
        banks.selected = model.bank
        cue.active = model.cue
        for p in pads {
            let s = model.bank * SamplerModel.perBank + p.index
            p.set(slot: s, model.pads[s], model.sounds[s])
        }
    }

    func render(_ m: PerformModel) {
        // Hidden: still polled, so a level or bank change on the controller is kept.
        let shown = !isHidden
        let n = model.poll { i, x in if shown { self.pads[i % SamplerModel.perBank].progress = CGFloat(x) } }
        guard shown else { return }
        let base = UInt64(model.bank * SamplerModel.perBank)
        for p in pads {
            let bit = UInt64(1) << (base + UInt64(p.index))
            p.state = n.waiting & bit != 0 ? .waiting : n.playing & bit != 0 ? .playing : .still
        }
    }

    override func layout() {
        super.layout()
        let W = bounds.width, x0 = Tokens.s3
        let H = bounds.height, small = H < Self.full, ph: CGFloat = small ? 23 : 30
        let bank = has?.contains(.bank) != false, lvl = has?.contains(.level) != false, hp = has?.contains(.cue) != false, st = has == nil
        show(title, !small || !bank)
        show(banks, bank); show(level, lvl); show(cue, hp); show(stop, st)
        title.place(in: CGRect(origin: CGPoint(x: x0, y: bank ? 5 : ((H - title.ideal.height) / 2).rounded()), size: title.ideal))
        place(banks, CGRect(x: x0, y: small ? 16 : 27, width: banks.idealWidth, height: banks.idealHeight))
        let kh = 26 + 3 + PerformKnobView.knobTextH
        place(level, CGRect(x: x0 + banks.idealWidth + 8, y: ((H - kh) / 2).rounded(), width: 34, height: kh))
        let bx = x0 + (bank ? banks.idealWidth : title.ideal.width) + (lvl ? 50 : 8), bw = !hp && !st ? 0 : max(cue.idealWidth, stop.idealWidth)
        place(cue, CGRect(x: bx, y: !st ? ((H - 22) / 2).rounded() : small ? 4 : 13, width: bw, height: 22))
        place(stop, CGRect(x: bx, y: small ? 28 : 40, width: bw, height: 22))
        let left = bx + bw + Tokens.s3
        let gap: CGFloat = 4, middle: CGFloat = 14
        let w = ((W - left - Tokens.s3 - 6 * gap - middle) / 8).rounded(.down)
        for p in pads {
            let side = p.index / 8, row = p.index % 8 / 4, col = p.index % 4
            place(p, CGRect(x: left + CGFloat(side * 4 + col) * w + CGFloat(side * 3 + col) * gap + CGFloat(side) * middle,
                            y: (small ? 3 : 5) + CGFloat(row) * (ph + (small ? 2 : 3)), width: max(w, 10), height: ph))
        }
    }
}

/// One pad: number, name, mode; a thin line runs along while it plays.
@MainActor final class PKSamplerPad: PKView {
    enum State { case still, waiting, playing }
    let index: Int
    private(set) var slot = 0
    private(set) var pad: SamplerPad?
    private(set) var sound = SamplerSound()
    private let run = CALayer()
    private var held: Int?
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    private var target = false { didSet { if target != oldValue { needsDisplay = true } } }
    var state = State.still {
        didSet {
            guard state != oldValue else { return }
            run.isHidden = state != .playing
            if state == .waiting {
                let a = CABasicAnimation(keyPath: "opacity")
                a.fromValue = 1; a.toValue = 0.45; a.duration = 0.12; a.autoreverses = true; a.repeatCount = .infinity
                layer?.add(a, forKey: "wait")
            } else { layer?.removeAnimation(forKey: "wait") }
            setAccessibilityValue(state == .playing ? "playing" : state == .waiting ? "waiting" : "")
            needsDisplay = true
        }
    }
    var progress: CGFloat = 0 {
        didSet {
            guard state == .playing, abs(progress - oldValue) * bounds.width > 0.4 else { return }
            placeRun()
        }
    }
    private func placeRun() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        run.frame = CGRect(x: 0, y: bounds.height - 2, width: bounds.width * min(max(progress, 0), 1), height: 2)
        CATransaction.commit()
    }

    init(_ i: Int) {
        index = i
        super.init(frame: .zero)
        keepsContents = true
        layer?.cornerRadius = Tokens.radius
        layer?.masksToBounds = true
        run.backgroundColor = PKColor.green.cgColor
        run.isHidden = true
        run.zPosition = 5
        run.actions = ["bounds": NSNull(), "position": NSNull(), "hidden": NSNull()]
        layer?.addSublayer(run)
        registerForDraggedTypes([TrackDrag.pasteboardType, .fileURL])
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        set(slot: i, nil, SamplerSound(), force: true)
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(slot s: Int, _ p: SamplerPad?, _ snd: SamplerSound, force: Bool = false) {
        guard force || s != slot || p != pad || snd != sound else { return }
        slot = s; pad = p; sound = snd
        toolTip = p.map { SamplerS.padHelp($0, snd) } ?? SamplerS.emptyHelp
        setAccessibilityLabel("\(SamplerS.title) \(index + 1): \(p?.name ?? SamplerS.empty)")
        needsDisplay = true
    }

    private static let modeWidth: CGFloat = 22
    var modeRect: CGRect { CGRect(x: bounds.width - Self.modeWidth, y: 0, width: Self.modeWidth, height: bounds.height) }
    private static func icon(_ m: SamplerPad.Mode) -> String { switch m { case .oneShot: "play.fill"; case .hold: "hand.point.up.left.fill"; case .loop: "repeat" } }

    override func draw(_ r: NSRect) {
        let b = bounds.insetBy(dx: 0.5, dy: 0.5), on = state != .still
        let bad = sound.status == .error
        let path = NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius)
        if pad != nil { (on ? PKColor.green.withAlphaComponent(0.22) : PKColor.tint(hover ? 0.11 : 0.06)).setFill(); path.fill() }
        (target ? PKColor.sign : on ? PKColor.green.withAlphaComponent(0.8) : PKColor.tube.withAlphaComponent(pad == nil ? (hover ? 0.4 : 0.16) : 0.26)).setStroke()
        path.lineWidth = target ? 2 : 1
        path.stroke()
        let mid = bounds.midY
        PKDraw.text("\(index + 1)", PKFont.mono(9.5), color: on ? PKColor.hi : PKColor.faint, x: 6, midY: mid)
        let right = pad == nil ? bounds.width - 5 : modeRect.minX
        let name = pad?.name ?? SamplerS.empty
        let f = PKFont.body(pad == nil ? 10.5 : 11), h = PKFont.lineHeight(f)
        let color = pad == nil ? (hover || target ? PKColor.muted : PKColor.faint) : bad ? PKColor.danger : sound.status == .loading ? PKColor.muted : PKColor.text
        NSAttributedString(string: name, attributes: PKFont.attrs(f, color: color, align: .left, truncate: true))
            .draw(with: CGRect(x: 25, y: (mid - h / 2).rounded(), width: max(right - 27, 0), height: h), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        if let p = pad { PKDraw.symbol(bad ? "exclamationmark.triangle.fill" : Self.icon(p.mode), 9, .semibold, color: bad ? PKColor.danger : hover ? PKColor.hi : PKColor.muted, center: CGPoint(x: modeRect.midX - 1, y: mid)) }
    }
    override func layout() { super.layout(); placeRun() }

    // MARK: hand

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        if pad == nil || e.modifierFlags.contains(.control) || modeRect.contains(p) { open(); return }
        held = slot   // (the bank may change while it is held)
        SamplerModel.shared.press(slot, true)
    }
    override func mouseUp(with e: NSEvent) { release() }
    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); if window == nil { release() } }
    override func viewDidHide() { super.viewDidHide(); release() }
    private func release() { if let s = held { held = nil; SamplerModel.shared.press(s, false) } }
    override func accessibilityPerformPress() -> Bool {
        if pad == nil { open() } else { SamplerModel.shared.press(slot, true); SamplerModel.shared.press(slot, false) }
        return true
    }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }

    private func open() { makeMenu().popUp(positioning: nil, at: CGPoint(x: 0, y: bounds.height + 3), in: self) }
    override func menu(for event: NSEvent) -> NSMenu? { makeMenu() }

    func makeMenu() -> NSMenu {
        let m = NSMenu(); m.autoenablesItems = false
        let s = slot, model = SamplerModel.shared, w = window
        if let p = pad {
            for k in SamplerPad.Mode.allCases {
                let i = PKMenuItem(SamplerS.modeItem(k)) { var n = p; n.mode = k; model.set(s, n, say: SamplerS.modeSet(p.name, k)) }
                i.state = p.mode == k ? .on : .off
                m.addItem(i)
            }
            if p.mode == .loop {
                let len = NSMenuItem(title: SamplerS.length, action: nil, keyEquivalent: ""), sub = NSMenu(); sub.autoenablesItems = false
                let now = p.beats ?? sound.beats
                for b in [1.0, 2, 4, 8, 16, 32, 64] {
                    let i = PKMenuItem(SamplerS.beats(b)) { var n = p; n.beats = b; model.set(s, n, say: SamplerS.lengthSet(p.name, b)) }
                    i.state = now.map { abs($0 - b) < 0.01 } == true ? .on : .off
                    sub.addItem(i)
                }
                sub.addItem(.separator())
                sub.addItem(PKMenuItem(SamplerS.lengthAuto, enabled: p.beats != nil) { var n = p; n.beats = nil; model.set(s, n, say: SamplerS.lengthSet(p.name, nil)) })
                len.submenu = sub
                m.addItem(len)
            }
            m.addItem(.separator())
            let l = NSMenuItem(); l.view = SamplerLevelRow(p.level) { v in if var n = model.pads[s] { n.level = v; model.set(s, n) } }
            m.addItem(l)
            m.addItem(.separator())
        }
        m.addItem(PKMenuItem(pad == nil ? SamplerS.choose : SamplerS.replace) { model.choose(for: s, in: w) })
        let pm = PerformModel.shared
        let loops = (0..<pm.deckCount).filter { pm.decks[$0].loaded && pm.decks[$0].loopBeats != nil }
        if loops.isEmpty { m.addItem(PKMenuItem(SamplerS.captureNone, enabled: false) {}) }
        for d in loops { m.addItem(PKMenuItem(SamplerS.capture(d)) { model.capture(deck: d, to: s) }) }
        if let p = pad {
            m.addItem(PKMenuItem(SamplerS.finder) { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: p.path)]) })
            m.addItem(.separator())
            m.addItem(PKMenuItem(SamplerS.remove) { model.set(s, nil, say: SamplerS.removed(p.name, s)) })
        }
        return m
    }

    // MARK: drops

    private static let fileOptions: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
    private func files(_ i: NSDraggingInfo) -> [URL] {
        (i.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: Self.fileOptions) as? [URL] ?? []).filter(SamplerModel.isAudio)
    }
    private func takes(_ i: NSDraggingInfo) -> Bool { !TrackDrag.ids(from: i.draggingPasteboard).isEmpty || !files(i).isEmpty }
    override func draggingEntered(_ i: NSDraggingInfo) -> NSDragOperation { target = takes(i); return target ? .copy : [] }
    override func draggingUpdated(_ i: NSDraggingInfo) -> NSDragOperation { target ? .copy : [] }
    override func draggingExited(_ i: NSDraggingInfo?) { target = false }
    override func draggingEnded(_ i: NSDraggingInfo) { target = false }
    override func performDragOperation(_ i: NSDraggingInfo) -> Bool {
        target = false
        let ids = TrackDrag.ids(from: i.draggingPasteboard)
        if !ids.isEmpty { SamplerModel.shared.drop(tracks: ids, on: slot); return true }
        let f = files(i)
        guard !f.isEmpty else { return false }
        SamplerModel.shared.drop(files: f, on: slot)
        return true
    }
}

/// "Level" with a slider, inside a pad's menu.
@MainActor private final class SamplerLevelRow: NSView {
    private let set: (Double) -> Void
    private let slider: NSSlider
    init(_ v: Double, _ set: @escaping (Double) -> Void) {
        self.set = set
        slider = NSSlider(value: v, minValue: 0, maxValue: 1, target: nil, action: nil)
        super.init(frame: CGRect(x: 0, y: 0, width: 230, height: 26))
        let l = NSTextField(labelWithString: SamplerS.level)
        l.font = .menuFont(ofSize: 0)
        l.frame = CGRect(x: 14, y: 4, width: 50, height: 18)
        slider.frame = CGRect(x: 66, y: 3, width: 150, height: 20)
        slider.isContinuous = true
        slider.target = self; slider.action = #selector(moved)
        slider.setAccessibilityLabel(SamplerS.level)
        addSubview(l); addSubview(slider)
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc private func moved() { set(slider.doubleValue) }
}
