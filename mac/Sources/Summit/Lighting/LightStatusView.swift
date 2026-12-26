import AppKit
import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// [aklight] The Lighting status line in AppKit (was `LightStatusLine`, SwiftUI): venue, follow source and its
/// per-deck status, render rate and time, output health. Same row: 16 pt margins, 12 pt spacing, 28 pt high. The
/// venue goes first (whole, else name and fixture count, else that cut), the source status gives way before it.
/// Built in one main-thread pass of a few ms (the screen's prebuild runs while decks may play).
@MainActor final class LightStatusView: PKView {
    private var m: LightModel { LightModel.shared }
    var narrow = false { didSet { if narrow != oldValue { refresh() } } }

    private let icon = NSImageView()
    private let venue = PKLabel("", font: PKFont.body(11), color: PKColor.muted)
    private let rule = PKHairline()
    private let source = LPopUp.make()
    private let sourceText = PKLabel("", font: PKFont.body(11), color: PKColor.muted)
    private let fps = PerformLiveLabel(font: LiveFont.mono(10.5), align: .left)
    private let micros = PerformLiveLabel(font: LightRenderMicrosLabel.font, align: .right)
    private let healthIcon = NSImageView()
    private let health = PKLabel("", font: PKFont.body(11), color: PKColor.faint)
    private let off = PKLabel("", font: PKFont.body(11), color: PKColor.faint)
    private var venueFull = "", venueShort = ""
    private var obs: PKObservation?

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.masksToBounds = true   // .clipped()
        icon.image = Self.symbol("rectangle.3.group", 10)
        icon.contentTintColor = PKColor.faint
        venue.truncates = true
        venue.passThrough = false
        sourceText.truncates = true
        health.truncates = true
        rule.color = NSTokens.line
        fps.model = PerformModel.shared
        fps.provider = { _ in
            let f = LightModel.shared.fps
            return (String(format: "%.0f fps", f), f >= 40 ? NSColor(Tokens.green) : NSTokens.tube)
        }
        fps.toolTip = L("light.fps.help", en: "Lighting render rate (target 44 per second)")
        micros.model = PerformModel.shared
        micros.provider = { _ in (String(format: "%.0f µs", LightModel.shared.renderMicros), NSColor(Tokens.faint)) }
        micros.toolTip = L("light.us.help", en: "Render + send time per frame")
        source.toolTip = L("light.follow.help", en: "Which decks the lights follow. Summit decks: this app's players. Pro DJ Link: CDJ-3000s on the network (shows load for tracks matched to your library; others get the autoloop).")
        off.set(L("light.status.off", en: "Not running"))
        for v in [icon, venue, rule, source, sourceText, fps, micros, healthIcon, health, off] as [NSView] { addSubview(v) }
        uiAnchor("light.status", fit: false)
        // Ideal sizes are recorded in layout (the labels have no intrinsic size).
        fps.uiAnchor("light.status.fps", fit: false)
        micros.uiAnchor("light.status.us", fit: false)
        health.uiAnchor("light.status.health", fit: false)
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Shown / hidden with the screen: the readouts stop while hidden.
    func setActive(_ on: Bool) { LightSinks.suspend(self, !on) }

    static func symbol(_ name: String, _ size: CGFloat) -> NSImage? {
        NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: .regular))
    }

    private func refresh() {
        let m = self.m
        // Venue
        if let v = m.venue {
            venueShort = L("light.venue.short", en: "{name} · {n} fixtures", ["name": v.name, "n": v.fixtures.count])
            let counts = Dictionary(grouping: v.fixtures, by: \.kind).map { (LightNames.kind($0.key, $0.value.count), $0.value.count) }
                .sorted { $0.1 > $1.1 }.map(\.0).joined(separator: ", ")
            let unis = Set(v.fixtures.map(\.universe)).sorted().map { String($0 + 1) }.joined(separator: ", ")
            venueFull = L("light.venue", en: "Venue {name} · {counts} · DMX {u}", ["name": v.name, "counts": counts, "u": unis])
        } else {
            venueShort = L("light.venue.none.short", en: "Venue MAIN: not imported yet")
            venueFull = L("light.venue.none", en: "Venue MAIN is imported from SoundSwitch when Lighting first turns on")
        }
        let tip = [venueFull, m.venueSource ?? ""].filter { !$0.isEmpty }.joined(separator: "\n")
        if venue.toolTip != tip { venue.toolTip = tip }
        // Follow source
        LPopUp.update(source, title: L("light.follow", en: "Follow: {s}", ["s": LightNames.source(m.source)]),
                      help: source.toolTip, itemsKey: AnyHashable(m.source.hashValue)) {
            let m = LightModel.shared
            return [Lighting.Source.engine, .prodjlink].map { s in LMenu.item(LightNames.source(s), checked: m.source == s) { m.setSource(s) } }
        }
        var st = ""
        var stColor = PKColor.muted
        if m.isOn, let s = m.sourceStatus {
            let decks = s.decks.enumerated().filter { !$0.element.why.isEmpty }.map { i, d in
                "\(d.player.map { "CDJ \($0)" } ?? performDeckLetter(i)) \(LightNames.sourceWhy(d.why))"
            }
            let link = s.source == .prodjlink && !s.link_running ? L("light.src.noLink", en: "Pro DJ Link is off: following Summit's decks") : nil
            st = ([link].compactMap { $0 } + decks).joined(separator: "  ·  ")
            if link != nil { stColor = PKColor.danger }
        }
        sourceText.set(st, color: stColor)
        // Output health
        var hIcon: String?
        if m.output == .none {
            health.set(L("light.health.none", en: "No output"), color: PKColor.faint)
            health.toolTip = nil
        } else if let e = m.outputError {
            hIcon = "exclamationmark.triangle.fill"
            health.set(L("light.health.lost", en: "No signal"), color: PKColor.danger)   // [rig] the reason is on the notice and in the tooltip: a long one ran over the menu
            health.toolTip = e
        } else {
            hIcon = m.outputOK ? "checkmark.circle.fill" : "clock"
            health.set(m.outputOK ? L("light.health.ok", en: "{o} OK", ["o": m.outputName ?? LightNames.output(m.output)])
                                  : L("light.health.wait", en: "{o} connecting…", ["o": LightNames.output(m.output)]),
                       color: m.outputOK ? PKColor.green : PKColor.tube)
            health.toolTip = nil
        }
        if healthIconName != hIcon {
            healthIconName = hIcon
            healthIcon.image = hIcon.flatMap { Self.symbol($0, 10) }
        }
        healthIcon.contentTintColor = health.textColor
        let on = m.isOn
        show(fps, on); show(micros, on && !narrow); show(health, on); show(healthIcon, on && hIcon != nil); show(off, !on)
        show(sourceText, !narrow && !st.isEmpty)
        needsLayout = true
    }
    private var healthIconName: String?

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height, mid = H / 2
        let sp = Tokens.s3
        let f = PKFont.body(11)
        let iconW: CGFloat = icon.image?.size.width ?? 10
        let ss = LPopUp.size(source)
        // The right group.
        var right: [(NSView, CGFloat)] = []
        let fpsW = LiveFont.width("00 fps", LiveFont.mono(10.5))
        if !fps.isHidden { right.append((fps, fpsW)) }
        if !micros.isHidden { right.append((micros, LightRenderMicrosLabel.width)) }
        let hw = health.ideal.width + (healthIcon.isHidden ? 0 : (healthIcon.image?.size.width ?? 10) + 5)
        if !health.isHidden { right.append((health, hw)) }
        if !off.isHidden { right.append((off, off.ideal.width)) }
        let rightW = right.reduce(0) { $0 + $1.1 } + CGFloat(max(0, right.count - 1)) * sp
        // Left: icon, venue, rule, menu, source text; then the spacer (≥ 8) and the right group.
        let fixed = iconW + sp + sp + 1 + sp + ss.width
        let avail = W - 2 * Tokens.s4 - fixed - (sp + Tokens.s2 + sp) - rightW
        let fullW = PKFont.width(venueFull, f), shortW = PKFont.width(venueShort, f)
        // [aklight3] The venue gives way to the source text ("Pro DJ Link not running" is a warning: never truncated while
        // the short venue would make room for it).
        let srcW = sourceText.isHidden ? 0 : sourceText.ideal.width + sp
        let (vText, vW): (String, CGFloat) = fullW + srcW <= avail ? (venueFull, fullW) : (venueShort, min(shortW, max(0, avail)))
        venue.set(vText)
        var x = Tokens.s4
        place(icon, CGRect(x: x, y: (mid - (icon.image?.size.height ?? 10) / 2).rounded(), width: iconW, height: icon.image?.size.height ?? 10)); x += iconW + sp
        venue.place(in: CGRect(x: x, y: 0, width: vW, height: H)); x += vW + sp
        place(rule, CGRect(x: x, y: (mid - 7).rounded(), width: 1, height: 14)); x += 1 + sp
        place(source, CGRect(x: x, y: (mid - ss.height / 2).rounded(), width: ss.width, height: ss.height)); x += ss.width
        if !sourceText.isHidden {
            let rest = avail - vW - sp
            sourceText.isHidden = rest < 8
            if rest >= 8 { sourceText.place(in: CGRect(x: x + sp, y: 0, width: min(sourceText.ideal.width, rest), height: H)) }
        }
        var rx = W - Tokens.s4 - rightW
        for (v, w) in right {
            if v === fps {
                let th = LiveFont.textHeight(10.5)
                place(fps, CGRect(x: rx - 2, y: (mid - th / 2).rounded() - 2, width: w + 4, height: th))
            } else if v === micros {
                let h = ceil(LightRenderMicrosLabel.font.ascender - LightRenderMicrosLabel.font.descender + LightRenderMicrosLabel.font.leading) + 1
                place(micros, CGRect(x: rx, y: (mid - h / 2).rounded(), width: w, height: h))
            } else if v === health {
                var hx = rx
                if !healthIcon.isHidden, let img = healthIcon.image {
                    place(healthIcon, CGRect(x: hx, y: (mid - img.size.height / 2).rounded(), width: img.size.width, height: img.size.height))
                    hx += img.size.width + 5
                }
                health.place(in: CGRect(x: hx, y: 0, width: health.ideal.width, height: H))
            } else if let l = v as? PKLabel {
                l.place(in: CGRect(x: rx, y: 0, width: w, height: H))
            }
            rx += w + sp
        }
        if UIAnchors.enabled {   // what each readout needs (its text's box), for the fit tests
            UIAnchors.ideals["light.status.fps"] = CGSize(width: fpsW, height: LiveFont.textHeight(10.5))
            UIAnchors.ideals["light.status.us"] = micros.frame.size
            UIAnchors.ideals["light.status.health"] = CGSize(width: health.ideal.width, height: health.frame.height)
        }
    }
}
