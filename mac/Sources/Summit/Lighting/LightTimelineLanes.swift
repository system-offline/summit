import AppKit
import PerformEngine
import SummitUI
import SwiftUI

/// [aklight] The timeline's lanes as one AppKit view: the lanes are drawn once per content change (the show, its
/// rendered strip, the drops lane, the picked build, the size) into a layer image with the same drawing code as
/// before; everything that moves while you point, drag or play is its own CALayer (hover line, build draft, picked
/// section outline, the builds hint, the deck's playhead on the display link). Hovering and dragging never touch
/// SwiftUI (the old Canvas re-rendered the whole timeline, and SwiftUI re-laid it out, on every mouse move).
/// Right-click is a native NSMenu built when it opens.
struct LightTimelineLanes: NSViewRepresentable {
    /// What the lane image shows; a new image only when this changes.
    struct Content: Equatable {
        var key: String
        var report: LightSyncReport?
        var wave: LightSyncWave?
        var ref: LightSyncRef?
        var pickedBuild: Double?
    }
    let content: Content
    /// Draws the lanes (the old Canvas body, without the hover-dependent bits).
    let draw: (GraphicsContext, CGSize) -> Void
    /// The empty Builds lane's hint; nil = none. Shown while `hintAlways` (no playhead) or while the pointer is over the lanes.
    let hint: ((GraphicsContext, CGSize) -> Void)?
    let hintAlways: Bool
    /// The picked section's outline, from the size.
    let pickedRect: (CGSize) -> CGRect?
    let deck: Int?
    let duration: Double
    let deckColor: Color
    let press: (CGPoint, CGSize) -> LightLanesDragMode
    /// The span a drag would make, as x positions (nil = none yet).
    let draftX: (LightLanesDrag, CGSize) -> (CGFloat, CGFloat)?
    let end: (LightLanesDrag, CGPoint, CGSize) -> Void
    let menu: (CGPoint, CGSize) -> [TrackMenuItem]

    func makeNSView(context: Context) -> LightLanesView { LightLanesView() }

    func updateNSView(_ v: LightLanesView, context: Context) {
        v.rep = self
        v.setPlayhead(deck: deck, duration: duration, color: NSColor(deckColor), active: context.environment.screenActive)
        if v.content != content { v.content = content; v.needsImage = true; v.needsLayout = true }
        v.refreshOverlays()
    }
}

enum LightLanesDragMode { case create, move(LightBuildSeg), resizeStart(LightBuildSeg), resizeEnd(LightBuildSeg), tap }
struct LightLanesDrag { var mode: LightLanesDragMode; var x0: CGFloat; var x: CGFloat }

final class LightLanesView: NSView {
    var rep: LightTimelineLanes?
    var content: LightTimelineLanes.Content?
    var needsImage = true
    private let image = CALayer(), hintL = CALayer(), pickedL = CALayer(), draftL = CALayer(), hoverL = CALayer()
    private var playhead: PerformPlayheadView?
    private var lastSize: CGSize = .zero
    private var hasHint = false
    private var hoverX: CGFloat?
    private var drag: LightLanesDrag?
    private var area: NSTrackingArea?
    /// [aklight] UI QA: how many times the lane image was drawn (hover / drag must not draw it).
    static var renders = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        layerContentsRedrawPolicy = .never
        for l in [image, hintL, pickedL, draftL, hoverL] {
            l.actions = ["position": NSNull(), "bounds": NSNull(), "hidden": NSNull(), "contents": NSNull(), "frame": NSNull()]
            l.anchorPoint = .zero
            layer?.addSublayer(l)
        }
        image.contentsGravity = .resize; hintL.contentsGravity = .resize
        pickedL.borderColor = NSColor(Tokens.hi).cgColor; pickedL.borderWidth = 1
        draftL.backgroundColor = NSColor(LightBuildLook.color.opacity(0.14)).cgColor
        draftL.borderColor = NSColor(LightBuildLook.color).cgColor; draftL.borderWidth = 1
        hoverL.backgroundColor = NSColor(Tokens.text.opacity(0.35)).cgColor
        for l in [hintL, pickedL, draftL, hoverL] { l.isHidden = true }
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(L("light.tl.title", en: "Show"))
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// Layer frames in this view's (flipped, top-left) coordinates.
    private func place(_ l: CALayer, _ r: CGRect) {
        l.frame = CGRect(x: r.minX, y: bounds.height - r.maxY, width: r.width, height: r.height)
    }

    private var lastBackingKey = ""
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let key = "\(window?.backingScaleFactor ?? 0)|\(window?.colorSpace?.localizedName ?? "")"
        guard key != lastBackingKey else { return }
        lastBackingKey = key
        needsImage = true; needsLayout = true
    }

    override func layout() {
        super.layout()
        let s = bounds.size
        image.frame = bounds; hintL.frame = bounds
        playhead?.frame = bounds
        if s != lastSize {
            let had = lastSize != .zero && image.contents != nil
            lastSize = s
            if had && !needsImage {
                // a resize (panel divider, window): the current image stretches for a moment and is redrawn once the
                // size has settled, not on every step of the drag
                resizeGen &+= 1
                let g = resizeGen
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in // ADR-0010
                    guard let self, self.resizeGen == g else { return }
                    self.renderImage(); self.refreshOverlays()
                }
            } else { needsImage = true }
        }
        if needsImage { renderImage() }
        refreshOverlays()
    }
    private var resizeGen = 0

    private func renderImage() {
        guard let rep, bounds.width > 1, bounds.height > 1 else { return }
        needsImage = false
        Self.renders += 1
        let s = bounds.size, scale = window?.backingScaleFactor ?? 2
        let draw = rep.draw
        let r = ImageRenderer(content: Canvas { ctx, size in draw(ctx, size) }.frame(width: s.width, height: s.height))
        r.scale = scale
        image.contents = r.cgImage
        if let hint = rep.hint {
            let h = ImageRenderer(content: Canvas { ctx, size in hint(ctx, size) }.frame(width: s.width, height: s.height))
            h.scale = scale
            hintL.contents = h.cgImage
            hasHint = true
        } else { hintL.contents = nil; hasHint = false }
    }

    func refreshOverlays() {
        guard let rep else { return }
        let s = bounds.size
        if rep.hint != nil, !hasHint { needsImage = true; needsLayout = true }
        hintL.isHidden = !(hasHint && rep.hint != nil && (rep.hintAlways || hoverX != nil))
        if let r = rep.pickedRect(s) { pickedL.isHidden = false; place(pickedL, r) } else { pickedL.isHidden = true }
        if let x = hoverX { hoverL.isHidden = false; place(hoverL, CGRect(x: x, y: 0, width: 1, height: s.height)) } else { hoverL.isHidden = true }
        if let d = drag, let (a, b) = rep.draftX(d, s) {
            draftL.isHidden = false
            place(draftL, CGRect(x: a, y: 0, width: max(2, b - a), height: s.height))
        } else { draftL.isHidden = true }
    }

    func setPlayhead(deck: Int?, duration: Double, color: NSColor, active: Bool) {
        let m = PerformModel.shared
        guard let deck else {
            if let p = playhead { m.removeSink(p); p.removeFromSuperview(); playhead = nil }
            return
        }
        let p = playhead ?? {
            let v = PerformPlayheadView(frame: bounds)
            v.autoresizingMask = [.width, .height]
            addSubview(v); playhead = v
            return v
        }()
        p.model = m; p.deck = deck; p.duration = duration; p.color = color
        m.setSink(p, suspended: !active)
        p.render(m)
    }

    // MARK: pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    private func pt(_ e: NSEvent) -> CGPoint { convert(e.locationInWindow, from: nil) }
    override func mouseEntered(with e: NSEvent) { hoverX = pt(e).x; refreshOverlays() }
    override func mouseMoved(with e: NSEvent) { hoverX = pt(e).x; refreshOverlays() }
    override func mouseExited(with e: NSEvent) { hoverX = nil; refreshOverlays() }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with e: NSEvent) {
        guard let rep else { return }
        let p = pt(e)
        drag = LightLanesDrag(mode: rep.press(p, bounds.size), x0: p.x, x: p.x)
    }
    override func mouseDragged(with e: NSEvent) {
        let p = pt(e)
        drag?.x = p.x
        if bounds.contains(p) { hoverX = p.x }
        refreshOverlays()
    }
    override func mouseUp(with e: NSEvent) {
        let st = drag
        drag = nil
        refreshOverlays()
        guard let st, let rep else { return }
        rep.end(st, pt(e), bounds.size)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let rep else { return nil }
        let items = rep.menu(pt(event), bounds.size)
        guard !items.isEmpty else { return nil }
        return SummitMenu.make(items)   // [menus] native, built at open
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil, let p = playhead { PerformModel.shared.removeSink(p) }
    }
}
