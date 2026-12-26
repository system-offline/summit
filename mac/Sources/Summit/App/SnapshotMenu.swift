import AppKit
import SummitUI

/// Snapshot QA (`SUMMIT_SNAPSHOT_MENU=0,2,3,5` on a screen with a track table, e.g. Library): selects those rows
/// (like Cmd-click), builds the table's real right-click menu (`menuNeedsUpdate`, the shared track menu) and draws
/// its items over the snapshot next to the last selected row. Context menus are separate windows that
/// `cacheDisplay` can't capture, so this renders the same NSMenuItems (titles, symbols, enabled state).
@MainActor
enum SnapshotMenu {
    static var rows: [Int]? {
        ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_MENU"].map { $0.split(separator: ",").compactMap { Int($0) } }
    }

    static func table(in v: NSView) -> NSTableView? {
        guard !v.isHidden && !NSView.isVeiled(v) else { return nil }
        if let t = v as? NSTableView, t.menu?.delegate != nil, t.numberOfRows > 0 { return t }
        for s in v.subviews { if let t = table(in: s) { return t } }
        return nil
    }

    /// Selects the rows; call, wait a moment for the views to update, then `menu`.
    static func select(_ root: NSView) {
        guard let rows, let t = table(in: root) else { return }
        t.window?.makeFirstResponder(t)
        t.selectRowIndexes(IndexSet(rows.filter { $0 < t.numberOfRows }), byExtendingSelection: false)
    }

    /// The built menu and where it opens (root view coordinates, top-left origin).
    static func menu(_ root: NSView) -> (NSMenu, CGPoint)? {
        guard rows != nil, let t = table(in: root), let m = t.menu, let last = t.selectedRowIndexes.last else { return nil }
        m.delegate?.menuNeedsUpdate?(m)
        let r = t.convert(t.rect(ofRow: last), to: root)
        let y = root.isFlipped ? r.midY : root.bounds.height - r.midY
        return (m, CGPoint(x: t.convert(t.bounds, to: root).minX + 260, y: y))
    }

    /// Draws the menu into the composited snapshot (`ctx` is y-up, `scale` px per point).
    static func draw(_ menu: NSMenu, at p: CGPoint, in ctx: CGContext, size: CGSize, scale: CGFloat) {
        let font = NSFont.menuFont(ofSize: 13)
        let rowH: CGFloat = 22, sepH: CGFloat = 11, pad: CGFloat = 5
        let items = menu.items
        let width = max(220, items.map { ($0.title as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0) + 64
        let height = items.reduce(pad * 2) { $0 + ($1.isSeparatorItem ? sepH : rowH) }
        var origin = p
        origin.y = min(origin.y, size.height - height - 8)
        let gc = NSGraphicsContext(cgContext: ctx, flipped: true)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = gc
        ctx.saveGState()
        ctx.scaleBy(x: scale, y: scale)
        // Flip to top-left coordinates.
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)
        let frame = CGRect(x: origin.x, y: origin.y, width: width, height: height)
        ctx.setShadow(offset: CGSize(width: 0, height: -6), blur: 18, color: NSColor.black.withAlphaComponent(0.55).cgColor)
        let bg = NSBezierPath(roundedRect: frame, xRadius: 7, yRadius: 7)
        NSColor(calibratedWhite: 0.16, alpha: 0.98).setFill(); bg.fill()
        ctx.setShadow(offset: .zero, blur: 0, color: nil)
        NSColor(calibratedWhite: 1, alpha: 0.12).setStroke(); bg.lineWidth = 0.5; bg.stroke()
        var y = origin.y + pad
        for it in items {
            if it.isSeparatorItem {
                NSColor(calibratedWhite: 1, alpha: 0.12).setFill()
                CGRect(x: origin.x + 10, y: y + sepH / 2, width: width - 20, height: 0.5).fill()
                y += sepH; continue
            }
            let color = it.isEnabled ? NSColor(calibratedWhite: 0.92, alpha: 1) : NSColor(calibratedWhite: 0.92, alpha: 0.35)
            if let img = it.image?.withSymbolConfiguration(.init(pointSize: 12, weight: .regular).applying(.init(paletteColors: [color]))) {
                let s = img.size
                img.draw(in: CGRect(x: origin.x + 12 + (16 - s.width) / 2, y: y + (rowH - s.height) / 2, width: s.width, height: s.height),
                         from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            }
            let a = NSAttributedString(string: it.title, attributes: [.font: font, .foregroundColor: color])
            a.draw(at: CGPoint(x: origin.x + 36, y: y + (rowH - a.size().height) / 2))
            if it.hasSubmenu {
                let c = NSAttributedString(string: "›", attributes: [.font: font, .foregroundColor: color])
                c.draw(at: CGPoint(x: frame.maxX - 18, y: y + (rowH - c.size().height) / 2))
            }
            y += rowH
        }
        ctx.restoreGState()
        NSGraphicsContext.restoreGraphicsState()
    }
}
