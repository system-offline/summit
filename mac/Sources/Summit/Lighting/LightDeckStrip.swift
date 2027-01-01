import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// [perf] The rig strip. [perfwave] Its deck weight (4 Hz) is read by the view itself in the frame loop, not by
/// SwiftUI: a SwiftUI update per weight change laid out the whole window (20-30 ms on the Lighting screen).
struct LightRigStripLeaf: View {
    let deck: Int
    var body: some View { LightRigStrip(deck: deck) }
}

/// Perform deck header: what the lights do for this deck (SoundSwitch script / generated show / autoloop) and, while
/// Lighting is on, a compact live strip of the rig. Click opens the Lighting screen on this track.
struct LightDeckStrip: View {
    let deck: Int
    let trackID: String?
    var compact = false
    @Environment(Router.self) private var router
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let id = trackID, m.isOn || m.shows[id] != nil {
          HStack(alignment: .top, spacing: 4) {
            LightRoleTag(deck: deck)   // [mixlight] LEAD / BLEND / LAYER, role override, hold
            Button {
                m.selectedID = id
                router.go(.lighting)
            } label: {
                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 3) {
                        Image(systemName: "light.beacon.max.fill").font(.system(size: 8))
                        Text(label(id)).font(Typo.label(8.5)).tracking(0.8).lineLimit(1)
                    }
                    .foregroundStyle(color(id))
                    if m.isOn {
                        LightRigStripLeaf(deck: deck)   // [perf] the 4 Hz weight is read in the leaf only
                            .frame(width: compact ? 44 : 60, height: 6)
                    }
                }
                .fixedSize()
            }
            .buttonStyle(.plain)
            .help(help(id))
          }
        }
    }

    private func label(_ id: String) -> String {
        if m.isOn, m.deckLight[safe: deck] == .autoloop {
            return L("light.deck.auto", en: "AUTOLOOP")
        }
        switch m.shows[id] {
        case .soundswitch: return L("light.deck.ss", en: "SCRIPT")
        case .generated, .other: return L("light.deck.gen", en: "GENERATED")
        case nil: return L("light.deck.auto", en: "AUTOLOOP")
        }
    }

    private func color(_ id: String) -> Color {
        switch m.shows[id] {
        case .soundswitch: Tokens.cyan
        case .generated, .other: Tokens.violet
        case nil: Tokens.muted
        }
    }

    private func help(_ id: String) -> String {
        let s = LightNames.state(m.shows[id], available: m.ssAvailable.contains(id))
        return L("light.deck.help", en: "Lights for this deck: {s}. Click to open its show.", ["s": s])
    }
}

/// The rig's live colours, one cell per fixture (venue order), redrawn at 30 fps only while it's on screen.
/// [uifix] CALayer cells driven by Perform's display link (a FrameSink), not a SwiftUI TimelineView: a 30 fps
/// TimelineView re-laid out the whole window on every tick.
struct LightRigStrip: NSViewRepresentable {
    var deck: Int

    func makeNSView(context: Context) -> LightRigStripView {
        let v = LightRigStripView(frame: .zero)
        v.deck = deck
        return v
    }
    func updateNSView(_ v: LightRigStripView, context: Context) {
        v.deck = deck
        // [perfwave] on the hidden kept-alive Perform screen the strip stops drawing (KeepAlive)
        PerformModel.shared.setSink(v, suspended: !context.environment.screenActive)
    }
}

@MainActor
final class LightRigStripView: NSView, PerformFrameSink {
    private var buf = LightRigBuffer()
    private var cells: [CALayer] = []
    private var lastDraw = 0.0
    private var lastKey: [UInt32] = []
    private var lastBoundsSize = CGSize.zero
    private var lastCellCount = -1
    var deck = 0
    /// Number of cell layer property mutations performed (tests: unchanged frames mutate zero layers).
    private(set) var layerMutations = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        layer?.backgroundColor = NSColor.black.cgColor
        layerContentsRedrawPolicy = .never
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { PerformModel.shared.addSink(self); draw(force: true) } else { PerformModel.shared.removeSink(self) }
    }

    override func layout() { super.layout(); draw(force: false) }

    /// [perfwave] Frames this strip was handed (tests: a hidden Perform's strips get none).
    private(set) var frames = 0

    func render(_ m: PerformModel) {
        frames &+= 1
        let now = CACurrentMediaTime()
        guard now - lastDraw >= 1.0 / 30 else { return }
        lastDraw = now
        draw(force: false)
    }

    private func draw(force: Bool, count overrideCount: Int? = nil) {
        // Never called from SwiftUI's update (only the frame loop and AppKit layout), so this read isn't observed.
        let a = 0.45 + 0.55 * (LightModel.shared.deckWeight[safe: deck] ?? 0)
        if abs(alphaValue - a) > 0.005 { alphaValue = a }
        let n = overrideCount ?? LightModel.shared.fixtures(into: &buf.fixtures)
        let sizeChanged = bounds.size != lastBoundsSize
        let countChanged = n != lastCellCount || cells.count < n
        let updateGeometry = force || sizeChanged || countChanged
        var key = [UInt32]()
        key.reserveCapacity(n)
        var anyColorChanged = false
        let canCompare = !force && !countChanged && lastKey.count == n
        for i in 0..<n {
            let f = buf.fixtures[i]
            let k = Double(f.intensity)
            let r = min(1, (Double(f.r) + Double(f.w) * 0.8 + Double(f.a)) / 255 * k)
            let g = min(1, (Double(f.g) + Double(f.w) * 0.8 + Double(f.a) * 0.5) / 255 * k)
            let b = min(1, (Double(f.b) + Double(f.w) * 0.8 + Double(f.uv) * 0.6) / 255 * k)
            let packed = UInt32(r * 255) << 16 | UInt32(g * 255) << 8 | UInt32(b * 255)
            key.append(packed)
            if !canCompare || lastKey[i] != packed { anyColorChanged = true }
        }
        guard updateGeometry || anyColorChanged else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        while cells.count < n { let c = CALayer(); layer?.addSublayer(c); cells.append(c) }
        let w = n > 0 ? bounds.width / CGFloat(n) : 0
        for (i, c) in cells.enumerated() {
            if updateGeometry {
                let hide = i >= n
                if c.isHidden != hide { c.isHidden = hide; layerMutations &+= 1 }
            }
            guard i < n else { continue }
            if updateGeometry {
                c.frame = CGRect(x: CGFloat(i) * w, y: 0, width: max(1, w - 1), height: bounds.height)
                layerMutations &+= 1
            }
            if !canCompare || lastKey[i] != key[i] {
                let packed = key[i]
                let r = CGFloat((packed >> 16) & 0xFF) / 255
                let g = CGFloat((packed >> 8) & 0xFF) / 255
                let b = CGFloat(packed & 0xFF) / 255
                c.backgroundColor = CGColor(srgbRed: r, green: g, blue: b, alpha: 1)
                layerMutations &+= 1
            }
        }
        lastKey = key
        lastBoundsSize = bounds.size
        lastCellCount = n
        CATransaction.commit()
    }

    func drawFixturesForTests(_ fixtures: [LightFixture], force: Bool = false) {
        buf.fixtures = fixtures
        draw(force: force, count: fixtures.count)
    }
}

/// Reused per-frame buffer (no allocation per frame).
final class LightRigBuffer {
    var fixtures: [LightFixture] = Array(repeating: LightFixture(), count: 16)
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}
