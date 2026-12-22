import AppKit
import CoreText
import QuartzCore

/// [swcpu] One line of text whose digits change while playing (times, tempo, loudness), without text layout or drawing.
/// The line is laid out once per shape ("0:00.0", "+0.00%"): the fixed characters are one picture, each digit a small layer
/// showing a ready-made picture of its glyph, and a new value swaps the pictures of the digits that changed.
///
/// The pictures must equal what the text system draws. Each shape is composed once from its pieces and compared with the
/// full drawing; if they differ (a font whose digits have different widths, text cut by its box), the whole line is drawn
/// again for each new string, as before.
@MainActor
final class LiveDigits {
    let root = CALayer()
    private let base = CALayer()
    private var cells: [CALayer] = []

    /// What the line looks like, apart from its text.
    struct Style: Hashable {
        var font: NSFont
        var color: CGColor
        var size: CGSize
        var scale: CGFloat
        /// How the caller places the line (its alignment, an x).
        var place: String
    }

    /// One digit's place: its box in pixels from the top left, and the glyph and origin for each value.
    private struct Cell { var index: Int; var x, y, w, h: Int; var glyphs: [CGGlyph]; var origin: CGPoint }
    private final class Shape {
        let base: CGImage?
        let cells: [Cell]
        init(base: CGImage?, cells: [Cell]) { self.base = base; self.cells = cells }
    }
    private struct ShapeKey: Hashable { var style: Style; var template: [UInt8] }
    private struct GlyphKey: Hashable { var font: NSFont; var color: CGColor; var glyph: CGGlyph; var x, y: Double; var w, h: Int; var scale: CGFloat }
    private enum Known { case digits(Shape), whole }
    private static var shapes: [ShapeKey: Known] = [:]
    private static var glyphs: [GlyphKey: CGImage] = [:]

    /// Work done (tests): shapes laid out, whole lines drawn, digit pictures swapped.
    static private(set) var layouts = 0, wholeDraws = 0, swaps = 0, triesMade = 0

    private var style: Style?
    private var shape: Shape?
    private var template: [UInt8] = []
    private var shown: [UInt8] = []

    init() {
        let none: [String: any CAAction] = ["position": NSNull(), "bounds": NSNull(), "contents": NSNull(), "hidden": NSNull(), "sublayers": NSNull()]
        for l in [root, base] { l.actions = none; l.anchorPoint = .zero }
        root.masksToBounds = true
        root.addSublayer(base)
    }

    @inline(__always) private static func isDigit(_ b: UInt8) -> Bool { b >= 48 && b <= 57 }

    /// Shows `s`. `draw` draws a whole line into the current (flipped) graphics context of the style's size; `left` is the
    /// line's x for its width.
    func show(_ s: String, _ st: Style, space: CGColorSpace, kern: CGFloat = 0, left: (CGFloat) -> CGFloat, draw: (String) -> Void) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let new = Array(s.utf8)
        // The usual case: same shape, some digits moved on.
        if st == style, let shape, new.count == template.count, zip(new, template).allSatisfy({ $1 == 48 ? Self.isDigit($0) : $0 == $1 }) {
            for (c, l) in zip(shape.cells, cells) where new[c.index] != shown[c.index] {
                l.contents = Self.picture(c, Int(new[c.index] - 48), st, space)
                Self.swaps += 1
            }
            shown = new
            return
        }
        let resized = st.size != style?.size || st.scale != style?.scale
        style = st; shown = new
        if resized {
            root.frame = CGRect(origin: root.frame.origin, size: st.size)
            base.contentsScale = st.scale
        }
        let t = new.map { Self.isDigit($0) ? UInt8(48) : $0 }
        let key = ShapeKey(style: st, template: t)
        let known: Known
        if let k = Self.shapes[key] { known = k } else {
            if Self.shapes.count > 200 { Self.shapes.removeAll() }
            known = Self.lay(t, st, space, kern, left, draw)
            Self.shapes[key] = known
        }
        switch known {
        case .digits(let sh):
            shape = sh; template = t
            put(base, sh.base, Self.box(st))
            while cells.count < sh.cells.count {
                let l = CALayer(); l.actions = base.actions; l.anchorPoint = .zero
                cells.append(l); root.addSublayer(l)
            }
            for (i, l) in cells.enumerated() {
                guard i < sh.cells.count else { l.isHidden = true; continue }
                let c = sh.cells[i], k = st.scale
                l.isHidden = false; l.contentsScale = k
                put(l, Self.picture(c, Int(new[c.index] - 48), st, space), CGRect(x: CGFloat(c.x) / k, y: CGFloat(c.y) / k, width: CGFloat(c.w) / k, height: CGFloat(c.h) / k))
            }
        case .whole:
            shape = nil; template = []
            for l in cells { l.isHidden = true }
            Self.wholeDraws += 1
            put(base, Self.image(st, space) { _ in draw(s) }, Self.box(st))
        }
    }

    private func put(_ l: CALayer, _ img: CGImage?, _ r: CGRect) { l.contents = img; if l.frame != r { l.frame = r } }

    // MARK: pictures

    private static func context(_ w: Int, _ h: Int, _ space: CGColorSpace) -> CGContext? {
        guard w > 0, h > 0 else { return nil }
        return CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                         bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
    }

    /// The picture's frame: whole pixels, so a box of half a point isn't resampled.
    private static func box(_ st: Style) -> CGRect {
        CGRect(x: 0, y: 0, width: (st.size.width * st.scale).rounded() / st.scale, height: (st.size.height * st.scale).rounded() / st.scale)
    }

    /// A picture of the whole box, `body` drawing in points from the top left as in a flipped view.
    private static func image(_ st: Style, _ space: CGColorSpace, _ body: (CGContext) -> Void) -> CGImage? {
        let w = Int((st.size.width * st.scale).rounded()), h = Int((st.size.height * st.scale).rounded())
        guard let c = context(w, h, space) else { return nil }
        c.translateBy(x: 0, y: CGFloat(h)); c.scaleBy(x: st.scale, y: -st.scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: true)
        body(c)
        NSGraphicsContext.restoreGraphicsState()
        return c.makeImage()
    }

    private static func glyph(_ c: CGContext, _ g: CGGlyph, _ st: Style, at p: CGPoint) {   // p: pixels from the bottom left
        c.saveGState()
        c.scaleBy(x: st.scale, y: st.scale)
        c.setFillColor(st.color)
        c.textMatrix = .identity
        var g = g, q = CGPoint(x: p.x / st.scale, y: p.y / st.scale)
        CTFontDrawGlyphs(st.font as CTFont, &g, &q, 1, c)
        c.restoreGState()
    }

    private static func picture(_ cell: Cell, _ v: Int, _ st: Style, _ space: CGColorSpace) -> CGImage? {
        let k = GlyphKey(font: st.font, color: st.color, glyph: cell.glyphs[v], x: Double(cell.origin.x), y: Double(cell.origin.y), w: cell.w, h: cell.h, scale: st.scale)
        if let i = glyphs[k] { return i }
        if glyphs.count > 4000 { glyphs.removeAll() }
        guard let c = context(cell.w, cell.h, space) else { return nil }
        glyph(c, cell.glyphs[v], st, at: cell.origin)
        let i = c.makeImage()
        glyphs[k] = i
        return i
    }

    // MARK: layout, once per shape

    private struct Placed { var glyph: CGGlyph; var at: CGPoint; var index: Int; var font: CTFont }
    private static func line(_ s: String, _ st: Style, _ kern: CGFloat) -> (glyphs: [Placed], width: CGFloat) {
        var a: [NSAttributedString.Key: Any] = [.font: st.font]
        if kern != 0 { a[.kern] = kern }
        let l = CTLineCreateWithAttributedString(NSAttributedString(string: s, attributes: a))
        var out: [Placed] = []
        for r in CTLineGetGlyphRuns(l) as! [CTRun] {
            let n = CTRunGetGlyphCount(r)
            var g = [CGGlyph](repeating: 0, count: n), p = [CGPoint](repeating: .zero, count: n), ix = [CFIndex](repeating: 0, count: n)
            CTRunGetGlyphs(r, CFRange(), &g); CTRunGetPositions(r, CFRange(), &p); CTRunGetStringIndices(r, CFRange(), &ix)
            let f = (CTRunGetAttributes(r) as NSDictionary)[kCTFontAttributeName] as! CTFont
            for i in 0..<n { out.append(Placed(glyph: g[i], at: p[i], index: ix[i], font: f)) }
        }
        return (out, CTLineGetTypographicBounds(l, nil, nil, nil))
    }

    private static func lay(_ t: [UInt8], _ st: Style, _ space: CGColorSpace, _ kern: CGFloat, _ left: (CGFloat) -> CGFloat, _ draw: (String) -> Void) -> Known {
        layouts += 1
        let text = String(decoding: t, as: UTF8.self)
        let W = Int((st.size.width * st.scale).rounded()), H = Int((st.size.height * st.scale).rounded())
        guard W > 0, H > 0, t.contains(48) else { return .whole }
        // UTF-16 positions of the digits ↔ their bytes (the fixed characters may be wider than a byte: "−", "·").
        let u16 = Array(text.utf16)
        let digits16 = u16.indices.filter { u16[$0] == 48 }, digits8 = t.indices.filter { t[$0] == 48 }
        // Ten layouts of the shape, one per value: the same places every time, or it can't be pieced together.
        let lines = (0..<10).map { v in line(text.replacingOccurrences(of: "0", with: "\(v)"), st, kern) }
        let z = lines[0]
        for l in lines { guard l.glyphs.count == z.glyphs.count, zip(l.glyphs, z.glyphs).allSatisfy({ $0.index == $1.index && abs($0.at.x - $1.at.x) < 0.001 && $0.at.y == $1.at.y }) else { return .whole } }
        for d in digits16 where z.glyphs.filter({ $0.index == d }).count != 1 { return .whole }
        let x0 = left(z.width)
        guard let full = image(st, space, { _ in draw(text) }).flatMap(bytes) else { return .whole }
        // The baseline: tried a pixel at a time around the font's own place until the pieces equal the full drawing.
        let mid = (st.size.height + st.font.ascender + st.font.descender) / 2 * st.scale   // from the top
        // (Lines of one font sit the same way in boxes of one height: later shapes start with the baseline found before.)
        let place = BaselineKey(font: st.font, height: st.size.height, scale: st.scale)
        let tries = (baselines[place].map { [$0] } ?? []) + (0...(2 * Int(8 * st.scale))).map { k in Int(mid.rounded()) + (k % 2 == 0 ? k / 2 : -(k + 1) / 2) }
        for top in tries {
            let by = CGFloat(H - top)
            let fixed = image(st, space) { c in
                c.saveGState()
                c.concatenate(c.ctm.inverted())
                c.setFillColor(st.color); c.textMatrix = .identity; c.scaleBy(x: st.scale, y: st.scale)
                for g in z.glyphs where u16[g.index] != 48 {
                    var gg = g.glyph, p = CGPoint(x: x0 + g.at.x, y: by / st.scale + g.at.y)
                    CTFontDrawGlyphs(g.font, &gg, &p, 1, c)
                }
                c.restoreGState()
            }
            var cells: [Cell] = []
            for (d16, d8) in zip(digits16, digits8) {
                let per = lines.compactMap { l in l.glyphs.first { $0.index == d16 } }
                var gs = per.map(\.glyph)
                let ink = CTFontGetBoundingRectsForGlyphs(st.font as CTFont, .default, &gs, nil, gs.count)
                let px = (x0 + per[0].at.x) * st.scale, py = by + per[0].at.y * st.scale
                let l = Int((px + ink.minX * st.scale).rounded(.down)) - 2, r = Int((px + ink.maxX * st.scale).rounded(.up)) + 2
                let b = Int((py + ink.minY * st.scale).rounded(.down)) - 2, u = Int((py + ink.maxY * st.scale).rounded(.up)) + 2
                cells.append(Cell(index: d8, x: l, y: H - u, w: r - l, h: u - b, glyphs: gs, origin: CGPoint(x: px - CGFloat(l), y: py - CGFloat(b))))
            }
            guard let c = context(W, H, space) else { return .whole }
            if let fixed { c.draw(fixed, in: CGRect(x: 0, y: 0, width: W, height: H)) }
            c.interpolationQuality = .none
            for cell in cells { if let p = picture(cell, 0, st, space) { c.draw(p, in: CGRect(x: cell.x, y: H - cell.y - cell.h, width: cell.w, height: cell.h)) } }
            triesMade += 1
            if let got = c.makeImage().flatMap(bytes), same(got, full) {
                baselines[place] = top
                return .digits(Shape(base: fixed, cells: cells))
            }
        }
        return .whole
    }

    private struct BaselineKey: Hashable { var font: NSFont; var height, scale: CGFloat }
    private static var baselines: [BaselineKey: Int] = [:]

    private static func same(_ a: [UInt8], _ b: [UInt8]) -> Bool {
        guard a.count == b.count else { return false }
        return a.withUnsafeBufferPointer { p in b.withUnsafeBufferPointer { q in
            for i in 0..<p.count where abs(Int(p[i]) - Int(q[i])) > 2 { return false }
            return true
        } }
    }
    private static func bytes(_ i: CGImage) -> [UInt8]? { i.dataProvider?.data.map { [UInt8]($0 as Data) } }
}
