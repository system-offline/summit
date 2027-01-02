import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI
import SwiftUI

// [akdecks] Smaller deck-header and deck-row parts in AppKit: cover art, the fidelity dot, the "Pairs with" badge and
// the stems row.

/// Cover art (ArtView): a raised square with a music note until the art is decoded off main.
@MainActor final class PKArtView: PKView {
    weak var cache: ArtCache?
    private weak var loadedCache: ArtCache?
    private(set) var id: String?
    private var image: CGImage?
    private var task: Task<Void, Never>?
    let size: CGFloat

    init(size: CGFloat) {
        self.size = size
        super.init(frame: CGRect(x: 0, y: 0, width: size, height: size))
        keepsContents = true
        layer?.masksToBounds = true
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(id: String?) {
        let sameID = id == self.id
        if sameID {
            guard id != nil, image == nil, task == nil, let cache, loadedCache !== cache else { return }
        } else {
            self.id = id
            image = nil
            loadedCache = nil
            task?.cancel()
            task = nil
            needsDisplay = true
        }
        guard let id, let cache else { return }
        loadedCache = cache
        let px = Int(size * (window?.backingScaleFactor ?? 2))
        if let hit = cache.cached(id, pixels: px) { image = hit; needsDisplay = true; return }
        task = Task { [weak self] in
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled, let self, self.id == id else { return }
            self.task = nil
            self.image = img
            if img != nil { self.needsDisplay = true }
        }
    }

    override func draw(_ r: NSRect) {
        PKColor.raised.setFill(); bounds.fill()
        if let image, let ctx = NSGraphicsContext.current?.cgContext {
            // aspect fill
            let iw = CGFloat(image.width), ih = CGFloat(image.height)
            let s = max(bounds.width / iw, bounds.height / ih)
            let w = iw * s, h = ih * s
            ctx.saveGState()
            ctx.translateBy(x: 0, y: bounds.height)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(x: (bounds.width - w) / 2, y: (bounds.height - h) / 2, width: w, height: h))
            ctx.restoreGState()
        } else {
            PKDraw.symbol("music.note", size * 0.32, .light, color: PKColor.faint, center: CGPoint(x: bounds.midX, y: bounds.midY))
        }
    }
}

/// The fidelity dot on a deck header (FidelityDeckDot): click → the "why" popover.
@MainActor final class PKFidelityDot: PKView {
    let d: Int
    let state: PKScreenState
    private var level = "info" { didSet { if level != oldValue { needsDisplay = true } } }
    private var analysing = false { didSet { if analysing != oldValue { needsDisplay = true } } }
    private var obs: PKObservation?
    private weak var popover: NSPopover?

    init(d: Int, state: PKScreenState) {
        self.d = d; self.state = state
        super.init(frame: CGRect(x: 0, y: 0, width: 16, height: 22))
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        uiAnchor("perf.fidelity.\(d)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil {
            FidelityModel.shared.start()
            obs = PKObservation { [weak self] in self?.refresh() }
        }
    }

    private func refresh() {
        let fid = FidelityModel.shared
        let deck = fid.deck(d)
        level = deck?.loaded == true ? deck?.level ?? "info" : "info"
        analysing = fid.analysing.indices.contains(d) ? fid.analysing[d] : false
        let top = deck?.items.first.map { FidS.line($0, source: deck?.source).title }
        let tip = FidS.dotHelp(level, top)
        if toolTip != tip { toolTip = tip; setAccessibilityHelp(tip) }
        setAccessibilityLabel(FidS.title + " " + level)
    }

    override func draw(_ r: NSRect) {
        let c = NSColor(FidColor.of(level)).withAlphaComponent(level == "info" ? 0.45 : 1)
        c.setFill()
        NSBezierPath(ovalIn: CGRect(x: bounds.midX - 3.5, y: bounds.midY - 3.5, width: 7, height: 7)).fill()
        if analysing {
            PKColor.muted.withAlphaComponent(0.6).setStroke()
            let p = NSBezierPath(ovalIn: CGRect(x: bounds.midX - 5.5, y: bounds.midY - 5.5, width: 11, height: 11)); p.lineWidth = 1; p.stroke()
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { toggle() } }
    override func accessibilityPerformPress() -> Bool { toggle(); return true }
    private func toggle() {
        if let p = popover, p.isShown { p.close(); return }
        if PKPopover.justClosed(self) { return }
        popover = PKPopover.show(FidelityDeckPopover(d: d), state: state, from: self, below: true, width: 440)
    }
}

/// "⇄ Pairs with A" under a deck's title when the track on another deck pairs into this one (PairDeckBadge).
@MainActor final class PKPairBadge: PKView {
    let d: Int
    weak var model: PerformModel?
    private let label = PKLabel("", font: PKFont.body(10.5, .medium), color: PKColor.cyan)
    private(set) var other: Int?

    init(d: Int, model: PerformModel) {
        self.d = d; self.model = model
        super.init(frame: .zero)
        keepsContents = true
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Reads (tracked) whether the badge shows and what it says; call from the deck's refresh.
    func refresh(app: AppModel?) {
        guard let m = model, let app else { other = nil; return }
        _ = app.pairs.revision
        var match: (Int, TrackPair)?
        if let me = m.trackIDs[d] {
            for o in 0..<m.deckCount where o != d {
                if let id = m.trackIDs[o], let p = app.pairs.pair(from: id, to: me) { match = (o, p); break }
            }
        }
        other = match?.0
        guard let (o, p) = match else { return }
        label.set(PairS.withDeck(o))
        let tip = [PairS.withDeck(o), p.note, PairS.cueName(p.exit_cue).map { "\(PairS.exitAt): \($0)" },
                   PairS.cueName(p.entry_cue).map { "\(PairS.entryAt): \($0)" }, PairS.why(p)].compactMap { $0 }.joined(separator: "\n")
        toolTip = tip
        setAccessibilityLabel(PairS.withDeck(o))
        setAccessibilityHelp(tip)
        needsDisplay = true
        needsLayout = true
    }

    var idealWidth: CGFloat { other == nil ? 0 : iconW + 3 + label.ideal.width }
    private var iconW: CGFloat { PKFont.symbol("link", 9)?.size.width ?? 10 }

    override func layout() {
        super.layout()
        let t = label.ideal
        label.place(in: CGRect(x: iconW + 3, y: ((bounds.height - t.height) / 2).rounded(), width: t.width, height: t.height))
    }
    override func draw(_ r: NSRect) {
        PKDraw.symbol("link", 9, .semibold, color: PKColor.cyan, center: CGPoint(x: iconW / 2, y: bounds.midY))
    }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if let id = model?.trackIDs[d] { PairsUI.shared.open(id) } }
    override func accessibilityPerformPress() -> Bool { if let id = model?.trackIDs[d] { PairsUI.shared.open(id) }; return true }
}

/// A deck's stems row (PerformStemPads): four pads when ready; otherwise what's happening and how to get there.
@MainActor final class PKStemsRow: PKView {
    let d: Int
    weak var model: PerformModel?
    let state: PKScreenState
    var emptyReason: String? { didSet { if emptyReason != oldValue { refresh() } } }
    private let title = PKLabel(StemS.title, font: PKFont.label(9), color: PKColor.faint, kern: 1.2)
    private let rail = PKRail()
    private var pads: [PKKey] = []
    private let all = PKKey()
    private let info: PKIconButton
    private let text = PKLabel("", font: PKFont.body(10.5), color: PKColor.faint)
    private let hint = PKLabel("", font: PKFont.body(10.5), color: PKColor.faint)
    private let button = PKKey()
    private let progress = NSProgressIndicator()
    private var obs: PKObservation?
    private var shown: PKObservation?
    private weak var popover: NSPopover?
    private var mode = 0   // 0 pads, 1 text only, 2 progress + text, 3 text + button, 4 button + hint
    static let colors: [NSColor] = PerformStemPads.colors.map { NSColor($0) }

    init(d: Int, model: PerformModel, state: PKScreenState) {
        self.d = d; self.model = model; self.state = state
        weak var me: PKStemsRow?
        info = PKIconButton("info.circle", size: 11, help: StemS.infoHelp) { me?.toggleInfo() }
        super.init(frame: .zero)
        me = self
        for k in StemKind.allCases {
            let p = PKKey(PKKey.Face(title: StemS.name(k), color: Self.colors[k.rawValue], height: 22), help: StemS.padHelp(k))
            p.action = { [weak self] in guard let self else { return }; PerformStemsModel.shared.toggle(self.d, k) }
            p.onRefuse = { [weak self] r in guard let self else { return }; self.model?.refuse(self.d, r) }
            p.menu = Self.padMenu(d, k)
            pads.append(p)
        }
        all.face = PKKey.Face(title: StemS.allTitle, height: 22)
        all.help = StemS.allHelp
        all.action = { [weak self] in guard let self else { return }; PerformStemsModel.shared.reset(self.d) }
        rail.set(pads)
        button.face = PKKey.Face(height: 22)
        button.onPress = false // background job trigger (Prepare Stems): drag-off cancelable
        progress.style = .bar
        progress.isIndeterminate = false
        progress.controlSize = .small
        progress.minValue = 0; progress.maxValue = 1
        for v in [title, rail, all, info, text, hint, button, progress] as [NSView] { addSubview(v) }
        uiAnchor("perf.stems.\(d)")
    }
    required init?(coder: NSCoder) { fatalError() }

    private static func padMenu(_ d: Int, _ k: StemKind) -> NSMenu {
        let m = NSMenu()
        m.addItem(PKMenuItem(StemS.solo(k)) { PerformStemsModel.shared.solo(d, k) })
        m.addItem(PKMenuItem(StemS.allTitle) { PerformStemsModel.shared.reset(d) })
        return m
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil {
            PerformStemsModel.shared.start()
            obs = PKObservation { [weak self] in self?.refresh() }
            // [swperf] Without this nothing asked for the stems' state while Perform was up: the pads never turned ready and
            // never lit (only the "…" popover's copy registered itself).
            shown = PKObservation { [weak self] in
                guard let self else { return }
                PerformStemsModel.shared.setShown(self.d, self.state.shown, in: .row)
            }
        }
    }

    func refresh() {
        let stems = PerformStemsModel.shared
        let st = stems.deck[d], tr = stems.track[d]
        let reason = PerformStemsModel.demo ? nil : emptyReason
        if st.ready {
            mode = 0
            for (i, p) in pads.enumerated() {
                var f = p.face; f.lit = st.on[i]; p.face = f
                p.reason = reason
            }
            show(all, st.active)
        } else if let why = reason {
            mode = 1
            text.set(why, color: PKColor.faint)
        } else {
            switch tr.state {
            case "running":
                mode = 2
                progress.doubleValue = tr.progress
                text.set(StemS.separating(Int(tr.progress * 100), stage: tr.stage), color: PKColor.muted, font: PKFont.mono(10))
            case "queued":
                mode = 3
                text.set(StemS.queued(stems.ahead(d)), color: PKColor.muted, font: PKFont.body(10.5))
                setButton(StemS.now, icon: nil, help: StemS.nowHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            case "ready":
                mode = 1
                text.set(stems.attachState(d)?.state == "error" ? StemS.attachFailed(stems.attachState(d)?.error ?? "") : StemS.attaching,
                         color: PKColor.muted, font: PKFont.body(10.5))
            case "error":
                mode = 3
                text.set(StemS.failed(tr.error ?? ""), color: PKColor.danger, font: PKFont.body(10.5))
                text.toolTip = tr.error
                setButton(StemS.retry, icon: nil, help: StemS.prepareHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            default:
                mode = 4
                setButton(StemS.prepare, icon: "waveform.path", help: StemS.prepareHelp) { [d] in PerformStemsModel.shared.prepareDeck(d) }
            }
        }
        needsLayout = true
    }

    private func setButton(_ t: String, icon: String?, help: String, _ run: @escaping () -> Void) {
        var f = button.face; f.title = t; f.icon = icon; button.face = f
        button.help = help
        button.action = run
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        let t = title.ideal
        title.place(in: CGRect(x: 0, y: ((h - t.height) / 2).rounded(), width: t.width, height: t.height))
        var x: CGFloat = 38 + 4
        func mid(_ hh: CGFloat) -> CGFloat { ((h - hh) / 2).rounded() }
        show(rail, mode == 0)
        show(all, mode == 0 && PerformStemsModel.shared.deck[d].active)
        show(text, mode == 1 || mode == 2 || mode == 3)
        show(progress, mode == 2)
        show(button, mode == 3 || mode == 4)
        show(hint, mode == 4)
        let infoW = info.ideal.width
        let right = bounds.width - infoW
        place(info, CGRect(x: right, y: mid(info.ideal.height), width: infoW, height: info.ideal.height))
        switch mode {
        case 0:
            place(rail, CGRect(x: x, y: mid(22), width: rail.idealWidth, height: 22))
            x += rail.idealWidth + 4
            if !all.isHidden { place(all, CGRect(x: x, y: mid(22), width: all.idealWidth, height: 22)) }
        case 1:
            let s = text.ideal
            text.place(in: CGRect(x: x, y: mid(s.height), width: min(s.width, max(right - 4 - x, 0)), height: s.height))
        case 2:
            place(progress, CGRect(x: x, y: mid(12), width: 90, height: 12))
            x += 94
            let s = text.ideal
            text.place(in: CGRect(x: x, y: mid(s.height), width: min(s.width, max(right - 4 - x, 0)), height: s.height))
        case 3:
            let s = text.ideal
            let bw = button.idealWidth
            let tw = min(s.width, max(right - 4 - x - 4 - bw, 0))
            text.place(in: CGRect(x: x, y: mid(s.height), width: tw, height: s.height))
            x += tw + 4
            place(button, CGRect(x: x, y: mid(22), width: bw, height: 22))
        default:
            let bw = button.idealWidth
            place(button, CGRect(x: x, y: mid(22), width: bw, height: 22))
            x += bw + 4
            // never cut mid-word: the long hint, the short one, or none (the button's tooltip says it)
            let room = right - x
            var s = StemS.prepareHint
            if PKFont.width(s, PKFont.body(10.5)) > room { s = StemS.prepareHintShort }
            if PKFont.width(s, PKFont.body(10.5)) > room { s = "" }
            hint.set(s)
            show(hint, !s.isEmpty)
            if !s.isEmpty {
                let hs = hint.ideal
                hint.place(in: CGRect(x: x, y: mid(hs.height), width: hs.width, height: hs.height))
                if UIAnchors.enabled { hint.uiAnchor("perfrow.stemsHint.\(d)") }
            }
        }
    }

    private func toggleInfo() {
        if let p = popover, p.isShown { p.close(); return }
        if PKPopover.justClosed(info) { return }
        popover = PKPopover.show(PerformStemsInfo(d: d), state: state, from: info, below: true, width: 360)
    }
}

// MARK: - light strip (LightDeckStrip)

/// [akdecks] The deck header's lights (was the LightDeckStrip island): the role tag (LEAD / BLEND / LAYER menu), what
/// the lights do for this track (SCRIPT / GENERATED / AUTOLOOP; click opens Lighting on it) and, while Lighting is
/// on, the rig's live colours (a frame sink: suspended with the screen). Shown when the deck has a track and Lighting
/// is on or the track has a show.
@MainActor final class PKLightStrip: PKTipView {
    let d: Int
    let model: PerformModel
    let state: PKScreenState
    private let role: LightRoleTagView
    private let rig = LightRigStripView(frame: .zero)
    private var obs: PKObservation?
    private var id: String?
    private var text = ""
    private var color = PKColor.muted
    private var on = false
    var compact = false { didSet { if compact != oldValue { changed() } } }
    /// Called when `fit` changes.
    var onResize: () -> Void = {}
    private(set) var fit: CGSize = .zero
    private(set) var shown = false

    private static let font: NSFont = PKFont.label(8.5)
    private static let kern: CGFloat = 0.8

    init(d: Int, model: PerformModel, state: PKScreenState) {
        self.d = d; self.model = model; self.state = state
        role = LightRoleTagView(deck: d)
        super.init(frame: .zero)
        role.onResize = { [weak self] in self?.roleChanged() }
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        rig.deck = d
        addSubview(role)
        addSubview(rig)
        setAccessibilityElement(false)
        tip = { [weak self] in
            guard let self, let id = self.id else { return "" }
            let m = LightModel.shared
            let s = LightNames.state(m.shows[id])
            return L("light.deck.help", en: "Lights for this deck: {s}. Click to open its show.", ["s": s])
        }
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let m = LightModel.shared
        let id = model.trackIDs[d]
        let isOn = m.isOn
        let show = id.flatMap { m.shows[$0] }
        let vis = id != nil && (isOn || show != nil)
        let t: String
        if isOn, m.deckLight.indices.contains(d), m.deckLight[d] == .autoloop { t = L("light.deck.auto", en: "AUTOLOOP") }
        else {
            switch show {
            case .generated, .other: t = L("light.deck.gen", en: "GENERATED")
            case nil: t = L("light.deck.auto", en: "AUTOLOOP")
            }
        }
        let c: NSColor
        switch show {
        case .generated, .other: c = PKColor.violet
        case nil: c = PKColor.muted
        }
        guard vis != shown || id != self.id || t != text || c != color || isOn != on || role.size != roleSize else { return }
        shown = vis; self.id = id; text = t; color = c; on = isOn
        setAccessibilityElement(vis)
        setAccessibilityRole(.button)
        setAccessibilityLabel(t)
        changed()
    }
    private var roleSize: CGSize = .zero
    /// Re-measures after the role tag changed size.
    func roleChanged() { if role.size != roleSize { changed() } }

    private var labelW: CGFloat { (PKFont.symbol("light.beacon.max.fill", 8, .regular)?.size.width ?? 8) + 3 + PKFont.width(text.uppercased(), Self.font, kern: Self.kern) }
    private var labelH: CGFloat { max(PKFont.symbol("light.beacon.max.fill", 8, .regular)?.size.height ?? 8, PKFont.box(Self.font)) }
    private var rigW: CGFloat { compact ? 44 : 60 }
    private var buttonW: CGFloat { max(labelW, on ? rigW : 0) }

    private func changed() {
        roleSize = role.size
        rig.isHidden = !on
        let f: CGSize = shown
            ? CGSize(width: (roleSize.width > 0 ? roleSize.width + 4 : 0) + buttonW, height: max(roleSize.height, labelH + (on ? 2 + 6 : 0)))
            : .zero
        needsDisplay = true
        needsLayout = true
        if f != fit { fit = f; onResize() }
    }

    override func layout() {
        super.layout()
        place(role, CGRect(origin: .zero, size: roleSize))
        if on { place(rig, CGRect(x: bounds.width - rigW, y: labelH + 2, width: rigW, height: 6)) }
    }
    override func draw(_ r: NSRect) {
        guard shown else { return }
        // VStack(alignment: .trailing): the label row right-aligned
        let x = bounds.width - labelW
        let mid = labelH / 2
        if let img = PKFont.symbol("light.beacon.max.fill", 8, .regular) {
            PKDraw.symbol("light.beacon.max.fill", 8, .regular, color: color, center: CGPoint(x: x + img.size.width / 2, y: mid))
            PKDraw.text(text.uppercased(), Self.font, color: color, kern: Self.kern, x: x + img.size.width + 3, midY: mid)
        }
    }
    override func hitTest(_ p: NSPoint) -> NSView? {
        guard shown, !isHidden, let sv = superview else { return nil }   // (no room in the header: hidden, over Eject)
        let q = convert(p, from: sv)
        if role.frame.contains(q), let h = role.hitTest(q) { return h }
        return q.x >= bounds.width - buttonW && bounds.contains(q) ? self : nil
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) {
        guard bounds.contains(convert(e.locationInWindow, from: nil)) else { return }
        open()
    }
    override func accessibilityPerformPress() -> Bool { open(); return true }
    private func open() {
        guard let id else { return }
        LightModel.shared.selectedID = id
        state.router?.go(.lighting)
    }
}

// MARK: - master fidelity line (FidelityMasterLine)

/// [akdecks] Under the master knobs: level dot · MASTER · true peak / LUFS-S (2 Hz from the ledger); click → the
/// master's "why" popover. Its width holds the widest reading seen (no mixer re-layout per reading).
@MainActor final class PKFidelityMaster: PKView {
    let state: PKScreenState
    var compact = false { didSet { if compact != oldValue { remeasure() } } }
    var onResize: () -> Void = {}
    private(set) var fit: CGSize = .zero
    private var level = "info"
    private var text = "— dBTP · — LUFS-S"
    private var obs: PKObservation?
    private weak var popover: NSPopover?

    private static let wordFont = PKFont.label(8)
    private var mono: NSFont { PKFont.mono(compact ? 9 : 10) }
    private var word: String { FidS.masterWord.uppercased() }

    init(state: PKScreenState) {
        self.state = state
        super.init(frame: .zero)
        toolTip = FidS.masterLineHelp
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityHelp(FidS.masterLineHelp)
        uiAnchor("perf.fidelity.master")
        remeasure()
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, obs == nil {
            FidelityModel.shared.start()
            obs = PKObservation { [weak self] in self?.refresh() }
        }
        showText()
    }
    private func refresh() {
        let m = FidelityModel.shared.ledger?.master
        let l = m?.level ?? "info"
        let t = m.map(FidS.masterLine) ?? "— dBTP · — LUFS-S"
        guard l != level || t != text else { return }
        level = l; text = t
        setAccessibilityLabel("\(FidS.masterWord) \(t)")
        remeasure()
        showText()
    }
    private var textW: CGFloat { PKFont.width(text, mono) }
    private var widest: CGFloat = 0
    private func remeasure() {
        let sample = PKFont.liveWidth("-00.0 dBTP · -00.0 LUFS-S · limiter −0.0 dB", mono)   // (the mixer keeps its width when the limiter starts working)
        let clipping = PKFont.liveWidth("-00.0 dBTP · -00.0 LUFS-S · 000 overs/min", mono)
        widest = max(compact == lastCompact ? widest : 0, textW, sample, clipping)
        lastCompact = compact
        let h = max(6, PKFont.box(Self.wordFont), PKFont.box(mono))
        let f = CGSize(width: 6 + 6 + PKFont.width(word, Self.wordFont, kern: 1) + 6 + widest, height: h)
        if f != fit { fit = f; onResize() }
        showText()
    }
    private var lastCompact = false

    override func draw(_ r: NSRect) {
        // content centred (the SwiftUI line was centred at its own width)
        let ww = PKFont.width(word, Self.wordFont, kern: 1)
        let cw = 6 + 6 + ww + 6 + textW
        var x = ((bounds.width - cw) / 2).rounded()
        let mid = bounds.midY
        NSColor(FidColor.of(level)).withAlphaComponent(level == "info" ? 0.45 : 1).setFill()
        NSBezierPath(ovalIn: CGRect(x: x, y: mid - 3, width: 6, height: 6)).fill()
        x += 12
        PKDraw.text(word, Self.wordFont, color: PKColor.faint, kern: 1, x: x, midY: mid)
        x += ww + 6
        if digits.root.superlayer == nil { PKDraw.text(text, mono, color: PKColor.muted, x: x, midY: mid) }
    }
    // [swcpu] The readings swap ready-made digits; the dot and the word are drawn again only when they move.
    private let digits = LiveDigits()
    private var frameKey = ""
    override func setFrameSize(_ s: NSSize) { let old = frame.size; super.setFrameSize(s); if s != old { showText() } }
    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        showText()
    }
    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); frameKey = ""; showText() }
    private func showText() {
        guard window != nil, bounds.width > 0, bounds.height > 0 else { return }
        if digits.root.superlayer == nil { layer?.addSublayer(digits.root) }
        let ww = PKFont.width(word, Self.wordFont, kern: 1), tw = textW
        let x0 = ((bounds.width - (6 + 6 + ww + 6 + tw)) / 2).rounded(), x = x0 + 12 + ww + 6
        let k = "\(x0)|\(level)|\(bounds.size)|\(compact)"
        if k != frameKey { frameKey = k; needsDisplay = true }
        let mono = mono, mid = bounds.midY
        var c = PKColor.muted.cgColor
        effectiveAppearance.performAsCurrentDrawingAppearance { c = PKColor.muted.cgColor }
        digits.show(text, .init(font: mono, color: c, size: bounds.size, scale: window?.backingScaleFactor ?? 2, place: "x\(x)"),
                    space: window?.colorSpace?.cgColorSpace ?? CGColorSpace(name: CGColorSpace.sRGB)!, left: { _ in x },
                    draw: { s in self.effectiveAppearance.performAsCurrentDrawingAppearance { PKDraw.text(s, mono, color: PKColor.muted, x: x, midY: mid) } })
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {}
    override func mouseUp(with e: NSEvent) { if bounds.contains(convert(e.locationInWindow, from: nil)) { toggle() } }
    override func accessibilityPerformPress() -> Bool { toggle(); return true }
    private func toggle() {
        if let p = popover, p.isShown { p.close(); return }
        if PKPopover.justClosed(self) { return }
        popover = PKPopover.show(FidelityMasterPopover(), state: state, from: self, below: false, width: 440)
    }
}
