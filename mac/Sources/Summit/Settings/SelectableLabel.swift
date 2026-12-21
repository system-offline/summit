import AppKit
import SummitUI
import SwiftUI

/// [akshell] Selectable text for Settings without SwiftUI's `.textSelection(.enabled)`: that one is a
/// SelectionTextField which invalidates its intrinsic size (and lays out the screen) every time its view re-evaluates,
/// even with the same text, so an idle Settings screen laid out once a second while its sections poll. This label
/// sets its text only when it changes and never asks its superview for a layout.
struct SelectableLabel: NSViewRepresentable {
    let text: String
    var font: NSFont = Typo.nsMono(12)
    var color: NSColor = NSTokens.text
    /// 0: as many as the text needs (wraps at the proposed width).
    var lines = 1
    var truncation: NSLineBreakMode = .byTruncatingTail

    final class Field: NSTextField {
        override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
    }

    func makeNSView(context: Context) -> Field {
        let f = Field(labelWithString: text)
        f.isSelectable = true
        f.drawsBackground = false
        f.isBordered = false
        f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        apply(f)
        return f
    }
    func updateNSView(_ f: Field, context: Context) { apply(f) }
    private func apply(_ f: Field) {
        if f.stringValue != text { f.stringValue = text }
        if f.font != font { f.font = font }
        if f.textColor != color { f.textColor = color }
        if f.maximumNumberOfLines != lines { f.maximumNumberOfLines = lines; f.cell?.wraps = lines != 1 }
        if f.lineBreakMode != truncation { f.lineBreakMode = truncation }
        f.cell?.truncatesLastVisibleLine = true
    }
    func sizeThatFits(_ p: ProposedViewSize, nsView f: Field, context: Context) -> CGSize? {
        let maxW = p.width ?? .greatestFiniteMagnitude
        guard let cell = f.cell else { return nil }
        let natural = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: lines == 1 ? .greatestFiniteMagnitude : maxW, height: .greatestFiniteMagnitude))
        let lineH = ceil(font.ascender - font.descender + font.leading)
        let h = lines == 0 ? ceil(natural.height) : min(ceil(natural.height), lineH * CGFloat(lines) + 2)
        return CGSize(width: min(ceil(natural.width), maxW), height: max(h, lineH))
    }
}
