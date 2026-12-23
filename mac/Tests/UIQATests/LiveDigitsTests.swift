import AppKit
import QuartzCore
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// [swcpu] Ready-made digits: the running numbers look exactly like the text fields they replace, and cost no text layout.
extension UIQA {
@MainActor @Suite(.serialized) struct LiveDigitsTests {
    /// What the readouts were: a plain label.
    static func label(_ s: String, _ f: NSFont, _ a: NSTextAlignment, _ c: NSColor, _ size: CGSize) -> NSTextField {
        let l = NSTextField(labelWithString: s)
        l.font = f; l.alignment = a; l.textColor = c; l.lineBreakMode = .byClipping
        l.frame = CGRect(origin: .zero, size: size)
        return l
    }
    static func context(_ size: CGSize, _ scale: CGFloat, _ space: CGColorSpace) -> CGContext {
        CGContext(data: nil, width: Int((size.width * scale).rounded()), height: Int((size.height * scale).rounded()), bitsPerComponent: 8, bytesPerRow: Int((size.width * scale).rounded()) * 4,
                  space: space, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
    }
    static func bytes(_ c: CGContext) -> [UInt8] { [UInt8](UnsafeRawBufferPointer(start: c.data, count: c.bytesPerRow * c.height)) }
    /// A layer tree as its flipped view shows it.
    static func render(_ l: CALayer, _ size: CGSize, _ scale: CGFloat, _ space: CGColorSpace) -> [UInt8] {
        let c = context(size, scale, space)
        c.translateBy(x: 0, y: size.height * scale); c.scaleBy(x: scale, y: -scale)
        let host = CALayer(); host.isGeometryFlipped = true; host.frame = CGRect(origin: .zero, size: size)
        let old = l.superlayer; host.addSublayer(l)
        host.render(in: c)
        l.removeFromSuperlayer(); old?.addSublayer(l)
        return bytes(c)
    }
    static func worst(_ a: [UInt8], _ b: [UInt8]) -> Int { a.count == b.count ? zip(a, b).map { abs(Int($0) - Int($1)) }.max() ?? 0 : 999 }

    struct Case { var name: String; var font: NSFont; var align: NSTextAlignment; var color: NSColor; var size: CGSize; var texts: [String]; var pieced = true }
    static var cases: [Case] {
        let times = ["0:00.0", "0:09.9", "1:23.4", "1:23.5", "4:56.7", "8:10.1", "12:34.5", "59:59.9"]
        return [
            Case(name: "elapsed", font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left, color: NSTokens.text, size: CGSize(width: 62, height: 16), texts: times),
            Case(name: "remaining", font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left, color: NSTokens.muted, size: CGSize(width: 66, height: 16), texts: times.map { "-" + $0 }),
            Case(name: "remaining, last seconds", font: .monospacedDigitSystemFont(ofSize: 12, weight: .medium), align: .left, color: NSColor.systemRed, size: CGSize(width: 66, height: 16), texts: ["-0:12.3", "-0:07.1"]),
            Case(name: "player bar", font: .monospacedDigitSystemFont(ofSize: 11, weight: .medium), align: .right, color: NSTokens.muted, size: CGSize(width: 58.5, height: 15), texts: ["-4:15", "-1:56", "-11:11"]),
            Case(name: "bpm", font: PKFont.mono(17), align: .right, color: NSTokens.hi, size: CGSize(width: 70, height: 22), texts: ["130.0", "124.8", "99.9", "111.1", "147.3"]),
            Case(name: "tempo", font: PKFont.mono(11), align: .right, color: NSTokens.faint, size: CGSize(width: 61, height: 16), texts: ["+0.00%", "-0.96%", "+11.17%", "-7.41%"]),
            Case(name: "fader readout", font: PKFont.mono(9), align: .center, color: NSTokens.muted, size: CGSize(width: 37, height: 13), texts: ["+0.0", "-1.0", "+7.4", "100", "71", "8"]),
            Case(name: "crossfader", font: LiveFont.mono(8.5), align: .center, color: NSTokens.faint, size: CGSize(width: 40, height: 12), texts: ["A 71", "B 14"]),
            Case(name: "section", font: PKFont.label(11), align: .right, color: NSTokens.text, size: CGSize(width: 190, height: 15), texts: ["INTRO · BUILD in 15 bars", "CHORUS · GROOVE in 2 bars", "DROP"], pieced: false),
        ]
    }

    @Test(arguments: [2.0, 1.0]) func looksLikeTheTextField(scale: CGFloat) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            let space = CGColorSpace(name: CGColorSpace.sRGB)!
            for k in Self.cases {
                let l = LiveDigits()
                let st = LiveDigits.Style(font: k.font, color: k.color.cgColor, size: k.size, scale: scale, place: "\(k.align.rawValue)")
                let whole = LiveDigits.wholeDraws
                for t in k.texts + k.texts.reversed() {
                    let f = Self.label(t, k.font, k.align, k.color, k.size)
                    let c = Self.context(k.size, scale, space)
                    c.translateBy(x: 0, y: k.size.height * scale); c.scaleBy(x: scale, y: -scale)
                    NSGraphicsContext.saveGraphicsState()
                    NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: true)
                    f.cell!.draw(withFrame: f.bounds, in: f)
                    NSGraphicsContext.restoreGraphicsState()
                    let want = Self.bytes(c)
                    l.show(t, st, space: space, left: { w in k.align == .right ? k.size.width - 2 - w : k.align == .center ? (k.size.width - w) / 2 : 2 },
                           draw: { s in let g = Self.label(s, k.font, k.align, k.color, k.size); g.cell!.draw(withFrame: g.bounds, in: g) })
                    let d = Self.worst(Self.render(l.root, k.size, scale, space), want)
                    #expect(d <= 2, "\(k.name) “\(t)” at \(Int(scale))x: up to \(d)/255 off")
                    #expect(want.contains { $0 > 40 }, "\(k.name): nothing drawn")
                }
                let drawn = LiveDigits.wholeDraws - whole
                print("[digits] \(k.name) at \(Int(scale))x: \(drawn == 0 ? "pieced together" : "\(drawn) whole lines drawn for \(k.texts.count * 2) texts")")
                if k.pieced { #expect(drawn == 0, "\(k.name) at \(Int(scale))x is drawn whole for each value") }
            }
        }
    }

    /// The mixer's master line (its own drawing, not a text field's), at both sizes and in between points.
    @Test(arguments: [2.0, 1.0]) func masterLineLooksTheSame(scale: CGFloat) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            let space = CGColorSpace(name: CGColorSpace.sRGB)!, c = NSTokens.muted
            for (f, h) in [(PKFont.mono(10), 16.0), (PKFont.mono(9), 13.0)] {
                for x in [80.0, 80.37, 81.5] {
                    let l = LiveDigits(), size = CGSize(width: 420, height: h), whole = LiveDigits.wholeDraws
                    for t in ["−8.4 dBTP · −11.9 LUFS-S", "−1.0 dBTP · −9.3 LUFS-S · limiter −2.7 dB", "−1.1 dBTP · −8.6 LUFS-S · limiter −0.4 dB"] {
                        let cg = Self.context(size, scale, space)
                        cg.translateBy(x: 0, y: h * scale); cg.scaleBy(x: scale, y: -scale)
                        NSGraphicsContext.saveGraphicsState()
                        NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)
                        PKDraw.text(t, f, color: c, x: x, midY: h / 2)
                        NSGraphicsContext.restoreGraphicsState()
                        l.show(t, .init(font: f, color: c.cgColor, size: size, scale: scale, place: "x\(x)"), space: space, left: { _ in CGFloat(x) },
                               draw: { s in PKDraw.text(s, f, color: c, x: x, midY: h / 2) })
                        let d = Self.worst(Self.render(l.root, size, scale, space), Self.bytes(cg))
                        #expect(d <= 2, "“\(t)” at \(Int(scale))x, x \(x): up to \(d)/255 off")
                    }
                    // On a 1x screen the text system may move glyphs its own way (Inter): drawn whole is right there.
                    if scale == 2 { #expect(LiveDigits.wholeDraws == whole, "drawn whole at x \(x), \(Int(scale))x") }
                }
            }
        }
    }

    /// The label in a window next to the plain text field it replaces.
    @Test func labelInAWindowLooksLikeATextField() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            for k in Self.cases {
                let holder = NSView(frame: CGRect(x: 0, y: 0, width: 400, height: 60)); holder.wantsLayer = true
                let win = NSWindow(contentRect: CGRect(x: -20000, y: -20000, width: 400, height: 60), styleMask: .borderless, backing: .buffered, defer: false)
                win.isReleasedWhenClosed = false; win.appearance = NSAppearance(named: .darkAqua); win.contentView = holder
                defer { win.close() }
                let old = Self.label(k.texts[0], k.font, k.align, k.color, k.size), new = PerformLiveLabel(font: k.font, align: k.align)
                old.setFrameOrigin(NSPoint(x: 0, y: 20)); new.frame = CGRect(origin: NSPoint(x: 200, y: 20), size: k.size); new.textColor = k.color
                holder.addSubview(old); holder.addSubview(new)
                for t in k.texts {
                    old.stringValue = t; new.stringValue = t
                    holder.layoutSubtreeIfNeeded(); win.displayIfNeeded(); CATransaction.flush()
                    let rep = try #require(holder.bitmapImageRepForCachingDisplay(in: holder.bounds))
                    holder.cacheDisplay(in: holder.bounds, to: rep)
                    let s = rep.pixelsWide / 400
                    var worst = 0, ink = 0
                    for y in 0..<rep.pixelsHigh { for x in 0..<(200 * s) {
                        let a = rep.colorAt(x: x, y: y)!, b = rep.colorAt(x: x + 200 * s, y: y)!
                        let i = a.alphaComponent, j = b.alphaComponent   // what is added to the screen: colors times alpha
                        for (p, q) in [(a.redComponent * i, b.redComponent * j), (a.greenComponent * i, b.greenComponent * j), (a.blueComponent * i, b.blueComponent * j), (i, j)] {
                            worst = max(worst, Int((abs(p - q) * 255).rounded())); if p > 0.2 { ink += 1 }
                        }
                    } }
                    if let dir = ProcessInfo.processInfo.environment["DIGITS_DUMP"], t == k.texts.last {
                        try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(dir)/\(k.name).png"))
                    }
                    #expect(ink > 0 && worst <= 3, "\(k.name) “\(t)” in a window: up to \(worst)/255 off (ink \(ink))")
                }
                #expect(new.accessibilityValue() == k.texts.last)
            }
        }
    }

    /// Playing: digits are swapped, nothing is laid out or drawn as text.
    @Test func playingDrawsNoText() async throws {
        try await PerformSetTests.onScreen { h, _, m in
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            for d in 0..<4 { m.send(.seek(deck: d, seconds: 1)); m.togglePlay(d) }
            h.pump(2)
            let a = (LiveDigits.layouts, LiveDigits.wholeDraws, LiveDigits.swaps)
            h.pump(3)
            let b = (LiveDigits.layouts - a.0, LiveDigits.wholeDraws - a.1, LiveDigits.swaps - a.2)
            print("[digits] 4 decks playing, 3 s: \(b.2) digit pictures swapped, \(b.0) shapes laid out, \(b.1) lines drawn")
            #expect(b.2 > 100, "the times stand still")
            #expect(b.0 <= 4 && b.1 <= 8, "\(b.0) layouts and \(b.1) whole lines in 3 s of playing")
            m.deckCount = 2; h.pump(0.3)
        }
    }

    /// A new shape (one more digit, a box of another width after a deck switch) is cheap to make.
    @Test func aNewShapeIsCheap() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            let space = CGColorSpace(name: CGColorSpace.sRGB)!, f = PKFont.mono(11), l = LiveDigits()
            var ms: [Double] = [], tries = 0
            for i in 0..<20 {
                let size = CGSize(width: 90 + Double(i), height: 17), n = LiveDigits.triesMade, t = CACurrentMediaTime()
                l.show("+\(i % 2 == 0 ? "1" : "")3.21%", .init(font: f, color: NSColor.white.cgColor, size: size, scale: 2, place: "l"), space: space, left: { _ in 2 },
                       draw: { s in let g = Self.label(s, f, .left, .white, size); g.cell!.draw(withFrame: g.bounds, in: g) })
                if i > 0 { ms.append((CACurrentMediaTime() - t) * 1000); tries = max(tries, LiveDigits.triesMade - n) }
            }
            ms.sort()
            print(String(format: "[digits] a new shape: median %.2f ms, worst %.2f ms, %d baseline tried", ms[ms.count / 2], ms.last!, tries))
            #expect(tries == 1)
            #if !DEBUG   // a debug build's times say nothing
            #expect(ms[ms.count / 2] < 1, "a new shape takes \(ms[ms.count / 2]) ms")
            #endif
        }
    }

    @Test func aColorOrSizeChangeShowsAtOnce() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            SummitFonts.register()
            let space = CGColorSpace(name: CGColorSpace.sRGB)!, f = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
            let l = LiveDigits()
            @MainActor func shot(_ t: String, _ c: NSColor, _ size: CGSize) -> [UInt8] {
                l.show(t, .init(font: f, color: c.cgColor, size: size, scale: 2, place: "l"), space: space, left: { _ in 2 },
                       draw: { s in let g = Self.label(s, f, .left, c, size); g.cell!.draw(withFrame: g.bounds, in: g) })
                return Self.render(l.root, size, 2, space)
            }
            let small = CGSize(width: 60, height: 16), big = CGSize(width: 80, height: 20)
            let red = shot("1:23.4", .systemRed, small), white = shot("1:23.4", .white, small)
            #expect(red != white)
            #expect(shot("1:23.4", .systemRed, small) == red)
            #expect(shot("1:23.4", .white, big).count > white.count)
            _ = shot("11:23.4", .white, small)
            #expect(shot("1:23.4", .white, small) == white, "a digit of the longer text was left behind")
        }
    }
}
}
