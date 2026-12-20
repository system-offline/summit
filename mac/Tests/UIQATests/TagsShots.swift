import AppKit
import SwiftUI
import Testing
import SummitKit
@testable import Summit
@testable import SummitUI

/// [tagui] Screenshots for the user at 1512×945: `SUMMIT_TAG_SHOTS=<folder> scripts/uiqa.sh --filter TagsShots`.
/// The Tags column + selection, the Grouped view, active filter chips, the ⌘T palette over the library, and the
/// right-click menu (its real items, drawn over the library: a popped-up NSMenu can't be captured off screen).
extension UIQA {
@MainActor @Suite(.serialized) struct TagsShots {
    static var dir: String? { ProcessInfo.processInfo.environment["SUMMIT_TAG_SHOTS"] }

    static func image(_ v: NSView) -> NSBitmapImageRep? {
        guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return nil }
        v.cacheDisplay(in: v.bounds, to: rep)
        return rep
    }

    static func save(_ rep: NSBitmapImageRep, _ name: String) {
        guard let dir else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
    }

    /// Draw `top` over `base` at a point (top-left origin, points).
    static func composite(_ base: NSBitmapImageRep, _ layers: [(NSImage, CGPoint)]) -> NSBitmapImageRep {
        let size = base.size
        let img = NSImage(size: size)
        img.lockFocus()
        base.draw(in: NSRect(origin: .zero, size: size))
        for (l, p) in layers {
            l.draw(in: NSRect(x: p.x, y: size.height - p.y - l.size.height, width: l.size.width, height: l.size.height))
        }
        img.unlockFocus()
        let rep = NSBitmapImageRep(data: img.tiffRepresentation!)!
        rep.size = size
        return rep
    }

    /// A menu drawn from its real NSMenu items (macOS dark menu look).
    static func drawMenu(_ m: NSMenu, highlight: String? = nil) -> NSImage {
        let font = NSFont.menuFont(ofSize: 13)
        let items = m.items
        let w: CGFloat = max(220, items.map { ($0.title as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0 + 0) + 70
        let rowH: CGFloat = 22, sepH: CGFloat = 11
        let h = items.reduce(CGFloat(10)) { $0 + ($1.isSeparatorItem ? sepH : rowH) }
        let img = NSImage(size: NSSize(width: w, height: h))
        img.lockFocus()
        let bg = NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: w, height: h), xRadius: 8, yRadius: 8)
        NSColor(calibratedWhite: 0.16, alpha: 0.98).setFill(); bg.fill()
        NSColor(calibratedWhite: 1, alpha: 0.12).setStroke(); bg.stroke()
        var y = h - 5
        for it in items {
            if it.isSeparatorItem {
                y -= sepH
                NSColor(calibratedWhite: 1, alpha: 0.12).setFill()
                NSRect(x: 10, y: y + sepH / 2, width: w - 20, height: 1).fill()
                continue
            }
            y -= rowH
            if it.title == highlight {
                NSColor.controlAccentColor.setFill()
                NSBezierPath(roundedRect: NSRect(x: 5, y: y + 1, width: w - 10, height: rowH - 2), xRadius: 4, yRadius: 4).fill()
            }
            let color: NSColor = it.isEnabled ? .white : NSColor(calibratedWhite: 1, alpha: 0.35)
            if let i = it.image {
                let t = NSImage(size: i.size, flipped: false) { r in i.draw(in: r); color.set(); r.fill(using: .sourceAtop); return true }
                t.draw(in: NSRect(x: 12, y: y + (rowH - 14) / 2, width: 14, height: 14))
            }
            (it.title as NSString).draw(at: NSPoint(x: 34, y: y + 3), withAttributes: [.font: font, .foregroundColor: color])
            if it.submenu != nil {
                ("›" as NSString).draw(at: NSPoint(x: w - 20, y: y + 2), withAttributes: [.font: font, .foregroundColor: color])
            }
        }
        img.unlockFocus()
        return img
    }

    @Test func shots() async throws {
        guard Self.dir != nil else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            TagsUITests.reset()
            defer { TagsUITests.reset() }
            let size = UIHost.fullScreen1512
            let app = try TagsUITests.app(Route(.library, "songs"))
            let h = UIHost(size: size) { RootView().environment(app) }
            defer { h.close() }
            app.window = h.window
            h.pump(0.8)
            let table = try #require(TagsUITests.trackTables(in: h.host).first)
            table.selectRowIndexes(IndexSet([1, 2, 3]), byExtendingSelection: false)
            h.pump(0.4)
            let base = try #require(Self.image(h.host))
            Self.save(base, "1-tags-column-1512x945")

            // The right-click menu (real items) with Add Tag ▸ and its Beat ▸ submenu.
            let m = try #require(table.menu)
            m.delegate?.menuNeedsUpdate?(m)
            let addItem = try #require(m.items.first { $0.title.hasPrefix(TagS.addTag) })
            let add = try #require(addItem.submenu)
            let beat = try #require(add.items.first { $0.title.hasPrefix("Beat") }?.submenu)
            let rowY = table.convert(table.rect(ofRow: 2), to: nil)
            let at = CGPoint(x: 520, y: size.height - rowY.maxY + 10)
            let main = Self.drawMenu(m, highlight: addItem.title)
            let idx = m.items.firstIndex(of: addItem)!
            let subY = at.y + 5 + m.items[..<idx].reduce(0) { $0 + ($1.isSeparatorItem ? 11 : 22) }
            let sub = Self.drawMenu(add, highlight: add.items.first { $0.title.hasPrefix("Beat") }?.title)
            let bIdx = add.items.firstIndex { $0.title.hasPrefix("Beat") }!
            let beatY = subY + 5 + add.items[..<bIdx].reduce(0) { $0 + ($1.isSeparatorItem ? 11 : 22) }
            let shot = Self.composite(base, [(main, at), (sub, CGPoint(x: at.x + main.size.width - 4, y: subY - 5)),
                                             (Self.drawMenu(beat), CGPoint(x: at.x + main.size.width + sub.size.width - 8, y: beatY - 5))])
            Self.save(shot, "2-right-click-menu-1512x945")
            let rem = try #require(m.items.first { $0.title == TagS.removeTag }?.submenu)
            let rIdx = m.items.firstIndex { $0.title == TagS.removeTag }!
            let remY = at.y + 5 + m.items[..<rIdx].reduce(0) { $0 + ($1.isSeparatorItem ? 11 : 22) }
            Self.save(Self.composite(base, [(Self.drawMenu(m, highlight: TagS.removeTag), at),
                                            (Self.drawMenu(rem), CGPoint(x: at.x + main.size.width - 4, y: remY - 5))]),
                      "3-remove-tag-menu-1512x945")

            // ⌘T palette over the library.
            TagsUI.shared.openPalette(["t1", "t2", "t3"])
            TagPalette.shared.model.query = ""
            h.pump(0.4)
            if let p = TagPalette.shared.panel, let v = p.contentView, let pi = Self.image(v) {
                let img = NSImage(size: pi.size); img.addRepresentation(pi)
                Self.save(Self.composite(base, [(img, CGPoint(x: (size.width - pi.size.width) / 2, y: 140))]), "4-tag-palette-1512x945")
            }
            TagPalette.shared.close()

            // Filters on: chips + narrowed list.
            BrowseModel.shared.trackFilter = TrackFilter(include: [11, 20], exclude: [30], mode: .any, bpm: BPMRange(min: 122, max: 126))
            h.pump(0.5)
            if let r = Self.image(h.host) { Self.save(r, "5-filter-chips-1512x945") }

            // Grouped view (by Beat).
            BrowseModel.shared.trackFilter = TrackFilter()
            BrowseModel.shared.songSort = .grouped
            BrowseModel.shared.groupCategory = 1
            h.pump(0.6)
            if let r = Self.image(h.host) { Self.save(r, "6-grouped-view-1512x945") }

            // Settings › Tags.
            BrowseModel.shared.songSort = .az
            app.router.go(.settings, "tags")
            h.pump(1.0)
            if let r = Self.image(h.host) { Self.save(r, "7-settings-tags-1512x945") }
        }
    }
}
}
