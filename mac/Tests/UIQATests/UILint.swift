import AppKit
import QuartzCore
import SwiftUI
@testable import Summit

/// [uilint] Generic UI invariants over a whole hosted window ("UI lint"). See mac/TESTING.md, "UILint".
///
/// It knows nothing about particular screens: it reads what is really on screen from three sources and checks rules that
/// hold for every screen in every state.
/// - **Drawn layers** (the hosting view's CALayer tree: SwiftUI draws each text / shape / image / colour into its own
///   layer, AppKit views draw into theirs): where pixels land, after the clips (`masksToBounds`) above them.
/// - **Accessibility** (turned on in-process: `AXEnhancedUserInterface`): the controls (buttons, sliders, fields, menus,
///   table headers) with their frames, and the strings of the texts.
/// - **Text pixels**: each SwiftUI text layer rendered on its own, so line count and a trailing "…" are read from the
///   glyphs themselves (SwiftUI's accessibility doesn't say which font a text has).
///
/// Invariants (each violation names the screen, state, size, both components and their frames):
/// - `off-window`: something drawn crosses the window's edge.
/// - `crosses-region`: something drawn spans two screen regions (sidebar, divider, top bar, main column, player bar)
///   without covering them whole: e.g. the main column drawing over the sidebar.
/// - `controls-overlap`: two controls that aren't nested overlap (partial overlap: one isn't inside the other).
/// - `text-overlap`: the glyphs of two texts overlap.
/// - `wrapped`: a short label (≤ 3 words / ≤ 24 characters, or a number) takes more than one line.
/// - `truncated`: a text ends in an ellipsis it doesn't have (SwiftUI), or an AppKit label is narrower than its string;
///   allowed only for data whose truncation is designed (`Options.dataStrings`: titles, artists…), never for numbers.
/// - `clipped`: a clip that isn't a scroll view cuts through a text's glyphs.
/// - `window-outside`: a popover / sheet / child window not fully inside the main window.
///
/// ```swift
/// let v = UILint.check(host: h, screen: "Library", state: "help on")
/// #expect(v.isEmpty, "\(v.map(\.description).joined(separator: "\n"))")
/// ```
@MainActor
enum UILint {
    struct Violation: CustomStringConvertible, Hashable, Sendable {
        enum Kind: String, Sendable { case offWindow = "off-window", crossesRegion = "crosses-region", controlsOverlap = "controls-overlap",
                                      textOverlap = "text-overlap", wrapped, truncated, clipped, windowOutside = "window-outside" }
        var kind: Kind
        var screen: String
        var state: String
        var size: CGSize
        var a: String
        var aFrame: CGRect
        var b: String? = nil
        var bFrame: CGRect? = nil
        var detail: String = ""

        var description: String {
            var s = "[\(kind.rawValue)] \(screen) · \(state) · \(Int(size.width))×\(Int(size.height)): \(a) \(UILint.fmt(aFrame))"
            if let b, let bFrame { s += "  vs  \(b) \(UILint.fmt(bFrame))" }
            if !detail.isEmpty { s += " — \(detail)" }
            return s
        }
        /// Identity without frames or size (allowlists, de-duplication across sizes).
        var key: String { "\(kind.rawValue)|\(screen)|\(a)|\(b ?? "")" }
    }

    struct Options {
        /// Strings whose truncation is designed (track titles, artists, albums, playlist names, paths). A text that
        /// contains one of these (≥ 4 characters) may end in "…". Numbers never may.
        var dataStrings: Set<String> = []
        /// Regions (anchor ids) that drawn things must stay inside. Missing anchors are skipped.
        var regionIDs = ["sidebar", "sidebar.divider", "shell.topbar", "shell.main", "shell.player"]
        /// Extra regions (window coordinates, top-left origin), e.g. a side panel.
        var extraRegions: [String: CGRect] = [:]
        /// Also check the window's child windows (popovers, sheets).
        var checkChildWindows = true
        /// Ignore violations for which this returns true (designed exceptions; say why where you add one).
        var ignore: (Violation) -> Bool = { _ in false }
        init() {}
    }

    // MARK: - entry points

    /// Lint the window of a `UIHost`. Pumps briefly first so the accessibility tree is current.
    static func check(host h: UIHost, screen: String, state: String, options: Options = Options()) -> [Violation] {
        enableAccessibility(h)
        // Regions tile the window. The shell's own (top bar, main, player bar) first; a sidebar anchor that overlaps
        // them is a stale one (left by a sidebar that slid away) and is dropped.
        var regions: [String: CGRect] = [:]
        let ordered = options.regionIDs.filter { $0.hasPrefix("shell.") } + options.regionIDs.filter { !$0.hasPrefix("shell.") }
        for id in ordered {
            guard let f = h.frame(id), f.width > 1, f.height > 1 else { continue }
            if regions.values.contains(where: { let i = $0.intersection(f); return !i.isNull && i.width > 1 && i.height > 1 }) { continue }
            regions[id] = f
        }
        regions.merge(options.extraRegions) { $1 }
        var out = check(root: h.host, size: h.size, screen: screen, state: state, regions: regions, options: options)
        if options.checkChildWindows { out += childWindows(of: h.window, screen: screen, state: state, size: h.size, options: options) }
        return dedupe(out.filter { !options.ignore($0) })
    }

    /// Lint any view tree (a window's content view), coordinates relative to `root` (top-left origin).
    static func check(root: NSView, size: CGSize, screen: String, state: String, regions: [String: CGRect] = [:],
                      options: Options = Options()) -> [Violation] {
        var ctx = Context(root: root, size: size, screen: screen, state: state, regions: regions, options: options)
        ctx.collectAX()
        ctx.collectLayers()
        ctx.analyseTexts()
        ctx.checkContainment()
        ctx.checkControls()
        ctx.checkTextOverlap()
        return ctx.out
    }

    /// SwiftUI only builds its accessibility tree once an assistive client asks; `AXEnhancedUserInterface` is how
    /// one says so in-process (no Accessibility permission needed). Once per process.
    nonisolated(unsafe) private static var axOn = false
    static func enableAccessibility(_ h: UIHost) {
        if !axOn {
            axOn = true
            NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
        }
        if (h.host.accessibilityChildren() ?? []).isEmpty { h.pump(0.3) }
    }

    // MARK: - child windows (popovers, sheets)

    static func childWindows(of w: NSWindow, screen: String, state: String, size: CGSize, options: Options) -> [Violation] {
        var out: [Violation] = []
        let outer = w.frame
        var kids = (w.childWindows ?? []) + w.sheets
        if let s = w.attachedSheet, !kids.contains(s) { kids.append(s) }
        for k in kids where k.isVisible && k.frame.width > 1 {
            let name = "\(String(describing: type(of: k))) \"\(k.title)\""
            // Frames relative to the main window's top-left.
            let rel = CGRect(x: k.frame.minX - outer.minX, y: outer.maxY - k.frame.maxY, width: k.frame.width, height: k.frame.height)
            if !outer.insetBy(dx: -0.5, dy: -0.5).contains(k.frame) {
                out.append(Violation(kind: .windowOutside, screen: screen, state: state, size: size, a: name, aFrame: rel,
                                     b: "window", bFrame: CGRect(origin: .zero, size: outer.size), detail: "not fully inside the window"))
            }
            if let c = k.contentView {
                out += check(root: c, size: c.bounds.size, screen: screen, state: state + " › " + name, regions: [:], options: options)
            }
        }
        return out
    }

    // MARK: - helpers

    nonisolated static func fmt(_ r: CGRect) -> String {
        func n(_ v: CGFloat) -> String { v == v.rounded() ? String(Int(v)) : String(format: "%.1f", v) }
        return "(\(n(r.minX)),\(n(r.minY)) \(n(r.width))×\(n(r.height)))"
    }

    static func dedupe(_ v: [Violation]) -> [Violation] {
        var seen = Set<String>()
        return v.filter { seen.insert($0.description).inserted }
    }

    nonisolated static let controlRoles: Set<String> = ["AXButton", "AXPopUpButton", "AXMenuButton", "AXSlider", "AXTextField", "AXCheckBox",
                                            "AXRadioButton", "AXComboBox", "AXIncrementor", "AXSearchField", "AXDisclosureTriangle",
                                            "AXSegmentedControl", "AXTextArea", "AXLink", "AXColorWell", "AXSwitch", "AXToggle"]

    /// "128", "8A", "3:24", "-6.0 dB", "44 fps", "2 decks", "12/40": numbers (with a short unit) never truncate or wrap.
    nonisolated static func isNumeric(_ s: String) -> Bool {
        let t = s.trimmingCharacters(in: .whitespaces)
        guard t.count <= 14, t.contains(where: \.isNumber) else { return false }
        let letters = t.filter(\.isLetter)
        return letters.count <= 5 && !t.contains(where: { !$0.isNumber && !$0.isLetter && !" .:,-+−%/×#·()".contains($0) })
    }

    nonisolated static func isShort(_ s: String) -> Bool {
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        return isNumeric(t) || (t.count <= 24 && t.split(whereSeparator: \.isWhitespace).count <= 3)
    }

    nonisolated static func endsWithEllipsis(_ s: String) -> Bool {
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.hasSuffix("…") || t.hasSuffix("...")
    }
}

// MARK: - the walk

extension UILint {
    struct AXItem {
        var role: String
        var text: String
        var frame: CGRect      // root coordinates, top-left origin
        var clip: CGRect       // its scroll area's visible frame (or the window)
        var parent: Int?
        var name: String { text.isEmpty ? role : "\(role.replacingOccurrences(of: "AX", with: "").lowercased()) \"\(text.prefix(60))\"" }
    }

    struct Prim {
        var layer: CALayer
        var view: NSView?
        var frame: CGRect      // root coordinates
        var visible: CGRect    // after every clip above it
        var hardClip: CGRect   // after clips that aren't scroll views
        var isDrawing: Bool    // a SwiftUI drawing (text, symbol, Canvas)
        var inScroll: Bool     // inside a scroll view: cut at its visible edge by design
    }

    struct TextBox {
        var name: String
        var ink: CGRect
        var string: String
    }

    @MainActor struct Context {
        let root: NSView
        let size: CGSize
        let screen: String
        let state: String
        let regions: [String: CGRect]
        let options: Options
        var ax: [AXItem] = []
        var prims: [Prim] = []
        var texts: [TextBox] = []
        var out: [Violation] = []
        let bounds: CGRect

        init(root: NSView, size: CGSize, screen: String, state: String, regions: [String: CGRect], options: Options) {
            self.root = root; self.size = size; self.screen = screen; self.state = state; self.regions = regions; self.options = options
            bounds = CGRect(origin: .zero, size: size)
        }

        mutating func add(_ k: Violation.Kind, _ a: String, _ af: CGRect, _ b: String? = nil, _ bf: CGRect? = nil, _ d: String = "") {
            out.append(Violation(kind: k, screen: screen, state: state, size: size, a: a, aFrame: af, b: b, bFrame: bf, detail: d))
        }

        // MARK: accessibility

        private static func kv(_ o: NSObject, _ k: String) -> Any? {
            o.responds(to: NSSelectorFromString(k)) ? o.value(forKey: k) : nil
        }

        /// Screen rect (Cocoa, bottom-left) → root coordinates (top-left).
        private func toRoot(_ r: CGRect) -> CGRect? {
            guard let w = root.window else { return nil }
            let inWin = w.convertFromScreen(r)
            let v = root.convert(inWin, from: nil)
            return root.isFlipped ? v : CGRect(x: v.minX, y: root.bounds.height - v.maxY, width: v.width, height: v.height)
        }

        mutating func collectAX() {
            var stack: [(Any, Int?, CGRect, Int)] = [(root, nil, bounds, 0)]
            while let (e, parent, clip, depth) = stack.popLast() {
                guard let o = e as? NSObject, depth < 80 else { continue }
                if (Self.kv(o, "isAccessibilityHidden") as? Bool) == true { continue }
                let role = Self.kv(o, "accessibilityRole") as? String ?? ""
                if role == "AXColumn" || role == "AXScrollBar" { continue }   // a column repeats its rows' cells
                var myIndex = parent
                var myClip = clip
                if o !== root, let fv = Self.kv(o, "accessibilityFrame") as? NSValue, let f = toRoot(fv.rectValue), f.width > 0, f.height > 0 {
                    let text = [Self.kv(o, "accessibilityLabel"), Self.kv(o, "accessibilityTitle"), Self.kv(o, "accessibilityValue")]
                        .compactMap { $0 as? String }.first { !$0.isEmpty } ?? ""
                    ax.append(AXItem(role: role, text: text, frame: f, clip: clip, parent: parent))
                    myIndex = ax.count - 1
                    if role == "AXScrollArea" { myClip = clip.intersection(f) }
                }
                for c in (Self.kv(o, "accessibilityChildren") as? [Any]) ?? [] { stack.append((c, myIndex, myClip, depth + 1)) }
            }
        }

        func isAncestor(_ a: Int, of b: Int) -> Bool {
            var p = ax[b].parent
            while let i = p { if i == a { return true }; p = ax[i].parent }
            return false
        }

        // MARK: layers

        mutating func collectLayers() {
            guard let top = root.layer else { return }
            func walk(_ l: CALayer, clip: CGRect, hard: CGRect, opacity: Float, inScroll: Bool) {
                if l.isHidden { return }
                let op = opacity * l.opacity
                if op < 0.02 { return }
                let f = l.convert(l.bounds, to: top)
                var clip = clip, hard = hard
                let view = l.delegate as? NSView
                if view?.isHidden == true { return }
                if l !== top {
                    let drawsSomething = l.contents != nil || (l.backgroundColor.map { $0.alpha > 0.01 } ?? false)
                        || (l as? CAShapeLayer)?.path != nil || l is CAMetalLayer || l.borderWidth > 0
                    if drawsSomething, f.width > 0.5, f.height > 0.5 {
                        let vis = f.intersection(clip)
                        if !vis.isNull, vis.width > 0.5, vis.height > 0.5 {
                            let cls = view.map { NSStringFromClass(type(of: $0)) } ?? ""
                            prims.append(Prim(layer: l, view: view, frame: f, visible: vis, hardClip: hard,
                                              isDrawing: NSStringFromClass(type(of: l)).contains("CGDrawingLayer") || cls.contains("CGDrawingView"),
                                              inScroll: inScroll))
                        }
                    }
                }
                let scroll = view is NSClipView || view is NSScrollView || (view.map { NSStringFromClass(type(of: $0)).contains("ScrollView") } ?? false)
                if l.masksToBounds || l.mask != nil {
                    clip = clip.intersection(f)
                    if !scroll { hard = hard.intersection(f) }
                }
                if clip.isNull || clip.width <= 0 || clip.height <= 0 { return }
                for s in l.sublayers ?? [] { walk(s, clip: clip, hard: hard, opacity: op, inScroll: inScroll || scroll) }
            }
            // The window itself clips nothing in the layer tree: things off the window show up as off-window.
            let big = CGRect(x: -100_000, y: -100_000, width: 200_000, height: 200_000)
            walk(top, clip: big, hard: big, opacity: 1, inScroll: false)
        }

        /// The smallest accessibility element with a string whose frame holds `p`.
        func owner(of r: CGRect) -> AXItem? {
            let p = CGPoint(x: r.midX, y: r.midY)
            return ax.filter { !$0.text.isEmpty && $0.frame.insetBy(dx: -1, dy: -1).contains(p) && $0.role != "AXScrollArea" && $0.role != "AXGroup" && $0.role != "AXTable" }
                .min { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }
        }

        /// The static text this drawing draws (frames agree within a few points).
        func staticText(for r: CGRect) -> AXItem? {
            ax.filter { $0.role == "AXStaticText" && r.insetBy(dx: -3, dy: -3).contains($0.frame) && abs($0.frame.midX - r.midX) < 4 + max(0, r.width - $0.frame.width) / 2 && abs($0.frame.midY - r.midY) < 4 }
                .min { abs($0.frame.width - r.width) + abs($0.frame.height - r.height) < abs($1.frame.width - r.width) + abs($1.frame.height - r.height) }
        }

        func describe(_ p: Prim) -> String {
            if p.isDrawing, let t = staticText(for: p.frame) { return "text \"\(t.text.prefix(60))\"" }
            if let tf = p.view as? NSTextField { return "label \"\(tf.stringValue.prefix(60))\"" }
            let cls = p.view.map { String(describing: type(of: $0)) } ?? String(describing: type(of: p.layer))
            let kind = p.isDrawing ? "drawing" : cls.contains("Graphics") ? "fill" : cls
            if let o = owner(of: p.visible) { return "\(kind) in \(o.name)" }
            return kind
        }

        // MARK: texts

        func isData(_ s: String) -> Bool {
            if isNumeric(s) { return false }
            return options.dataStrings.contains { $0.count >= 4 && s.localizedCaseInsensitiveContains($0) }
        }

        mutating func analyseTexts() {
            for p in prims {
                // Only what shows inside the window (a sidebar sliding out sits left of it).
                let shown = p.visible.intersection(bounds)
                guard !shown.isNull, shown.width > 1, shown.height > 1 else { continue }
                if p.isDrawing {
                    guard let g = Glyphs(layer: p.layer) else { continue }
                    let st = staticText(for: p.frame)
                    let own = st ?? owner(of: p.frame)
                    let string = own?.text ?? ""
                    let name = st != nil ? "text \"\(string.prefix(60))\"" : own.map { "drawing in \($0.name)" } ?? "drawing"
                    let ink = g.ink.offsetBy(dx: p.frame.minX, dy: p.frame.minY)
                    let seen = ink.intersection(p.visible)
                    if st != nil || (own.map { UILint.controlRoles.contains($0.role) } ?? false), !seen.isNull {
                        texts.append(TextBox(name: name, ink: seen, string: string))
                    }
                    if g.endsWithEllipsis, !endsWithEllipsis(string), !isData(string) {
                        add(.truncated, name, p.frame, nil, nil, "drawn with a trailing \"…\"" + (string.count > 60 ? " (full: \"\(string.prefix(200))\")" : ""))
                    }
                    if let st, g.lines >= 2, isShort(st.text) {
                        add(.wrapped, name, p.frame, nil, nil, "\(g.lines) lines")
                    }
                    if st != nil || own != nil { checkCut(name, ink, p) }
                } else if let tf = p.view as? NSTextField, !tf.isEditable, !tf.stringValue.isEmpty, let cell = tf.cell {
                    let s = tf.stringValue
                    let name = "label \"\(s.prefix(60))\""
                    let need = tf.attributedStringValue.size().width
                    let avail = cell.titleRect(forBounds: tf.bounds).width - (tf.isBezeled ? 0 : 4)   // the cell's 2 pt inset each side
                    let single = cell.usesSingleLineMode || !cell.wraps || tf.maximumNumberOfLines == 1
                    // Glyphs rendered for labels outside scroll views; table cells (hundreds, cut only by their
                    // scroll edge) get the box their alignment puts the string in.
                    let ink: CGRect
                    if p.inScroll {
                        let w = min(need, avail)
                        let x = tf.alignment == .right ? p.frame.maxX - 2 - w : tf.alignment == .center ? p.frame.midX - w / 2 : p.frame.minX + 2
                        ink = CGRect(x: x, y: p.frame.minY, width: w, height: p.frame.height)
                    } else {
                        guard let g = Glyphs(layer: p.layer) else { continue }
                        ink = g.ink.offsetBy(dx: p.frame.minX, dy: p.frame.minY)
                    }
                    let seen = ink.intersection(p.visible)
                    if !seen.isNull { texts.append(TextBox(name: name, ink: seen, string: s)) }
                    if single, need > avail + 1, !isData(s) {
                        add(.truncated, name, p.frame, nil, nil, "needs \(Int(need.rounded(.up))) pt, has \(Int(avail))")
                    }
                    checkCut(name, ink, p)
                }
            }
        }

        /// A clip that isn't a scroll view's edge cuts through the glyphs.
        mutating func checkCut(_ name: String, _ ink: CGRect, _ p: Prim) {
            guard !p.inScroll else { return }
            let i = p.hardClip.intersection(ink)
            guard !i.isNull, i.width > 0.5, i.height > 0.5, !p.hardClip.insetBy(dx: -0.75, dy: -0.75).contains(ink) else { return }
            add(.clipped, name, ink, "clip", p.hardClip, "glyphs cut by a clip")
        }

        // MARK: containment

        mutating func checkContainment() {
            let tol: CGFloat = 1
            for p in prims {
                let v = p.visible
                if !(v.width >= size.width - 1 && v.height >= size.height - 1), !bounds.insetBy(dx: -tol, dy: -tol).contains(v) {
                    let inside = bounds.intersection(v)
                    if !inside.isNull, inside.width > tol, inside.height > tol {
                        add(.offWindow, describe(p), v, "window", bounds, "drawn past the window's edge")
                    }
                }
                let hit = regions.filter { let i = $0.value.intersection(v); return !i.isNull && i.width > tol && i.height > tol }
                if hit.count >= 2 {
                    let partial = hit.filter { !v.insetBy(dx: -tol, dy: -tol).contains($0.value) }
                    if !partial.isEmpty {
                        // Name the region it belongs to (holds its centre) and the one it spills into.
                        let c = CGPoint(x: v.midX, y: v.midY)
                        let home = hit.first { $0.value.contains(c) }?.key ?? "?"
                        for (id, f) in partial.sorted(by: { $0.key < $1.key }) where id != home {
                            add(.crossesRegion, "\(describe(p)) (in \(home))", v, id, f, "drawn over \(id)")
                        }
                    }
                }
            }
        }

        // MARK: overlap

        mutating func checkControls() {
            let ctl = ax.indices.filter { UILint.controlRoles.contains(ax[$0].role) }
            for (n, i) in ctl.enumerated() {
                let a = ax[i].frame.intersection(ax[i].clip)
                guard !a.isNull, a.width > 1, a.height > 1 else { continue }
                for j in ctl[(n + 1)...] {
                    let b = ax[j].frame.intersection(ax[j].clip)
                    guard !b.isNull, b.width > 1, b.height > 1 else { continue }
                    let r = a.intersection(b)
                    guard !r.isNull, r.width > 1, r.height > 1 else { continue }
                    if a.insetBy(dx: -1, dy: -1).contains(b) || b.insetBy(dx: -1, dy: -1).contains(a) { continue }   // nested
                    if isAncestor(i, of: j) || isAncestor(j, of: i) { continue }
                    add(.controlsOverlap, ax[i].name, ax[i].frame, ax[j].name, ax[j].frame, "overlap \(UILint.fmt(r))")
                }
            }
        }

        mutating func checkTextOverlap() {
            for i in texts.indices {
                for j in texts.indices where j > i {
                    let r = texts[i].ink.intersection(texts[j].ink)
                    guard !r.isNull, r.width > 1, r.height > 1 else { continue }
                    // The same string drawn twice in one place: one text (a selectable SwiftUI text has an AppKit twin).
                    if texts[i].string == texts[j].string, r.width >= min(texts[i].ink.width, texts[j].ink.width) - 3 { continue }
                    add(.textOverlap, texts[i].name, texts[i].ink, texts[j].name, texts[j].ink, "glyphs overlap \(UILint.fmt(r))")
                }
            }
        }
    }
}

// MARK: - glyph analysis

extension UILint {
    /// A SwiftUI drawing layer rendered alone (2×, transparent): its ink box, its lines, and whether it ends in "…".
    struct Glyphs {
        var ink: CGRect = .null          // layer coordinates (points)
        var lines = 0
        var endsWithEllipsis = false

        @MainActor init?(layer l: CALayer) {
            let s: CGFloat = 2
            let W = Int((l.bounds.width * s).rounded(.up)), H = Int((l.bounds.height * s).rounded(.up))
            guard W > 1, H > 1, W * H < 4_000_000,
                  let ctx = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: W * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
                  let data = ctx.data else { return nil }
            ctx.translateBy(x: 0, y: CGFloat(H))
            ctx.scaleBy(x: s, y: -s)   // row 0 in memory = the layer's top
            l.render(in: ctx)
            let px = data.bindMemory(to: UInt8.self, capacity: W * H * 4)
            var on = [Bool](repeating: false, count: W * H)
            var rows = [Int](repeating: 0, count: H)
            var minX = W, maxX = -1, minY = H, maxY = -1
            for y in 0..<H {
                for x in 0..<W where px[(y * W + x) * 4 + 3] > 90 {
                    on[y * W + x] = true
                    rows[y] += 1
                    minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y)
                }
            }
            guard maxX >= 0 else { return nil }
            ink = CGRect(x: CGFloat(minX) / s, y: CGFloat(minY) / s, width: CGFloat(maxX - minX + 1) / s, height: CGFloat(maxY - minY + 1) / s)

            // Lines: runs of inked rows (gaps of one row closed), then runs much shorter than the tallest dropped
            // (accents, underlines).
            var runs: [(Int, Int)] = []
            var y = 0
            while y < H {
                if rows[y] > 0 {
                    var e = y
                    while e + 1 < H, rows[e + 1] > 0 { e += 1 }
                    if let last = runs.last, y - last.1 <= 2 { runs[runs.count - 1].1 = e } else { runs.append((y, e)) }
                    y = e + 1
                } else { y += 1 }
            }
            let tallest = runs.map { $0.1 - $0.0 + 1 }.max() ?? 0
            let major = runs.filter { ($0.1 - $0.0 + 1) * 2 >= tallest && $0.1 - $0.0 + 1 >= 8 }   // ≥ 4 pt: a text line
            lines = major.count
            guard let band = major.last ?? runs.last else { return }
            let bandH = band.1 - band.0 + 1

            // Connected components (8-neighbour) of the last line, ordered by right edge.
            var label = [Int](repeating: -1, count: W * H)
            var comps: [(minX: Int, maxX: Int, minY: Int, maxY: Int, n: Int)] = []
            for sy in band.0...band.1 {
                for sx in 0..<W where on[sy * W + sx] && label[sy * W + sx] < 0 {
                    let id = comps.count
                    var c = (minX: sx, maxX: sx, minY: sy, maxY: sy, n: 0)
                    var q = [sy * W + sx]
                    label[sy * W + sx] = id
                    while let i = q.popLast() {
                        let cx = i % W, cy = i / W
                        c.n += 1
                        c.minX = min(c.minX, cx); c.maxX = max(c.maxX, cx); c.minY = min(c.minY, cy); c.maxY = max(c.maxY, cy)
                        for dy in -1...1 { for dx in -1...1 {
                            let nx = cx + dx, ny = cy + dy
                            guard nx >= 0, nx < W, ny >= band.0, ny <= band.1 else { continue }
                            let k = ny * W + nx
                            if on[k], label[k] < 0 { label[k] = id; q.append(k) }
                        } }
                    }
                    comps.append(c)
                }
            }
            guard comps.count >= 4 else { return }
            let sorted = comps.sorted { $0.maxX < $1.maxX }
            let dots = Array(sorted.suffix(3))
            let rest = sorted.dropLast(3)
            let limit = max(3, Int(Double(bandH) * 0.28))
            let ws = dots.map { $0.maxX - $0.minX + 1 }, hs = dots.map { $0.maxY - $0.minY + 1 }
            guard ws.allSatisfy({ $0 <= limit }), hs.allSatisfy({ $0 <= limit }),
                  (ws.max()! - ws.min()!) <= 2, (hs.max()! - hs.min()!) <= 2,
                  dots.allSatisfy({ $0.minY >= band.0 + bandH / 2 }),            // on the baseline, not mid-line (·)
                  (dots.map(\.maxY).max()! - dots.map(\.maxY).min()!) <= 2,
                  let lastGlyph = rest.max(by: { $0.maxX < $1.maxX }), lastGlyph.maxX < dots[0].minX else { return }
            let g1 = dots[1].minX - dots[0].maxX, g2 = dots[2].minX - dots[1].maxX
            guard g1 >= 1, g2 >= 1, abs(g1 - g2) <= 2, g1 <= ws.max()! * 3 + 2 else { return }
            endsWithEllipsis = true
        }
    }
}
