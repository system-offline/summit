import AppKit
import SummitUI
import SwiftUI

/// [aklight] Lighting's menus, native. SwiftUI's `Menu` (.borderlessButton) is an AppKit pop-up button behind an
/// adaptor that re-measures itself on every SwiftUI layout of the window (thousands of intrinsic-size invalidations a
/// second while anything on the screen moved): these are the same AppKit control without the adaptor, with a size
/// that only changes when the title does, and items built when the menu opens (SummitMenu), never observed while open.

/// A borderless pull-down: the title (and the pop-up arrow, unless hidden), the menu under it. Same control as
/// SwiftUI's `.menuStyle(.borderlessButton)` Menu.
struct LNativePopUp: NSViewRepresentable {
    let title: String
    /// SwiftUI's borderless Menu drew its label in the system font at the control's size, in the app's tint (it
    /// ignored the label's own font and colour): the same here, so the controls look as before.
    var font: NSFont = .systemFont(ofSize: NSFont.systemFontSize)
    var color: NSColor = NSTokens.sign
    var indicator = true
    /// Titles the button reserves room for (the widest), so choosing another one doesn't move the row.
    var sizedFor: [String] = []
    var help: String?
    var accessibilityLabel: String?
    /// An SF Symbol instead of the title (icon-only rows); the title stays the accessibility label.
    var symbol: String?
    /// A bordered pop-up (what SwiftUI's default `Picker` is), at this control size.
    var bordered = false
    var controlSize: NSControl.ControlSize = .regular
    /// What the items depend on: given, the items are built ahead (in an idle pass after it changes) and kept until it
    /// changes, so opening the menu builds nothing.
    var itemsKey: AnyHashable? = nil
    let items: @MainActor () -> [NSMenuItem]

    func makeNSView(context: Context) -> LPopUpButton {
        let b = LPopUpButton(frame: .zero, pullsDown: true)
        b.isBordered = bordered
        b.controlSize = controlSize
        b.focusRingType = .none
        b.appearance = NSAppearance(named: .darkAqua)
        b.setContentHuggingPriority(.required, for: .horizontal)
        b.setContentCompressionResistancePriority(.required, for: .horizontal)
        update(b)
        return b
    }

    func updateNSView(_ b: LPopUpButton, context: Context) { update(b) }

    private func update(_ b: LPopUpButton) {
        b.build = items
        b.setItemsKey(itemsKey)
        (b.cell as? NSPopUpButtonCell)?.arrowPosition = indicator ? .arrowAtBottom : .noArrow
        if !bordered { b.contentTintColor = color }
        b.set(title: title, font: font, color: color, sizedFor: sizedFor, symbol: symbol)
        if b.toolTip != help { b.toolTip = help }
        b.setAccessibilityLabel(accessibilityLabel ?? title)
    }
}

final class LPopUpButton: NSPopUpButton, NSMenuDelegate {
    var build: (@MainActor () -> [NSMenuItem])?
    private var key = ""
    private var fixed: CGSize?

    override init(frame: NSRect, pullsDown: Bool) {
        super.init(frame: frame, pullsDown: pullsDown)
        menu?.delegate = self
        menu?.autoenablesItems = false
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(title: String, font: NSFont, color: NSColor, sizedFor: [String], symbol: String? = nil) {
        let k = "\(title)|\(font.fontName)|\(font.pointSize)|\(color)|\(sizedFor.joined(separator: "|"))|\(symbol ?? "")"
        guard k != key else { return }   // nothing changed: no intrinsic-size invalidation
        key = k
        let head = menu?.items.first ?? { let i = NSMenuItem(); menu?.addItem(i); return i }()
        head.attributedTitle = NSAttributedString(string: title, attributes: [.font: font, .foregroundColor: color])
        head.title = title
        if let symbol {
            head.attributedTitle = nil; head.title = ""
            head.image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)?
                .withSymbolConfiguration(.init(pointSize: font.pointSize, weight: .regular).applying(.init(paletteColors: [color])))
        } else { head.image = nil }
        if !sizedFor.isEmpty {
            let base = super.intrinsicContentSize
            let own = (title as NSString).size(withAttributes: [.font: font]).width
            let widest = sizedFor.map { ($0 as NSString).size(withAttributes: [.font: font]).width }.max() ?? own
            fixed = CGSize(width: ceil(base.width + max(0, widest - own)), height: base.height)
        } else { fixed = nil }
        invalidateIntrinsicContentSize()
    }

    override var intrinsicContentSize: NSSize { fixed ?? super.intrinsicContentSize }

    private var itemsKey: AnyHashable?
    private var builtKey: AnyHashable?
    private var prebuildPending = false

    func setItemsKey(_ k: AnyHashable?) {
        itemsKey = k
        guard k != nil, k != builtKey, !prebuildPending else { return }
        prebuildPending = true
        ShellRunLoop.after(0.3) { [weak self] in
            guard let self else { return }
            self.prebuildPending = false
            guard self.window != nil, self.itemsKey != nil, self.itemsKey != self.builtKey, let m = self.menu else { return }
            self.fill(m)
        }
    }

    private func fill(_ menu: NSMenu) {
        guard let build else { return }
        while menu.items.count > 1 { menu.removeItem(at: 1) }
        for i in build() { menu.addItem(i) }
        builtKey = itemsKey
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        if itemsKey != nil, itemsKey == builtKey, menu.items.count > 1 { return }   // built ahead, still current
        fill(menu)
    }
}

/// Any SwiftUI label that opens a native menu under itself on click (chips, icons). The label is plain SwiftUI that
/// only changes with its own state; the menu is built when it opens.
struct LMenuButton<Label: View>: View {
    let items: @MainActor () -> [NSMenuItem]
    @ViewBuilder let label: () -> Label
    @State private var anchor = LMenuAnchor.Box()

    var body: some View {
        Button {
            guard let v = anchor.view else { return }
            let m = NSMenu(); m.autoenablesItems = false
            for i in items() { m.addItem(i) }
            m.popUp(positioning: nil, at: NSPoint(x: 0, y: v.bounds.height + 2), in: v)
        } label: { label() }
            .buttonStyle(.plain)
            .background(LMenuAnchor(box: anchor))
    }
}

/// Gives `LMenuButton` an NSView to pop its menu from (flipped: y = bounds.height is the bottom edge).
struct LMenuAnchor: NSViewRepresentable {
    @MainActor final class Box { weak var view: NSView? }
    let box: Box
    func makeNSView(context: Context) -> NSView {
        let v = FlippedView()
        box.view = v
        return v
    }
    func updateNSView(_ v: NSView, context: Context) { box.view = v }
    final class FlippedView: NSView {
        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

/// Menu items for the native menus above: SummitMenu's items, section headers, checkmarks.
@MainActor enum LMenu {
    static func items(_ i: [TrackMenuItem]) -> [NSMenuItem] {
        let m = SummitMenu.make(i)
        let all = m.items
        m.removeAllItems()
        return all
    }
    static func item(_ title: String, checked: Bool = false, enabled: Bool = true, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
        let i = items([.action(title, enabled: enabled, run)])[0]
        i.state = checked ? .on : .off
        return i
    }
    static func header(_ title: String) -> NSMenuItem { NSMenuItem.sectionHeader(title: title) }
    static func note(_ title: String) -> NSMenuItem { let i = NSMenuItem(title: title, action: nil, keyEquivalent: ""); i.isEnabled = false; return i }
    static var divider: NSMenuItem { .separator() }
    /// The font with tabular digits (SwiftUI's `.monospacedDigit()`).
    static func monoDigits(_ f: NSFont) -> NSFont {
        let d = f.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                       NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        return NSFont(descriptor: d, size: f.pointSize) ?? f
    }
}
