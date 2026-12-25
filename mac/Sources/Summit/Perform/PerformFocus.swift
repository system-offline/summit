import AppKit
import SummitUI
import SwiftUI

// [mixfocus] Less on screen while mixing: (1) the controls a controller already has under the hands fold into one
// read-only line per deck, and (2) Mix focus hides the app sidebar and keeps the track list to a few rows. Both give
// their room to the zoomed waveforms. One-off relayouts (PKScreenView follows with PKObservation): nothing per frame.

@MainActor @Observable final class PerformFocus {
    static let shared = PerformFocus()
    static let controlsKey = "perform.focus.controls", mixKey = "perform.focus.mix", sidebarWasKey = "perform.focus.sidebarWas"

    /// "Hide controls my controller has".
    enum Hide: Int, CaseIterable, Sendable { case auto = 0, show = 1, hide = 2 }
    /// What a controller covers with its own knobs, keys and faders.
    enum Part: CaseIterable, Sendable { case mixer, tempo, transport, pads, loops, beatFX, slip, quantize, keylock }

    var hide: Hide { didSet { if hide != oldValue { FastPrefs.store.set(hide.rawValue, forKey: Self.controlsKey) } } }
    private(set) var mix: Bool
    /// Snapshots and tests: in memory only, never written.
    var hideOverride: Bool?
    var mixOverride: Bool?

    /// Never touched: `auto` in the app. A bare process (tests, snapshots: no bundle) shows everything, because a test
    /// that feeds MIDI by hand counts as a connected controller and the suites then look for the controls on screen.
    static let untouched: Hide = Bundle.main.bundleURL.pathExtension == "app" ? .auto : .show

    private init() {
        hide = Hide(rawValue: FastPrefs.read(Self.controlsKey) ?? Self.untouched.rawValue) ?? Self.untouched
        mix = FastPrefs.read(Self.mixKey) ?? false
    }
    /// Tests (FastPrefs.reset): as stored.
    func reload() {
        hide = Hide(rawValue: FastPrefs.read(Self.controlsKey) ?? Self.untouched.rawValue) ?? Self.untouched
        mix = FastPrefs.read(Self.mixKey) ?? false
        hideOverride = nil; mixOverride = nil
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
    var controlsHidden: Bool { hideOverride ?? Self.hidden(hide, connected: connected) }
    var covered: Set<Part> { Self.covered(by: unit) }
    var mixOn: Bool { mixOverride ?? mix }

    // MARK: actions

    /// The top bar's key and ⌥⌘C: they come back (or go) at once, and stay so.
    func toggleControls() {
        if hideOverride != nil { hideOverride = !controlsHidden; return }
        hide = controlsHidden ? .show : .hide
    }
    /// ⌥⌘F. On: remembers whether the sidebar was shown and hides it; off: puts it back as it was.
    func setMix(_ on: Bool) {
        if mixOverride != nil { mixOverride = on; return }
        guard on != mix else { return }
        mix = on
        FastPrefs.store.set(on, forKey: Self.mixKey)
        if on {
            FastPrefs.store.set(ShellPrefs.collapsed, forKey: Self.sidebarWasKey)
            if !ShellPrefs.collapsed { ShellPrefs.collapsed = true }
        } else {
            let was = FastPrefs.store.bool(forKey: Self.sidebarWasKey)
            if ShellPrefs.collapsed != was { ShellPrefs.collapsed = was }
        }
    }
    func toggleMix() { setMix(!mixOn) }

    // MARK: sizes

    /// The track list in Mix focus: its header, the column titles, five rows and the footer.
    static let listHeight: CGFloat = 38 + 26 + 5 * 28 + 28
    /// A deck's row with its controls folded (title · overview · times · the state line).
    static func deckRowHeight(four: Bool, compact: Bool) -> CGFloat { four ? 118 : compact ? 134 : 150 }
    static let stateLineHeight: CGFloat = 16
}

@MainActor enum FocusS {
    static var controls: String { L("perform.focus.controls", en: "Controls") }
    static func controlsHelp(hidden: Bool) -> String {
        hidden ? L("perform.focus.controls.show", en: "Show the deck, mixer and effect controls again (⌥⌘C)")
               : L("perform.focus.controls.hide", en: "Hide the controls your controller already has: each deck keeps one line of state, the waveforms get the room (⌥⌘C)")
    }
    static var mix: String { L("perform.focus.mix", en: "Focus") }
    static func mixHelp(on: Bool) -> String {
        on ? L("perform.focus.mix.off", en: "Leave Mix focus: the sidebar and the full track list come back (⌥⌘F)")
           : L("perform.focus.mix.on", en: "Mix focus: hide the sidebar, keep five rows of the track list, give the rest to the waveforms (⌥⌘F)")
    }
    static var menuControls: String { L("perform.focus.menu.controls", en: "Show or Hide Deck Controls") }
    static var menuMix: String { L("perform.focus.menu.mix", en: "Mix Focus") }
    static var section: String { L("perform.focus.section", en: "Perform screen") }
    static var sectionHelp: String { L("perform.focus.section.h", en: "How much Perform shows while you mix. Nothing here changes the sound.") }
    static var hideTitle: String { L("perform.focus.hide", en: "Hide controls my controller has") }
    static var hideHelp: String { L("perform.focus.hide.h", en: "EQ, faders, tempo, CUE / PLAY, pads, loops and effect controls fold into one line of state per deck, and the waveforms get the room. The Controls key in Perform's top bar (⌥⌘C) brings them back at any time.") }
    static func hideOption(_ h: PerformFocus.Hide) -> String {
        switch h {
        case .show: return L("perform.focus.hide.never", en: "Always show")
        case .auto: return L("perform.focus.hide.auto", en: "Hide when a controller is connected")
        case .hide: return L("perform.focus.hide.always", en: "Always hide")
        }
    }
    static var mixTitle: String { L("perform.focus.mixToggle", en: "Mix focus (hide the sidebar, five rows of tracks, bigger waveforms)") }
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

    private func refresh() {
        let m = model, deck = m.decks[d], k = m.decks.knobs(d)
        let masterShown = deck.master && deck.loaded && (0..<PerformModel.maxDecks).contains { $0 != d && m.decks[$0].loaded }
        let n = Self.items(deck: deck, masterShown: masterShown, eq: (k.eqLow, k.eqMid, k.eqHigh), filter: k.filter, filterOn: k.filterOn,
                           covered: PerformFocus.shared.covered)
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
                let path = NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: 3, yRadius: 3)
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

/// Settings › Perform screen: its own rows (other agents add theirs beside these).
struct PerformFocusSection: View {
    private var f: PerformFocus { PerformFocus.shared }
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(FocusS.section)
            Text(FocusS.sectionHelp).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            PerformFocusHideRow()
            PerformFocusMixRow()
        }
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
            .toggleStyle(.checkbox).font(Typo.body(12.5))
            .uiAnchor("settings.perform.mixFocus")
            .id("row.mixFocus")
    }
}
