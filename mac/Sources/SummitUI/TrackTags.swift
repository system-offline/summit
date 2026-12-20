import AppKit
import SummitKit
import SwiftUI

// [tagui] Tag chips in the AppKit track tables (TrackTable, the Perform browser). The app installs
// the providers (TagsUI); the tables only draw. Chips are flat: a colored dot and the name, no boxes.

public struct TrackChip: Hashable {
    public var name: String
    public var color: NSColor
    public init(name: String, color: NSColor) { self.name = name; self.color = color }
}

@MainActor
public enum TrackTagChips {
    public static var chips: (String) -> [TrackChip] = { _ in [] }
    /// Posted when tags changed: visible rows redraw their Tags cells.
    public static let changed = Notification.Name("summit.trackTags.changed")

    static let font = Typo.nsBody(11)

    public static func attributed(_ chips: [TrackChip], size: CGFloat = 11) -> NSAttributedString {
        let a = NSMutableAttributedString()
        let f = size == 11 ? font : Typo.nsBody(size)
        let dot = Typo.nsBody(size - 3)
        for (i, c) in chips.enumerated() {
            if i > 0 { a.append(NSAttributedString(string: "   ", attributes: [.font: f])) }
            a.append(NSAttributedString(string: "●", attributes: [.font: dot, .foregroundColor: c.color, .baselineOffset: 1.5]))
            a.append(NSAttributedString(string: " " + c.name, attributes: [.font: f, .foregroundColor: NSTokens.muted]))
        }
        let ps = NSMutableParagraphStyle(); ps.lineBreakMode = .byTruncatingTail
        a.addAttribute(.paragraphStyle, value: ps, range: NSRange(location: 0, length: a.length))
        return a
    }

    /// Tag colors: distinct hues (the Ice Wire palette is all blues; tags need to tell apart at a glance).
    public static let tagPalette: [(name: String, hex: UInt32)] = [
        ("blue", 0x4C8DFF), ("cyan", 0x5CD6F0), ("teal", 0x3FD9B0), ("green", 0x7BD35A), ("yellow", 0xF2D04B),
        ("orange", 0xF59A3C), ("red", 0xF0555F), ("pink", 0xF27AC0), ("purple", 0xA77BFF), ("gray", 0x9AA6BC),
    ]

    static func ns(_ v: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((v >> 16) & 0xFF) / 255, green: CGFloat((v >> 8) & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }

    /// A tag's color: its own; else the color its name says ("Blue", "Red"…); else a stable one from the palette.
    public static func color(hex: String?, id: Int, name: String = "") -> NSColor {
        if let hex, !hex.isEmpty, let v = UInt32(hex.trimmingCharacters(in: CharacterSet(charactersIn: "#")), radix: 16) { return ns(v) }
        let n = name.lowercased()
        if let c = tagPalette.first(where: { $0.name == n || (n == "grey" && $0.name == "gray") || (n == "violet" && $0.name == "purple") }) { return ns(c.hex) }
        return ns(tagPalette[abs(id) % tagPalette.count].hex)
    }
}

/// The Tags cell: chips on one line (truncating).
public final class TagChipsCell: NSTableCellView {
    let label = NSTextField(labelWithString: "")
    public init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        label.lineBreakMode = .byTruncatingTail
        label.cell?.truncatesLastVisibleLine = true
        label.translatesAutoresizingMaskIntoConstraints = false
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        addSubview(label)
        textField = label
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError() }
    @MainActor public func set(_ id: String) {
        let chips = TrackTagChips.chips(id)
        label.attributedStringValue = TrackTagChips.attributed(chips)
        toolTip = chips.isEmpty ? nil : chips.map(\.name).joined(separator: ", ")
    }
}

/// [tagui] The tracks last selected in any track list (⌘T tags them when no list has focus).
@MainActor
public enum TrackSelectionHub {
    public private(set) static var current: [String] = []
    public static func note(_ ids: [String]) { current = ids }
}
