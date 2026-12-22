import AppKit
import SummitKit
import SummitUI

/// [rig] "No signal to the lights: ...  Reopen  x": one line where the user is looking (over the bottom of the stage, and
/// above the browser in Perform). It never moves the stage controls or the decks, and closing it only hides this loss.
@MainActor final class LightOutputNotice: PKView {
    static let height: CGFloat = 34
    private let icon = NSImageView()
    private let text = PKLabel("", font: PKFont.body(12), color: PKColor.hi)
    private lazy var reopen = PKFlatButton(L("light.notice.reopen", en: "Reopen"), kind: .outline) { LightModel.shared.reopenOutput() }
    private lazy var close = PKFlatButton("", icon: "xmark", kind: .ghost) { LightModel.shared.outputNoticeDismissed = true }
    private let line = PKHairline()
    private var obs: PKObservation?
    /// Shown or hidden: the owner lays out again.
    var onChange: (() -> Void)?
    private(set) var shown = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        layer?.backgroundColor = PKColor.bg.cgColor
        icon.image = LightStatusView.symbol("exclamationmark.triangle.fill", 12)
        icon.contentTintColor = PKColor.danger
        text.truncates = true
        line.color = PKColor.danger
        reopen.help = L("light.notice.reopen.h", en: "Try the output again now. Summit also retries by itself every second; the show keeps running meanwhile.")
        close.help = L("light.notice.close", en: "Hide this until the output is lost again")
        for v in [icon, text, reopen, close, line] as [NSView] { addSubview(v) }
        isHidden = true
        refresh()
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func refresh() {
        let t = LightModel.shared.outputNotice
        if let t { text.set(t, color: PKColor.hi); text.toolTip = t; needsLayout = true }
        guard (t != nil) != shown else { return }
        shown = t != nil
        isHidden = !shown
        onChange?()
    }

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height
        place(line, CGRect(x: 0, y: 0, width: W, height: 1))
        let s = icon.image?.size ?? CGSize(width: 14, height: 12)
        place(icon, CGRect(x: Tokens.s4, y: ((H - s.height) / 2).rounded(), width: s.width, height: s.height))
        let cw = close.idealWidth, rw = reopen.idealWidth, bh = reopen.idealHeight, by = ((H - bh) / 2).rounded()
        place(close, CGRect(x: W - Tokens.s3 - cw, y: by, width: cw, height: bh))
        place(reopen, CGRect(x: W - Tokens.s3 - cw - Tokens.s2 - rw, y: by, width: rw, height: bh))
        let x = Tokens.s4 + s.width + Tokens.s2
        text.place(in: CGRect(x: x, y: 0, width: max(0, W - Tokens.s3 - cw - 2 * Tokens.s2 - rw - x), height: H))
    }
}
