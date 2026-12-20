import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagui] ⌘T: a small palette over the window. Type to filter, ↑↓ to move, ↩ toggles the tag across the selection
// (adds it to all unless all have it, then removes it), Esc or a click outside closes. Shows which tags the
// selection has fully (✓) or partly (–, "n of m"). A name no tag has offers "Create “name” in <category>".

@MainActor @Observable
final class TagPaletteModel {
    var ids: [String] = []
    var query = ""
    var cursor = 0
    /// Bumped after every toggle (the rows re-read the store).
    var tick = 0

    enum Row: Hashable {
        case tag(Int)
        case create(String, category: Int)
    }

    func rows(_ s: TagStore) -> [Row] {
        _ = tick
        let q = query.trimmingCharacters(in: .whitespaces)
        let words = BrowseModel.words(q)
        let cov = s.coverage(ids)
        var tags = s.tags.filter { t in
            guard !words.isEmpty else { return true }
            let hay = BrowseModel.words(t.name + " " + (s.category(t.category)?.name ?? "")).joined(separator: " ")
            return words.allSatisfy { hay.contains($0) }
        }
        // The selection's tags first, then recent, then the catalogue order.
        let recent = Dictionary(s.recent.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        let catPos = Dictionary(s.categories.map { ($0.id, $0.position) }, uniquingKeysWith: { a, _ in a })
        tags.sort { a, b in
            let ha = (cov[a.id] ?? 0) > 0 ? 0 : 1, hb = (cov[b.id] ?? 0) > 0 ? 0 : 1
            if ha != hb { return ha < hb }
            let ra = recent[a.id] ?? 99, rb = recent[b.id] ?? 99
            if ra != rb { return ra < rb }
            return (catPos[a.category] ?? 99, a.position, a.id) < (catPos[b.category] ?? 99, b.position, b.id)
        }
        var out = tags.map { Row.tag($0.id) }
        if !q.isEmpty, !s.tags.contains(where: { $0.name.caseInsensitiveCompare(q) == .orderedSame }) {
            out += s.categories.map { Row.create(q, category: $0.id) }
        }
        return out
    }
}

@MainActor
final class TagPalette: NSObject, NSWindowDelegate {
    static let shared = TagPalette()
    let model = TagPaletteModel()
    private(set) var panel: NSPanel?
    private var monitor: Any?
    var isOpen: Bool { panel?.isVisible == true }

    func open(ids: [String], create: Bool = false, in window: NSWindow? = nil) {
        close()
        guard let app = TagsUI.shared.model else { return }
        model.ids = ids
        model.query = ""
        model.cursor = 0
        let p = PalettePanel(contentRect: NSRect(x: 0, y: 0, width: 460, height: 420), styleMask: [.borderless], backing: .buffered, defer: false)
        p.isFloatingPanel = true
        p.level = .floating
        p.backgroundColor = .clear
        p.isOpaque = false
        p.hasShadow = true
        p.delegate = self
        p.onCancel = { [weak self] in self?.close() }
        let host = NSHostingView(rootView: TagPaletteView(m: model, close: { [weak self] in self?.close() }, create: create)
            .environment(app))
        host.frame = p.contentRect(forFrameRect: p.frame)
        p.contentView = host
        let w = window ?? NSApp.keyWindow ?? app.window
        p.alphaValue = w?.alphaValue ?? 1   // (UI tests host windows invisibly: so is the palette)
        if let f = w?.frame {
            p.setFrameOrigin(NSPoint(x: f.midX - 230, y: f.maxY - 140 - 420))
        } else {
            p.center()
        }
        panel = p
        p.makeKeyAndOrderFront(nil)
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, self.isOpen, e.window === self.panel else { return e }
            return self.handle(e.keyCode) ? nil : e
        }
    }

    /// ↑ ↓ ↩ Esc (true = handled). Tests call it directly.
    @discardableResult
    func handle(_ keyCode: UInt16) -> Bool {
        guard let s = TagsUI.shared.store else { return false }
        let rows = model.rows(s)
        switch keyCode {
        case 125: model.cursor = min(model.cursor + 1, max(rows.count - 1, 0)); return true
        case 126: model.cursor = max(model.cursor - 1, 0); return true
        case 36, 76:
            if rows.indices.contains(model.cursor) { activate(rows[model.cursor]) }
            return true
        case 53: close(); return true
        default: return false
        }
    }

    func activate(_ row: TagPaletteModel.Row) {
        guard let s = TagsUI.shared.store else { return }
        switch row {
        case .tag(let id):
            let n = s.coverage(model.ids)[id] ?? 0
            if n == model.ids.count { TagsUI.shared.remove(id, from: model.ids) } else { TagsUI.shared.add(id, to: model.ids) }
            model.tick += 1
        case let .create(name, cat):
            let ids = model.ids
            Task {
                if let id = await s.create(name: name, category: cat) {
                    TagsUI.shared.add(id, to: ids)
                    model.query = ""
                    model.cursor = 0
                    model.tick += 1
                }
            }
        }
    }

    func close() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        let p = panel
        panel = nil
        p?.orderOut(nil)
    }

    func windowDidResignKey(_ notification: Notification) {
        // A click outside closes it (but not while it's being opened in a test without a key window).
        if (notification.object as? NSWindow) === panel, NSApp.isActive { close() }
    }
}

final class PalettePanel: NSPanel {
    var onCancel: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override func cancelOperation(_ sender: Any?) { onCancel?() }
}

struct TagPaletteView: View {
    @Bindable var m: TagPaletteModel
    let close: () -> Void
    var create = false
    @Environment(AppModel.self) private var app
    @FocusState private var focus: Bool

    var body: some View {
        let s = app.tags
        let rows = m.rows(s)
        let cov = s.coverage(m.ids)
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "tag").foregroundStyle(Tokens.sign)
                TextField(create ? L("tag.pal.newPh", en: "Name the new tag…") : L("tag.pal.ph", en: "Tag {n} tracks…", ["n": m.ids.count]),
                          text: Binding(get: { m.query }, set: { m.query = $0; m.cursor = 0 }))
                    .textFieldStyle(.plain).font(Typo.body(14)).focused($focus)
                Text(L("tag.pal.count", en: "{n} selected", ["n": m.ids.count])).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
            }
            .padding(.horizontal, Tokens.s3).frame(height: 44)
            Hairline()
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.element) { i, r in
                            row(r, i: i, s: s, cov: cov).id(i)
                        }
                    }
                }
                .onChange(of: m.cursor) { _, c in proxy.scrollTo(c) }
            }
            Hairline()
            Text(L("tag.pal.hint", en: "↩ add to all (or remove when all have it) · ↑↓ move · Esc close"))
                .font(Typo.body(10.5)).foregroundStyle(Tokens.faint).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Tokens.s3).frame(height: 26)
        }
        .frame(width: 460, height: 420)
        .background(Tokens.menuBg)
        .overlay(RoundedRectangle(cornerRadius: Tokens.radiusLarge).stroke(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radiusLarge))
        .onAppear { focus = true }
        .uiAnchor("tag.palette")
    }

    @ViewBuilder private func row(_ r: TagPaletteModel.Row, i: Int, s: TagStore, cov: [Int: Int]) -> some View {
        let on = i == m.cursor
        HStack(spacing: Tokens.s2) {
            switch r {
            case .tag(let id):
                let t = s.tag(id)
                let n = cov[id] ?? 0
                Text(n == m.ids.count ? "✓" : n > 0 ? "–" : "").font(Typo.mono(12)).foregroundStyle(Tokens.green).frame(width: 14)
                Circle().fill(Color(nsColor: t.map(TagsUI.color) ?? .gray)).frame(width: 7, height: 7)
                Text(t?.name ?? "").font(Typo.body(13)).foregroundStyle(Tokens.text).lineLimit(1)
                Text(s.category(t?.category ?? 0)?.name ?? "").font(Typo.body(11)).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer(minLength: 4)
                if n > 0 && n < m.ids.count { Text(TagS.nOfM(n, m.ids.count)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted) }
                Text(s.count(of: id).formatted()).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).frame(minWidth: 34, alignment: .trailing)
            case let .create(name, cat):
                Image(systemName: "plus").font(.system(size: 10, weight: .semibold)).foregroundStyle(Tokens.sign).frame(width: 14)
                Text(L("tag.pal.create", en: "Create “{t}” in {c}", ["t": name, "c": s.category(cat)?.name ?? ""]))
                    .font(Typo.body(13)).foregroundStyle(Tokens.text).lineLimit(1)
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, Tokens.s3).frame(height: 28)
        .background(on ? Tokens.selection : .clear)
        .contentShape(Rectangle())
        .onTapGesture { m.cursor = i; TagPalette.shared.activate(r) }
    }
}
