import AppKit
import SummitKit
import SummitUI

/// [akplaylists] The smart playlist rule editor in AppKit (was SmartRuleEditor, SwiftUI in a hosting view). Same model
/// (`SmartEditorModel`), same look: the rules as one sentence + live count, the help line (help layer on), one flat
/// line per rule / group (✓ / ✗ for the selected track, NOT, field menu, value controls, + / Group / ×), then
/// Revert and Save (⌘↩) / Done. Esc reverts, or closes when nothing changed. Line views are reused by node id, so a
/// text field keeps focus (and its caret) while the count follows.
@MainActor final class PLSmartEditorView: NSView {
    let app: AppModel
    let m: SmartEditorModel
    var short = false { didSet { if short != oldValue { onSize?() } } }
    /// The height changed (lines added / removed, help toggled): the owner lays out again.
    var onSize: (() -> Void)?

    private let sentence = NSTextField(wrappingLabelWithString: "")
    private let count = PLText.body("", 11, color: NSTokens.tube)
    private let helpIcon = NSImageView()
    private let help = NSTextField(wrappingLabelWithString: SmartS.help)
    private let helpClose = PLButton(icon: "xmark", size: 8)
    private let error = NSTextField(wrappingLabelWithString: "")
    private let scroll = NSScrollView()
    private let doc = PLFlippedView()
    private var lines: [PLSmartLineView] = []
    private var rules: [PLHairline] = []
    private let footHint = PLText.body("", 10.5, color: NSTokens.faint)
    private let revert = PLButton(title: SmartS.revert, icon: nil, kind: .ghost, label: false)
    private let save = PLButton(title: SmartS.save, icon: "checkmark", kind: .primary, label: false)
    private let done = PLButton(title: SmartS.done, icon: nil, kind: .outline, label: false)
    private var observation: ShellObservation?

    init(app: AppModel, model: SmartEditorModel) {
        self.app = app
        m = model
        super.init(frame: .zero)
        sentence.font = Typo.nsBody(13.5, weight: .medium)
        sentence.textColor = NSTokens.hi
        sentence.isSelectable = true
        sentence.uiAnchor("smart.sentence")
        count.font = Typo.nsMono(11)
        count.alignment = .right
        helpIcon.image = NSImage(systemSymbolName: "info.circle", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 10, weight: .regular))
        helpIcon.contentTintColor = NSColor(Tokens.sign)
        help.font = Typo.nsBody(11); help.textColor = NSTokens.muted; help.isSelectable = false
        helpClose.toolTip = L("helpHide"); helpClose.setAccessibilityLabel(L("helpHide"))
        helpClose.handler = { HelpLayer.shared.isOn = false }
        error.font = Typo.nsBody(11); error.textColor = NSColor(Tokens.danger); error.isSelectable = true
        scroll.documentView = doc
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.drawsBackground = false
        scroll.appearance = NSAppearance(named: .darkAqua)
        footHint.lineBreakMode = .byTruncatingTail
        revert.handler = { [weak self] in self?.m.revert() }
        save.handler = { [weak self] in self?.m.save() }
        save.toolTip = SmartS.save + "  ⌘↩"
        done.handler = { [weak self] in self?.m.close() }
        done.toolTip = SmartS.done + "  ⌘↩"
        for v in [sentence, count, helpIcon, help, helpClose, error, scroll, footHint, revert, save, done] as [NSView] { addSubview(v) }
        observation = ShellObservation(read: { [weak self] in
            guard let self else { return }
            _ = self.m.draft; _ = self.m.preview; _ = self.m.hits; _ = self.m.error; _ = self.m.fields; _ = self.m.explainTrack
            _ = HelpLayer.shared.isOn; _ = self.app.library.tracks
        }, apply: { [weak self] in self?.refresh() })
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    private var lastHeight: CGFloat = 0

    func refresh() {
        let library = app.library
        sentence.stringValue = m.draft.sentence(title: { library.track(id: $0)?.title })
        if let p = m.preview { count.stringValue = SmartS.count(p.count, p.ms); count.isHidden = false } else { count.isHidden = true }
        let helpOn = HelpLayer.shared.isOn
        help.isHidden = !helpOn; helpIcon.isHidden = !helpOn; helpClose.isHidden = !helpOn
        error.stringValue = m.error ?? ""; error.isHidden = m.error == nil
        let ls = m.draft.lines()
        var byID: [AnyHashable: PLSmartLineView] = [:]
        for l in lines { byID[l.nodeID] = l }
        var next: [PLSmartLineView] = []
        for (i, l) in ls.enumerated() {
            let v = byID.removeValue(forKey: l.node.id) ?? { let v = PLSmartLineView(editor: self); doc.addSubview(v); return v }()
            v.configure(path: l.path, depth: l.depth, node: l.node, hit: m.hits.flatMap { $0.indices.contains(i) ? $0[i] : nil })
            next.append(v)
        }
        for v in byID.values { v.removeFromSuperview() }
        lines = next
        while rules.count < lines.count { let h = PLHairline(); doc.addSubview(h); rules.append(h) }
        for (k, h) in rules.enumerated() { h.isHidden = k >= lines.count }
        footHint.stringValue = m.explainTrack == nil ? SmartS.whyHint : SmartS.keysHint
        revert.isEnabled = m.dirty
        save.isHidden = !m.dirty; done.isHidden = m.dirty
        needsLayout = true
        let h = fit(width: bounds.width)
        if h != lastHeight { lastHeight = h; onSize?() }
    }

    // MARK: layout (padding s4 / s3, like the SwiftUI view)

    private var listHeight: CGFloat { min(CGFloat(lines.count) * 31, short ? 124 : 250) }

    private func textHeight(_ t: NSTextField, _ w: CGFloat) -> CGFloat {
        guard !t.isHidden, w > 0 else { return 0 }
        return ceil(t.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: w, height: 10_000)).height ?? 0)
    }
    private var countWidth: CGFloat { count.isHidden ? 0 : ceil(count.attributedStringValue.size().width) + 6 }

    /// The editor's height at this width.
    func fit(width: CGFloat) -> CGFloat {
        let inner = max(0, width - 2 * Tokens.s4)
        var h = Tokens.s3
        h += textHeight(sentence, inner - (count.isHidden ? 0 : countWidth + Tokens.s3)) + Tokens.s2
        if !help.isHidden { h += textHeight(help, inner - 16 - 6 - 20) + Tokens.s2 }
        if !error.isHidden { h += textHeight(error, inner) }
        h += listHeight
        h += Tokens.s2 + 22 + Tokens.s3
        return h
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let x = Tokens.s4, inner = max(0, w - 2 * Tokens.s4)
        var y = Tokens.s3
        let cw = countWidth
        let sh = textHeight(sentence, inner - (count.isHidden ? 0 : cw + Tokens.s3))
        sentence.frame = NSRect(x: x - 2, y: y, width: inner - (count.isHidden ? 0 : cw + Tokens.s3) + 4, height: sh)
        let ch = FastLabel.lineHeight(count.font!)
        count.frame = NSRect(x: w - Tokens.s4 - cw, y: y + 2, width: cw, height: ch)
        y += sh + Tokens.s2
        if !help.isHidden {
            let hw = inner - 16 - 6 - 20
            let hh = textHeight(help, hw)
            helpIcon.frame = NSRect(x: x, y: y + 1, width: 12, height: 12)
            help.frame = NSRect(x: x + 16 - 2, y: y, width: hw + 4, height: hh)
            helpClose.frame = NSRect(x: help.frame.maxX + 4, y: y, width: 16, height: 14)
            y += hh + Tokens.s2
        }
        if !error.isHidden {
            let eh = textHeight(error, inner)
            error.frame = NSRect(x: x - 2, y: y, width: inner + 4, height: eh)
            y += eh
        }
        let lh = listHeight
        scroll.frame = NSRect(x: x, y: y, width: inner, height: lh)
        var ly: CGFloat = 0
        let line = 1 / (window?.backingScaleFactor ?? 2)
        for (k, v) in lines.enumerated() {
            v.frame = NSRect(x: 0, y: ly, width: inner, height: 30)
            rules[k].frame = NSRect(x: 0, y: ly + 30, width: inner, height: line)
            ly += 31
        }
        doc.frame = NSRect(x: 0, y: 0, width: inner, height: max(ly, lh))
        y += lh + Tokens.s2
        let bh: CGFloat = 22
        let primary = save.isHidden ? done : save
        let pw = primary.intrinsicContentSize.width, rw = revert.intrinsicContentSize.width
        primary.frame = NSRect(x: w - Tokens.s4 - pw, y: y, width: pw, height: bh)
        revert.frame = NSRect(x: primary.frame.minX - Tokens.s2 - rw, y: y, width: rw, height: bh)
        let fh = FastLabel.lineHeight(footHint.font!)
        footHint.frame = NSRect(x: x - 2, y: y + (bh - fh) / 2, width: max(0, revert.frame.minX - Tokens.s2 - x), height: fh)
    }

    // ⌘↩ saves (or closes); Esc reverts, or closes when nothing changed.
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        if e.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command, e.keyCode == 36 || e.keyCode == 76,
           window?.firstResponder.map(isInside) ?? false || !isHidden && superview != nil {
            if m.dirty { m.save() } else { m.close() }
            return true
        }
        return super.performKeyEquivalent(with: e)
    }
    override func cancelOperation(_ sender: Any?) { if m.dirty { m.revert() } else { m.close() } }
    private func isInside(_ r: NSResponder) -> Bool { (r as? NSView)?.isDescendant(of: self) ?? false }
}

/// A 1-px soft line.
@MainActor final class PLHairline: NSView {
    override func draw(_ dirtyRect: NSRect) { NSTokens.lineSoft.setFill(); bounds.fill() }
}

/// One line of the editor: a rule or a group.
@MainActor final class PLSmartLineView: NSView, NSTextFieldDelegate {
    unowned let editor: PLSmartEditorView
    var m: SmartEditorModel { editor.m }
    private(set) var nodeID: AnyHashable = 0
    private var path: [Int] = []
    private var depth = 0
    private var node = SmartNode.group()
    private let hitMark = NSImageView()
    private let notToggle = PLNotToggle()
    private let plus = PLButton(icon: "plus", size: 10)
    private let addGroup = PLButton(title: SmartS.addGroup, icon: nil, kind: .ghost, label: false)
    private let remove = PLButton(icon: "xmark", size: 10)
    /// The middle controls, left to right (rebuilt when the line's shape changes).
    private var controls: [NSView] = []
    private var shapeKey = ""
    private var fields: [NSTextField] = []

    init(editor: PLSmartEditorView) {
        self.editor = editor
        super.init(frame: .zero)
        notToggle.handler = { [weak self] in guard let self else { return }; self.m.edit(self.path) { $0.not.toggle() } }
        notToggle.toolTip = SmartS.notTip
        plus.toolTip = SmartS.addRuleTip; plus.setAccessibilityLabel(SmartS.addRuleTip)
        plus.handler = { [weak self] in guard let self else { return }; self.m.add(.rule(.tag), at: self.path) }
        addGroup.toolTip = SmartS.addGroupTip
        addGroup.handler = { [weak self] in guard let self else { return }; self.m.add(.group(any: !self.node.any, [.rule(.tag)]), at: self.path) }
        remove.toolTip = SmartS.removeTip; remove.setAccessibilityLabel(SmartS.removeTip)
        remove.handler = { [weak self] in guard let self else { return }; self.m.remove(self.path) }
        for v in [hitMark, notToggle, plus, addGroup, remove] as [NSView] { addSubview(v) }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    func configure(path p: [Int], depth d: Int, node n: SmartNode, hit: Bool?) {
        path = p; depth = d; node = n; nodeID = n.id
        if let hit {
            hitMark.isHidden = false
            hitMark.image = NSImage(systemSymbolName: hit ? "checkmark" : "xmark", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 9.5, weight: .bold))
            hitMark.contentTintColor = hit ? NSColor(Tokens.green) : NSColor(Tokens.danger)
        } else { hitMark.isHidden = true }
        notToggle.on = n.not
        plus.isHidden = !n.isGroup; addGroup.isHidden = !n.isGroup
        remove.isHidden = p.isEmpty
        buildControls()
        needsLayout = true
    }

    private func menuButton(_ title: String, weight: NSFont.Weight = .regular, _ items: @escaping @MainActor () -> [TrackMenuItem]) -> PLMenuButton {
        let b = PLMenuButton(title: title, font: Typo.nsBody(12, weight: weight))
        b.items = items
        return b
    }
    private func muted(_ s: String) -> NSTextField { let t = PLText.body(s, 12, color: NSTokens.muted); return t }

    /// A plain number / text field over a hairline. Typing edits the draft; a refresh doesn't overwrite it while focused.
    private func field(_ value: String, placeholder: String, mono: Bool, width: CGFloat, tag: Int) -> NSTextField {
        let t = PLUnderlineField()
        t.font = mono ? Typo.nsMono(12) : Typo.nsBody(12)
        t.placeholderString = placeholder
        t.stringValue = value
        t.tag = tag
        t.delegate = self
        t.frame.size = NSSize(width: width, height: 20)
        fields.append(t)
        return t
    }

    private func buildControls() {
        let n = node, p = path, m = m, library = editor.app.library
        // Fields being typed into keep their view (and caret): only rebuild when the line's shape changed.
        let key = "\(n.isGroup)|\(n.field.rawValue)|\(n.never)"
        if key == shapeKey, !controls.isEmpty {
            updateValues()
            return
        }
        shapeKey = key
        for v in controls { v.removeFromSuperview() }
        controls = []; fields = []
        var c: [NSView] = []
        if n.isGroup {
            c.append(menuButton(n.any ? SmartS.any : SmartS.all, weight: .semibold) {
                [.action(SmartS.all) { m.edit(p) { $0.any = false } }, .action(SmartS.any) { m.edit(p) { $0.any = true } }]
            })
            if !SmartS.ofThese.isEmpty { c.append(muted(SmartS.ofThese)) }
        } else {
            c.append(menuButton(n.field.label, weight: .medium) {
                var items: [TrackMenuItem] = []
                for (i, group) in SmartField.menu.enumerated() {
                    if i > 0 { items.append(.divider) }
                    for f in group {
                        items.append(.action(f.label) { m.edit(p) { x in let keepNot = x.not; let id = x.id; x = .rule(f, not: keepNot); x.id = id } })
                    }
                }
                return items
            })
            switch n.field.shape {
            case .tag:
                c.append(menuButton(Self.tagTitle(n.value)) {
                    m.fields.categories.map { cat in
                        .submenu(cat.name, cat.tags.map { t in
                            .action("\(t.parent.map { "\($0) › " } ?? "")\(t.name)  (\(t.count))") { m.edit(p) { $0.value = "\(cat.name):\(t.name)" } }
                        })
                    }
                })
            case .text:
                c.append(menuButton(n.op == "is" ? SmartS.isOp : SmartS.contains) {
                    [.action(SmartS.contains) { m.edit(p) { $0.op = "contains" } }, .action(SmartS.isOp) { m.edit(p) { $0.op = "is" } }]
                })
                c.append(field(n.value, placeholder: "", mono: false, width: 180, tag: 0))
            case .range:
                c.append(field(n.min.map(SmartNodeFormat.n) ?? "", placeholder: SmartS.min, mono: true, width: 52, tag: 1))
                c.append(PLText.body("–", 12, color: NSTokens.faint))
                c.append(field(n.max.map(SmartNodeFormat.n) ?? "", placeholder: SmartS.max, mono: true, width: 52, tag: 2))
            case .keys:
                c.append(multi(n.values, all: m.fields.keys, empty: SmartS.pickKeys))
            case .types:
                c.append(multi(n.values, all: m.fields.types.map(\.name), empty: SmartS.pickTypes))
            case .days:
                c.append(muted(SmartS.inLast))
                c.append(field(n.days.map(SmartNodeFormat.n) ?? "", placeholder: "30", mono: true, width: 52, tag: 3))
                c.append(muted(SmartS.days))
            case .lastPlayed:
                c.append(menuButton(n.never ? SmartS.never : SmartS.within) {
                    [.action(SmartS.within) { m.edit(p) { $0.never = false } }, .action(SmartS.never) { m.edit(p) { $0.never = true } }]
                })
                if !n.never {
                    c.append(field(n.days.map(SmartNodeFormat.n) ?? "", placeholder: "30", mono: true, width: 52, tag: 3))
                    c.append(muted(SmartS.days))
                }
            case .hours:
                c.append(muted(SmartS.inLast))
                c.append(field(n.days.map(SmartNodeFormat.n) ?? "", placeholder: "12", mono: true, width: 52, tag: 3))
                c.append(muted(SmartS.hours))
            case .pair:
                c.append(muted(SmartS.pairWith))
                c.append(menuButton(n.value.isEmpty ? SmartS.anyPair : (library.track(id: n.value)?.title ?? n.value)) { [weak self] in
                    var items: [TrackMenuItem] = [.action(SmartS.anyPair) { m.edit(p) { $0.value = "" } }, .divider]
                    for t in self?.pairedTracks ?? [] { items.append(.action("\(t.title) — \(t.artist)") { m.edit(p) { $0.value = t.id } }) }
                    return items
                })
            case .flag:
                break
            }
        }
        controls = c
        for v in c { addSubview(v) }
    }

    /// Same shape: new titles / values in place (fields only when not being typed into).
    private func updateValues() {
        let n = node, library = editor.app.library
        var menus = controls.compactMap { $0 as? PLMenuButton }.makeIterator()
        if n.isGroup { menus.next()?.setTitle(n.any ? SmartS.any : SmartS.all); return }
        menus.next()?.setTitle(n.field.label)
        switch n.field.shape {
        case .tag: menus.next()?.setTitle(Self.tagTitle(n.value))
        case .text: menus.next()?.setTitle(n.op == "is" ? SmartS.isOp : SmartS.contains)
        case .keys: menus.next()?.setTitle(n.values.isEmpty ? SmartS.pickKeys : n.values.map { $0.uppercased() }.joined(separator: " / "))
        case .types: menus.next()?.setTitle(n.values.isEmpty ? SmartS.pickTypes : n.values.map { $0.uppercased() }.joined(separator: " / "))
        case .lastPlayed: menus.next()?.setTitle(n.never ? SmartS.never : SmartS.within)
        case .pair: menus.next()?.setTitle(n.value.isEmpty ? SmartS.anyPair : (library.track(id: n.value)?.title ?? n.value))
        default: break
        }
        for f in fields where f.currentEditor() == nil {
            let v: String
            switch f.tag {
            case 0: v = n.value
            case 1: v = n.min.map(SmartNodeFormat.n) ?? ""
            case 2: v = n.max.map(SmartNodeFormat.n) ?? ""
            default: v = n.days.map(SmartNodeFormat.n) ?? ""
            }
            if f.stringValue != v { f.stringValue = v }
        }
    }

    static func tagTitle(_ v: String) -> String { v.isEmpty ? SmartS.pickTag : (v.split(separator: ":", maxSplits: 1).last.map(String.init) ?? v) }

    private func multi(_ chosen: [String], all: [String], empty: String) -> PLMenuButton {
        let p = path, m = m
        return menuButton(chosen.isEmpty ? empty : chosen.map { $0.uppercased() }.joined(separator: " / ")) { [weak self] in
            let now = self?.node.values ?? chosen
            return all.map { k in
                .action(k.uppercased(), symbol: now.contains(k) ? "checkmark" : nil) {
                    m.edit(p) { n in if let i = n.values.firstIndex(of: k) { n.values.remove(at: i) } else { n.values.append(k) } }
                }
            }
        }
    }

    var pairedTracks: [Track] {
        let app = editor.app
        let ids = Set(app.pairs.pairs.flatMap { [$0.from, $0.to] })
        return app.library.tracks(ids: Array(ids)).sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }.prefix(80).map { $0 }
    }

    func controlTextDidChange(_ n: Notification) {
        guard let f = n.object as? NSTextField else { return }
        let s = f.stringValue
        let d = Double(s.replacingOccurrences(of: ",", with: "."))
        switch f.tag {
        case 0: m.edit(path) { $0.value = s }
        case 1: m.edit(path) { $0.min = d }
        case 2: m.edit(path) { $0.max = d }
        default: m.edit(path) { $0.days = d }
        }
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        hitMark.frame = NSRect(x: 0, y: (h - 12) / 2, width: 12, height: 12)
        var x = 12 + Tokens.s2 + CGFloat(depth) * 18 + Tokens.s2
        let ns = notToggle.intrinsicContentSize
        notToggle.frame = NSRect(x: x, y: (h - ns.height) / 2, width: ns.width, height: ns.height)
        x += ns.width + Tokens.s2
        // Right side: × , Group, +
        var r = bounds.width
        for b in [remove, addGroup, plus] where !b.isHidden {
            let s = b.intrinsicContentSize
            r -= s.width
            b.frame = NSRect(x: r, y: (h - s.height) / 2, width: s.width, height: s.height)
            r -= Tokens.s2
        }
        for v in controls {
            let s: NSSize
            if let t = v as? PLUnderlineField { s = t.frame.size }
            else if let t = v as? NSTextField { s = NSSize(width: ceil(t.attributedStringValue.size().width) + 5, height: FastLabel.lineHeight(t.font!)) }
            else { s = v.intrinsicContentSize }
            let w = min(s.width, max(0, r - Tokens.s2 - x))
            v.frame = NSRect(x: x - (v is NSTextField && !(v is PLUnderlineField) ? 2 : 0), y: (h - s.height) / 2, width: w, height: s.height)
            x += w + Tokens.s2
        }
    }
}

/// The NOT pill: small caps text, red with a border when on.
@MainActor final class PLNotToggle: NSButton {
    var handler: (() -> Void)?
    var on = false { didSet { if on != oldValue { needsDisplay = true; setAccessibilityValue(on ? "on" : "off") } } }
    init() {
        super.init(frame: .zero)
        isBordered = false; title = ""; target = self; action = #selector(fire)
        setAccessibilityLabel(SmartS.notToggle)
        setAccessibilityRole(.checkBox)
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc private func fire() { handler?() }
    private var text: NSAttributedString {
        NSAttributedString(string: SmartS.notToggle, attributes: [
            .font: Typo.nsLabel(10).withWeight(on ? .bold : .medium), .kern: 1.0,
            .foregroundColor: on ? NSColor(Tokens.danger) : NSTokens.faint.withAlphaComponent(0.7)])
    }
    override var intrinsicContentSize: NSSize { let s = text.size(); return NSSize(width: ceil(s.width) + 10, height: ceil(s.height) + 4) }
    override func draw(_ dirtyRect: NSRect) {
        if on {
            NSColor(Tokens.danger).withAlphaComponent(0.6).setStroke()
            let p = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Tokens.radius, yRadius: Tokens.radius)
            p.lineWidth = 1; p.stroke()
        }
        let t = text, s = t.size()
        t.draw(at: NSPoint(x: (bounds.width - s.width) / 2, y: (bounds.height - s.height) / 2))
    }
}

/// A borderless menu button (title + small chevron), like SwiftUI's `.menuStyle(.borderlessButton)`; the menu is built
/// when clicked.
@MainActor final class PLMenuButton: NSButton {
    var items: (@MainActor () -> [TrackMenuItem])?
    private let titleFont: NSFont
    private var text: String
    private static let chevron = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 8, weight: .semibold))
    init(title t: String, font: NSFont) {
        titleFont = font; text = t
        super.init(frame: .zero)
        isBordered = false; title = ""; target = self; action = #selector(open)
        setAccessibilityLabel(t)
        setAccessibilityRole(.popUpButton)
    }
    required init?(coder: NSCoder) { fatalError() }
    func setTitle(_ t: String) {
        guard t != text else { return }
        text = t; setAccessibilityLabel(t); invalidateIntrinsicContentSize(); needsDisplay = true; superview?.needsLayout = true
    }
    private var attributed: NSAttributedString { NSAttributedString(string: text, attributes: [.font: titleFont, .foregroundColor: NSTokens.text]) }
    override var intrinsicContentSize: NSSize { let s = attributed.size(); return NSSize(width: ceil(s.width) + 4 + 10, height: max(20, ceil(s.height) + 4)) }
    override func draw(_ dirtyRect: NSRect) {
        let a = attributed, s = a.size()
        a.draw(with: NSRect(x: 0, y: (bounds.height - s.height) / 2, width: max(0, bounds.width - 14), height: s.height),
               options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        if let c = Self.chevron {
            let t = NSImage(size: c.size, flipped: false) { r in c.draw(in: r); NSTokens.muted.set(); r.fill(using: .sourceAtop); return true }
            t.draw(in: NSRect(x: bounds.width - c.size.width - 1, y: (bounds.height - c.size.height) / 2, width: c.size.width, height: c.size.height))
        }
    }
    @objc private func open() {
        guard let items else { return }
        SummitMenu.popUp(items(), in: self, at: NSPoint(x: 0, y: bounds.height + 2))
    }
}

/// A plain text field over a hairline (SwiftUI `.textFieldStyle(.plain)` + `Hairline()` underneath).
@MainActor final class PLUnderlineField: NSTextField {
    override init(frame: NSRect) {
        super.init(frame: frame)
        isBordered = false; drawsBackground = false; focusRingType = .none
        textColor = NSTokens.text
        cell?.usesSingleLineMode = true
        cell?.lineBreakMode = .byTruncatingTail
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        NSTokens.line.setFill()
        NSRect(x: 0, y: isFlipped ? bounds.maxY - 1 : 0, width: bounds.width, height: 1).fill()
    }
}

private extension NSFont {
    func withWeight(_ w: NSFont.Weight) -> NSFont {
        let d = fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: w]])
        return NSFont(descriptor: d, size: pointSize) ?? self
    }
}
