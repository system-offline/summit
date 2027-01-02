import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Live Perform-mode strip directly under the main control bar:
/// `[RIG ⌄] | [SHOW ⌄]  [Scheme swatches…]  [AUTO-CYCLE]`.
/// Clicking a Color Scheme button applies `OverrideKind::Scheme` on mouseDown (zero delay, ADR-0006).
@MainActor final class LightShowStripView: PKView {
    private let rigLabel = PKLabel(L("light.strip.rig", en: "Rig").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.2)
    private let rigPopup = LPopUp.make()
    private let sep1 = PKHairline()
    private let showLabel = PKLabel(L("light.strip.show", en: "Show").uppercased(), font: PKFont.label(10), color: PKColor.muted, kern: 1.2)
    private let showPopup = LPopUp.make()
    private let schemeScroll = NSScrollView()
    private let schemeHost = LFlippedView()
    private var schemeButtons: [LSchemeChipButton] = []
    private let sep2 = PKHairline()
    private let autoCycle = LFlatButton()
    private var obs: PKObservation?
    private var lastRigKey: String = ""
    private var lastShowKey: String = ""
    private var lastSchemeKey: String = ""

    static let height: CGFloat = 34

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSTokens.panel.withAlphaComponent(0.6).cgColor
        rigPopup.toolTip = L("light.strip.rigHelp", en: "Switch the active rig without dropping DMX output or stopping the show.")
        showPopup.toolTip = L("light.strip.showHelp", en: "Choose a Show (a curated subset of color schemes). Live color overrides every deck while keeping track movement and accents.")
        schemeScroll.hasHorizontalScroller = false
        schemeScroll.hasVerticalScroller = false
        schemeScroll.drawsBackground = false
        schemeScroll.borderType = .noBorder
        schemeScroll.documentView = schemeHost
        autoCycle.help = L("light.strip.autoCycleHelp", en: "When on, automatically advances to the next Color Scheme in the active Show whenever the lead deck changes track.")
        autoCycle.a11y = L("light.strip.autoCycle", en: "Auto-Cycle")
        autoCycle.action = {
            let s = LightingShowStore.shared
            s.setAutoCycle(!s.autoCycleEnabled)
        }
        for v in [rigLabel, rigPopup, sep1, showLabel, showPopup, schemeScroll, sep2, autoCycle] as [NSView] {
            addSubview(v)
        }
        uiAnchor("light.showStrip")
        LightRigModel.shared.loadSoon()
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }

    required init?(coder: NSCoder) { fatalError() }

    func setActive(_ on: Bool) {
        if on {
            if !LightRigModel.shared.loaded { LightRigModel.shared.loadSoon() }
            refresh()
        }
    }

    private func refresh() {
        let rig = LightRigModel.shared
        let store = LightingShowStore.shared
        let names = rig.names.isEmpty ? [rig.name] : rig.names
        let rigTitle = rig.name
        let rigKey = "\(rigTitle)|\(names.joined(separator: ","))"
        if rigKey != lastRigKey {
            lastRigKey = rigKey
            LPopUp.update(rigPopup, title: rigTitle, help: rigPopup.toolTip, itemsKey: rigKey) {
                var items = names.map { name in
                    LMenu.item(name, checked: name == LightRigModel.shared.name) {
                        LightRigModel.shared.choose(name)
                    }
                }
                items.append(LMenu.divider)
                items.append(LMenu.item(L("light.strip.editRigs", en: "Manage Rigs…")) {
                    LightModel.shared.openEdit(tab: .rigs)
                })
                return items
            }
        }

        let activeShow = store.activeShow
        let showTitle = activeShow?.name ?? "Show"
        let showKey = "\(activeShow?.id ?? "")|\(store.shows.map { "\($0.id):\($0.name):\($0.schemeIDs.count)" }.joined(separator: ","))"
        if showKey != lastShowKey {
            lastShowKey = showKey
            LPopUp.update(showPopup, title: showTitle, help: showPopup.toolTip, itemsKey: showKey) {
                var items = LightingShowStore.shared.shows.map { sh in
                    LMenu.item("\(sh.name) (\(sh.schemeIDs.count))", checked: sh.id == LightingShowStore.shared.activeShowID) {
                        LightingShowStore.shared.selectShow(sh.id)
                    }
                }
                items.append(LMenu.divider)
                items.append(LMenu.item(L("light.strip.editShows", en: "Edit Shows…")) {
                    LightModel.shared.openEdit(tab: .shows)
                })
                return items
            }
        }

        let schemeIDs = activeShow?.schemeIDs ?? []
        let activeScheme = store.activeSchemeID
        let schemeKey = "\(activeShow?.id ?? "")|\(activeScheme ?? "")|\(schemeIDs.joined(separator: ","))"
        if schemeKey != lastSchemeKey {
            lastSchemeKey = schemeKey
            rebuildSchemeButtons(schemeIDs, activeID: activeScheme)
        }

        autoCycle.face = .init(
            title: L("light.strip.autoCycle", en: "Auto-Cycle"),
            icon: "arrow.triangle.2.circlepath",
            kind: .outline,
            active: store.autoCycleEnabled
        )
        needsLayout = true
    }

    private func rebuildSchemeButtons(_ ids: [String], activeID: String?) {
        for b in schemeButtons { b.removeFromSuperview() }
        schemeButtons = []
        let catalog = LSchemeCatalog.shared
        for id in ids {
            let scheme = catalog?.scheme(id)
            let name = scheme.map(LSchemeCatalog.name) ?? id.replacingOccurrences(of: "_", with: " ").capitalized
            let colors: [NSColor] = scheme.map { s in
                s.swatches.prefix(4).map { sw in
                    NSColor(red: CGFloat(sw.rgb[0]) / 255, green: CGFloat(sw.rgb[1]) / 255, blue: CGFloat(sw.rgb[2]) / 255, alpha: 1)
                }
            } ?? [PKColor.sign]
            let btn = LSchemeChipButton(title: name, swatches: colors, active: id == activeID)
            btn.toolTip = scheme.map(LSchemeCatalog.summary) ?? name
            btn.onPress = {
                LightingShowStore.shared.selectScheme(id)
            }
            schemeHost.addSubview(btn)
            schemeButtons.append(btn)
        }
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        let px = PKHairline.px(self)
        func cy(_ ch: CGFloat) -> CGFloat { ((h - ch) / 2).rounded(.toNearestOrEven) }
        var x: CGFloat = Tokens.s4

        rigLabel.place(x: x, midY: h / 2); x += rigLabel.trackedWidth + 6
        let rs = LPopUp.size(rigPopup)
        placeAligned(rigPopup, CGRect(x: x, y: cy(rs.height), width: rs.width, height: rs.height)); x += rs.width + Tokens.s3
        place(sep1, CGRect(x: x, y: cy(16), width: px, height: 16)); x += px + Tokens.s3

        showLabel.place(x: x, midY: h / 2); x += showLabel.trackedWidth + 6
        let ss = LPopUp.size(showPopup)
        placeAligned(showPopup, CGRect(x: x, y: cy(ss.height), width: ss.width, height: ss.height)); x += ss.width + Tokens.s3

        let acW = autoCycle.idealWidth
        let acX = max(x + Tokens.s2, bounds.width - Tokens.s4 - acW)
        place(autoCycle, CGRect(x: acX, y: cy(22), width: acW, height: 22))
        let sep2X = acX - Tokens.s3 - px
        place(sep2, CGRect(x: sep2X, y: cy(16), width: px, height: 16))

        let scrollW = max(0, sep2X - Tokens.s2 - x)
        place(schemeScroll, CGRect(x: x, y: 0, width: scrollW, height: h))
        var bx: CGFloat = 0
        for b in schemeButtons {
            let bw = b.idealWidth
            b.frame = CGRect(x: bx, y: cy(22), width: bw, height: 22)
            bx += bw + 6
        }
        schemeHost.frame = CGRect(x: 0, y: 0, width: max(scrollW, bx), height: h)
    }
}

/// Color Scheme button with inline color swatches. Triggers immediately on mouseDown (ADR-0006).
@MainActor final class LSchemeChipButton: PKView {
    let titleText: String
    let swatches: [NSColor]
    var isActive: Bool { didSet { if isActive != oldValue { needsDisplay = true } } }
    var onPress: () -> Void = {}
    private var hover = false { didSet { if hover != oldValue { needsDisplay = true } } }
    static var font: NSFont { PKFont.label(9.5) }

    init(title: String, swatches: [NSColor], active: Bool) {
        self.titleText = title
        self.swatches = swatches
        self.isActive = active
        super.init(frame: .zero)
        keepsContents = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(title)
    }
    required init?(coder: NSCoder) { fatalError() }

    var idealWidth: CGFloat {
        let swW = swatches.isEmpty ? 0 : CGFloat(swatches.count) * 7 + CGFloat(max(0, swatches.count - 1)) * 1 + 6
        return ceil(7 + swW + PKFont.width(titleText.uppercased(), Self.font, kern: 0.7) + 8)
    }

    override func draw(_ r: NSRect) {
        let b = bounds
        let fill: NSColor? = isActive ? PKColor.sign.withAlphaComponent(0.24) : hover ? PKColor.tube.withAlphaComponent(0.09) : nil
        let border: NSColor = isActive ? PKColor.sign : PKColor.line.withAlphaComponent(hover ? 0.9 : 0.6)
        if let fill {
            fill.setFill()
            NSBezierPath(roundedRect: b, xRadius: Tokens.radius, yRadius: Tokens.radius).fill()
        }
        border.setStroke()
        let path = NSBezierPath(roundedRect: b.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius - 0.5, yRadius: Tokens.radius - 0.5)
        path.lineWidth = isActive ? 1.25 : 1
        path.stroke()

        var x: CGFloat = 7
        if !swatches.isEmpty {
            let swY = ((b.height - 9) / 2).rounded()
            for col in swatches {
                col.setFill()
                let rect = CGRect(x: x, y: swY, width: 7, height: 9)
                rect.fill()
                NSColor.black.withAlphaComponent(0.35).setStroke()
                NSBezierPath(rect: rect.insetBy(dx: 0.25, dy: 0.25)).stroke()
                x += 8
            }
            x += 5
        }
        PKDraw.text(titleText.uppercased(), Self.font, color: isActive ? PKColor.hi : PKColor.text, kern: 0.7, x: x, midY: b.midY)
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with e: NSEvent) {
        if let age = Optional(ProcessInfo.processInfo.systemUptime - e.timestamp), age > 0.15 { return }
        onPress()
    }
    override func accessibilityPerformPress() -> Bool { onPress(); return true }
    override func updateTrackingAreas() { super.updateTrackingAreas(); PKHover.track(self) }
    override func mouseEntered(with e: NSEvent) { hover = true }
    override func mouseExited(with e: NSEvent) { hover = false }
}

/// SwiftUI wrapper for `LightShowStripView` (used by `LightScreen`).
struct LightShowStripBar: NSViewRepresentable {
    func makeNSView(context: Context) -> LightShowStripView { LightShowStripView() }
    func updateNSView(_ v: LightShowStripView, context: Context) { v.setActive(context.environment.screenActive) }
    func sizeThatFits(_ p: ProposedViewSize, nsView v: LightShowStripView, context: Context) -> CGSize? {
        CGSize(width: p.width ?? 1200, height: LightShowStripView.height)
    }
}
