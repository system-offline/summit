import AppKit
import CoreText
import simd

/// Rasterises map labels once into a two-channel texture atlas (R = glyphs, G = a soft dark-halo mask), so the GPU can
/// draw, place and fade them with no per-frame text work. Built off the main thread whenever labels change
/// (space, rename, colour mode, toggles), never per frame. No pills or boxes: text with a halo, so it reads over stars.
enum MapLabelAtlas {
    struct Cell: Sendable { var uv: SIMD4<Float>; var sizePt: SIMD2<Float> }
    struct Result: @unchecked Sendable {
        var width: Int, height: Int
        var pixels: [UInt8]        // RG8
        var cells: [Cell]
        var padPt: Float
    }

    /// Fonts are resolved on the main thread (bundled fonts are registered there) and passed in.
    struct Fonts: @unchecked Sendable {
        var family: CTFont
        var leaf: CTFont
        @MainActor static func current() -> Fonts {
            let fam = NSFont(name: "Exo 2", size: 12.5).map { NSFontManager.shared.convert($0, toHaveTrait: .boldFontMask) }
                ?? NSFont.systemFont(ofSize: 12.5, weight: .semibold)
            let leaf = NSFont(name: "Inter", size: 10.5).flatMap { f -> NSFont? in
                let d = f.fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.medium]])
                return NSFont(descriptor: d, size: 10.5)
            } ?? NSFont.systemFont(ofSize: 10.5, weight: .medium)
            return Fonts(family: fam as CTFont, leaf: leaf as CTFont)
        }
    }

    static let padPt: Float = 8

    static func build(_ specs: [MapLabelSpec], fonts: Fonts, scale: CGFloat) -> Result? {
        guard !specs.isEmpty else { return nil }
        let s = max(scale, 1)
        let famFont = CTFontCreateCopyWithAttributes(fonts.family, CTFontGetSize(fonts.family) * s, nil, nil)
        let leafFont = CTFontCreateCopyWithAttributes(fonts.leaf, CTFontGetSize(fonts.leaf) * s, nil, nil)
        let white = CGColor(gray: 1, alpha: 1)
        struct Item { var line: CTLine; var w: CGFloat; var ascent: CGFloat; var descent: CGFloat }
        var items: [Item] = []
        for sp in specs.prefix(256) {
            let text = sp.big ? sp.text.uppercased() : sp.text
            let attrs: [NSAttributedString.Key: Any] = [
                NSAttributedString.Key(kCTFontAttributeName as String): sp.big ? famFont : leafFont,
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): white,
                NSAttributedString.Key(kCTKernAttributeName as String): (sp.big ? 1.3 : 0.2) * s,
            ]
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attrs))
            var a: CGFloat = 0, d: CGFloat = 0, l: CGFloat = 0
            let w = CGFloat(CTLineGetTypographicBounds(line, &a, &d, &l))
            items.append(Item(line: line, w: ceil(w), ascent: ceil(a), descent: ceil(d)))
        }
        let pad = CGFloat(padPt) * s
        let W = 2048
        var x: CGFloat = 0, y: CGFloat = 0, rowH: CGFloat = 0
        var rects: [CGRect] = []
        for it in items {
            let cw = min(it.w + 2 * pad, CGFloat(W)), ch = it.ascent + it.descent + 2 * pad
            if x + cw > CGFloat(W) { x = 0; y += rowH + 1; rowH = 0 }
            rects.append(CGRect(x: x, y: y, width: cw, height: ch))
            x += cw + 1; rowH = max(rowH, ch)
        }
        let H = max(Int(ceil(y + rowH)), 1)
        guard let glyph = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: W,
                                    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue),
              let halo = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: W,
                                   space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
        else { return nil }
        for c in [glyph, halo] { c.setFillColor(gray: 0, alpha: 1); c.fill(CGRect(x: 0, y: 0, width: W, height: H)); c.setShouldSmoothFonts(false) }
        halo.setShadow(offset: .zero, blur: 5 * s, color: white)
        halo.setStrokeColor(white)
        halo.setLineWidth(3.2 * s)
        halo.setLineJoin(.round)
        halo.setTextDrawingMode(.fillStroke)
        for (k, it) in items.enumerated() {
            let r = rects[k]
            // CG origin is bottom-left; memory row 0 is the top. Baseline inside the cell, from its top edge.
            let baseX = r.minX + pad
            let baseY = CGFloat(H) - (r.minY + pad + it.ascent)
            for c in [glyph, halo] {
                c.textPosition = CGPoint(x: baseX, y: baseY)
                CTLineDraw(it.line, c)
            }
        }
        guard let g = glyph.data, let h = halo.data else { return nil }
        let gp = g.bindMemory(to: UInt8.self, capacity: W * H), hp = h.bindMemory(to: UInt8.self, capacity: W * H)
        var px = [UInt8](repeating: 0, count: W * H * 2)
        for i in 0..<(W * H) { px[2 * i] = gp[i]; px[2 * i + 1] = hp[i] }
        let cells = rects.map { r in
            Cell(uv: SIMD4(Float(r.minX) / Float(W), Float(r.minY) / Float(H), Float(r.maxX) / Float(W), Float(r.maxY) / Float(H)),
                 sizePt: SIMD2(Float(r.width / s) - 2 * padPt, Float(r.height / s) - 2 * padPt))
        }
        return Result(width: W, height: H, pixels: px, cells: cells, padPt: padPt)
    }
}
