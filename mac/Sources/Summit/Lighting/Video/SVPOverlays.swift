import AppKit
import CoreText
import CoreVideo
import Foundation

/// Title card, lower thirds and end card, drawn on the rendered frames (EDL.md section 5: "Summit's type, no boxes,
/// a hairline at most"). Each overlay is set once with Core Text into a band of the frame, converted to
/// BT.709 video-range Y′CbCr terms, then blended into each frame's planes on the CPU with its fade. Deterministic.
final class SVPOverlayDrawer {
    private struct Band {
        let overlay: SVPOverlay
        let y0: Int, h: Int
        /// Per pixel (W × h): alpha and the premultiplied luma term in 10-bit code values.
        var a: [Float], yTerm: [Float]
        /// Per 2 × 2 block (W/2 × h/2): mean alpha, Cb and Cr terms.
        var ca: [Float], cb: [Float], cr: [Float]
        /// Premultiplied BGRA8 for RGB outputs.
        var bgra: [UInt8]
    }

    let width: Int, height: Int
    private var bands: [Band] = []

    init(overlays: [SVPOverlay], width: Int, height: Int) {
        self.width = width
        self.height = height
        bands = overlays.compactMap { Self.band($0, width, height) }
    }

    var isEmpty: Bool { bands.isEmpty }

    /// Opacity of an overlay at program time t (ms), with its fades.
    static func opacity(_ o: SVPOverlay, atMs t: Double) -> Float {
        guard t >= o.startMs, t < o.endMs else { return 0 }
        let f = max(o.fadeMs, 1)
        let x = min((t - o.startMs) / f, (o.endMs - t) / f, 1)
        let s = max(0, min(1, x))
        return Float(s * s * (3 - 2 * s))
    }

    /// Draw every overlay visible at `tMs` into the buffer (x420 or 32BGRA).
    func draw(into pb: CVPixelBuffer, atMs tMs: Double) {
        let live = bands.compactMap { b -> (Band, Float)? in
            let f = Self.opacity(b.overlay, atMs: tMs)
            return f > 0.001 ? (b, f) : nil
        }
        guard !live.isEmpty else { return }
        CVPixelBufferLockBaseAddress(pb, [])
        defer { CVPixelBufferUnlockBaseAddress(pb, []) }
        let fmt = CVPixelBufferGetPixelFormatType(pb)
        for (b, f) in live {
            if fmt == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange || fmt == kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange {
                blendYUV10(pb, b, f, chromaFullHeight: fmt == kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange)
            } else if fmt == kCVPixelFormatType_32BGRA {
                blendBGRA(pb, b, f)
            }
        }
    }

    private func blendYUV10(_ pb: CVPixelBuffer, _ b: Band, _ f: Float, chromaFullHeight: Bool) {
        guard let yBase = CVPixelBufferGetBaseAddressOfPlane(pb, 0), let cBase = CVPixelBufferGetBaseAddressOfPlane(pb, 1) else { return }
        let yStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 0) / 2, cStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 1) / 2
        let Y = yBase.assumingMemoryBound(to: UInt16.self), C = cBase.assumingMemoryBound(to: UInt16.self)
        let W = width
        for r in 0..<b.h {
            let row = Y + (b.y0 + r) * yStride
            for x in 0..<W {
                let i = r * W + x
                let a = b.a[i]
                if a <= 0 { continue }
                let v = Float(row[x] >> 6) * (1 - a * f) + b.yTerm[i] * f
                row[x] = UInt16(max(0, min(1023, v.rounded()))) << 6
            }
        }
        let cw = W / 2, ch = b.h / 2
        for r in 0..<ch {
            let rows = chromaFullHeight ? [b.y0 + 2 * r, b.y0 + 2 * r + 1] : [(b.y0 / 2) + r]
            for x in 0..<cw {
                let i = r * cw + x
                let a = b.ca[i]
                if a <= 0 { continue }
                for cy in rows {
                    let p = C + cy * cStride + 2 * x
                    let u = Float(p[0] >> 6) * (1 - a * f) + b.cb[i] * f
                    let v = Float(p[1] >> 6) * (1 - a * f) + b.cr[i] * f
                    p[0] = UInt16(max(0, min(1023, u.rounded()))) << 6
                    p[1] = UInt16(max(0, min(1023, v.rounded()))) << 6
                }
            }
        }
    }

    private func blendBGRA(_ pb: CVPixelBuffer, _ b: Band, _ f: Float) {
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
        let stride = CVPixelBufferGetBytesPerRow(pb)
        for r in 0..<b.h {
            let row = (base + (b.y0 + r) * stride).assumingMemoryBound(to: UInt8.self)
            for x in 0..<width {
                let i = (r * width + x) * 4
                let a = Float(b.bgra[i + 3]) / 255 * f
                if a <= 0 { continue }
                for c in 0..<3 {
                    let v = Float(row[x * 4 + c]) * (1 - a) + Float(b.bgra[i + c]) * f
                    row[x * 4 + c] = UInt8(max(0, min(255, v.rounded())))
                }
            }
        }
    }

    // MARK: typesetting

    private static func font(_ family: String, _ size: CGFloat, bold: Bool = false) -> CTFont {
        var attrs: [CFString: Any] = [kCTFontFamilyNameAttribute: family]
        if bold { attrs[kCTFontTraitsAttribute] = [kCTFontWeightTrait: NSFont.Weight.semibold.rawValue] }
        let d = CTFontDescriptorCreateWithAttributes(attrs as CFDictionary)
        return CTFontCreateWithFontDescriptor(d, size, nil)
    }

    private static func line(_ s: String, _ font: CTFont, kern: CGFloat = 0, alpha: CGFloat = 1, color: CGColor? = nil) -> CTLine {
        let c = color ?? CGColor(red: 1, green: 1, blue: 1, alpha: alpha)
        let a = NSAttributedString(string: s, attributes: [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): c,
            NSAttributedString.Key(kCTKernAttributeName as String): kern,
        ])
        return CTLineCreateWithAttributedString(a)
    }

    private static func width(_ l: CTLine) -> CGFloat { CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil)) }

    /// A line no wider than `maxW`: the font shrinks to fit, down to 60 %, then the text is cut with "…".
    private static func fitted(_ s: String, family: String, size: CGFloat, maxW: CGFloat, bold: Bool = false, kernEm: CGFloat = 0,
                               alpha: CGFloat = 1, upper: Bool = false) -> CTLine {
        let text = upper ? s.uppercased() : s
        var sz = size
        var l = line(text, font(family, sz, bold: bold), kern: kernEm * sz, alpha: alpha)
        while width(l) > maxW && sz > size * 0.6 {
            sz *= 0.94
            l = line(text, font(family, sz, bold: bold), kern: kernEm * sz, alpha: alpha)
        }
        if width(l) > maxW {
            let tok = line("…", font(family, sz, bold: bold), kern: kernEm * sz, alpha: alpha)
            l = CTLineCreateTruncatedLine(l, Double(maxW), .end, tok) ?? l
        }
        return l
    }

    private static func band(_ o: SVPOverlay, _ W: Int, _ H: Int) -> Band? {
        let h = CGFloat(H), w = CGFloat(W)
        // Band rows (top-down, even so 4:2:0 chroma lines up).
        let (top, bandH): (Int, Int) = o.kind == .lower_third
            ? (Int(h * 0.70) & ~1, Int(h * 0.26) & ~1)
            : (Int(h * 0.30) & ~1, Int(h * 0.40) & ~1)
        guard bandH > 0, let ctx = CGContext(data: nil, width: W, height: bandH, bitsPerComponent: 8, bytesPerRow: W * 4,
                                             space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                             bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        else { return nil }
        ctx.setShouldAntialias(true)
        ctx.setShouldSmoothFonts(false)
        // Legibility over bright beams: a soft dark halo, no box.
        ctx.setShadow(offset: .zero, blur: h * 0.012, color: CGColor(gray: 0, alpha: 0.6))
        // Core Graphics is bottom-up: frame y (from top) → context y.
        func baseline(_ frameY: CGFloat) -> CGFloat { CGFloat(bandH) - (frameY - CGFloat(top)) }

        switch o.kind {
        case .title, .end_card:
            let main = fitted(o.text, family: "Michroma", size: h * (o.kind == .end_card ? 0.05 : 0.046), maxW: w * 0.84,
                              kernEm: o.kind == .end_card ? 0.12 : 0.04, upper: o.kind == .end_card)
            let sub = fitted(o.subtext, family: "Exo 2", size: h * 0.021, maxW: w * 0.8, bold: true, kernEm: 0.22, alpha: 0.78, upper: true)
            let cy = h * 0.5
            ctx.textPosition = CGPoint(x: (w - width(main)) / 2, y: baseline(cy - h * 0.005))
            CTLineDraw(main, ctx)
            ctx.textPosition = CGPoint(x: (w - width(sub)) / 2, y: baseline(cy + h * 0.05))
            CTLineDraw(sub, ctx)
            // the one hairline, between them
            ctx.setShadow(offset: .zero, blur: 0, color: nil)
            ctx.setFillColor(CGColor(red: 0x2F / 255.0, green: 0x7B / 255.0, blue: 1, alpha: 0.9))
            let hw = w * 0.05
            ctx.fill(CGRect(x: (w - hw) / 2, y: baseline(cy + h * 0.017), width: hw, height: max(1, h / 720)))
        case .lower_third:
            let x0 = w * 0.055
            let main = fitted(o.text, family: "Inter", size: h * 0.034, maxW: w * 0.6, bold: true)
            let sub = fitted(o.subtext, family: "Exo 2", size: h * 0.018, maxW: w * 0.6, bold: true, kernEm: 0.22, alpha: 0.72, upper: true)
            let by = h * 0.86
            ctx.textPosition = CGPoint(x: x0, y: baseline(by))
            CTLineDraw(main, ctx)
            ctx.textPosition = CGPoint(x: x0, y: baseline(by + h * 0.036))
            CTLineDraw(sub, ctx)
            ctx.setShadow(offset: .zero, blur: 0, color: nil)
            ctx.setFillColor(CGColor(red: 0x2F / 255.0, green: 0x7B / 255.0, blue: 1, alpha: 0.95))
            ctx.fill(CGRect(x: x0, y: baseline(by - h * 0.048), width: w * 0.045, height: max(1, h / 540)))
        }

        guard let data = ctx.data else { return nil }
        let px = data.assumingMemoryBound(to: UInt8.self)
        let n = W * bandH
        var a = [Float](repeating: 0, count: n), yT = [Float](repeating: 0, count: n)
        var bgra = [UInt8](repeating: 0, count: n * 4)
        // BT.709, 10-bit video range: Y = 64 + 876 Y′, C = 512 + 896 (B′ − Y′) / 1.8556 …
        for i in 0..<n {
            let B = px[i * 4], G = px[i * 4 + 1], R = px[i * 4 + 2], A = px[i * 4 + 3]
            bgra[i * 4] = B; bgra[i * 4 + 1] = G; bgra[i * 4 + 2] = R; bgra[i * 4 + 3] = A
            let al = Float(A) / 255
            a[i] = al
            let yp = 0.2126 * Float(R) / 255 + 0.7152 * Float(G) / 255 + 0.0722 * Float(B) / 255   // premultiplied
            yT[i] = 64 * al + 876 * yp
        }
        let cw = W / 2, ch = bandH / 2
        var ca = [Float](repeating: 0, count: cw * ch), cb = ca, cr = ca
        for r in 0..<ch {
            for x in 0..<cw {
                var sa: Float = 0, sr: Float = 0, sg: Float = 0, sb: Float = 0
                for dy in 0..<2 { for dx in 0..<2 {
                    let i = (2 * r + dy) * W + 2 * x + dx
                    sa += Float(px[i * 4 + 3]); sb += Float(px[i * 4]); sg += Float(px[i * 4 + 1]); sr += Float(px[i * 4 + 2])
                } }
                let al = sa / 1020, R = sr / 1020, G = sg / 1020, B = sb / 1020
                let yp = 0.2126 * R + 0.7152 * G + 0.0722 * B
                let k = r * cw + x
                ca[k] = al
                cb[k] = 512 * al + 896 * (B - yp) / 1.8556
                cr[k] = 512 * al + 896 * (R - yp) / 1.5748
            }
        }
        return Band(overlay: o, y0: top, h: bandH, a: a, yTerm: yT, ca: ca, cb: cb, cr: cr, bgra: bgra)
    }
}

// MARK: - texts

enum SVPOverlayText {
    /// The Director's overlays with the library's artist and title and the job's language.
    /// `raw`: the EDL's `overlays` array. Returns nil-free, time-ordered overlays.
    static func compose(raw: [[String: Any]], spec: SVPJobSpec, venue: String, rig: [String: Int], bpm: Double, shots: Int) -> [SVPOverlay] {
        let s = spec.strings
        func fill(_ t: String, _ v: [String: String]) -> String {
            var o = t
            for (k, x) in v { o = o.replacingOccurrences(of: "{\(k)}", with: x) }
            return o
        }
        let rigLine: String? = s.kinds.map { kinds in
            rig.sorted { $0.value > $1.value }.map { k, n in fill(kinds[k] ?? "{n} \(k)", ["n": String(n)]) }.joined(separator: " · ")
        }
        var lowerThirds = 0
        var out: [SVPOverlay] = []
        for r in raw {
            guard let kind = (r["kind"] as? String).flatMap(SVPOverlay.Kind.init(rawValue:)),
                  let a = (r["start_ms"] as? NSNumber)?.doubleValue, let b = (r["end_ms"] as? NSNumber)?.doubleValue else { continue }
            let text = r["text"] as? String ?? "", sub = r["subtext"] as? String ?? ""
            let fade = (r["fade_ms"] as? NSNumber)?.doubleValue ?? 300
            var o = SVPOverlay(kind: kind, startMs: a, endMs: b, text: text, subtext: sub, fadeMs: fade)
            switch kind {
            case .title:
                o.text = spec.title.isEmpty ? text : spec.title
                o.subtext = fill(s.titleSub, ["artist": spec.artist, "venue": venue])
                    .replacingOccurrences(of: " ·  · ", with: " · ").trimmingCharacters(in: CharacterSet(charactersIn: " ·"))
            case .lower_third:
                if lowerThirds == 0 {
                    o.text = rigLine ?? text
                    o.subtext = fill(s.rigSub, ["venue": venue])
                } else {
                    o.text = s.autoTitle
                    o.subtext = fill(s.autoSub, ["bpm": String(Int(bpm.rounded())), "n": String(shots)])
                }
                lowerThirds += 1
            case .end_card:
                o.text = s.endTitle
                o.subtext = rigLine ?? sub
            }
            out.append(o)
        }
        return out.sorted { $0.startMs < $1.startMs }
    }
}
