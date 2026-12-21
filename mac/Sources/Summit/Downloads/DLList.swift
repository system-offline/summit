// [downloads] The delta list: one section per group (collapsible, sticky head), one row per track with the one
// action that makes sense for it. Downloaded tracks get an editable cleanup row instead. Keyboard: ↑↓ ⇧ ⌘A Return I ⌫.
import AppKit
import SummitKit
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

struct DLList: View {
    @Bindable var m: DLModel
    @FocusState private var focus: Bool

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                        ForEach(m.visibleGroups, id: \.self) { g in
                            Section {
                                if !m.collapsed.contains(g.rawValue) {
                                    ForEach(m.items(g)) { it in
                                        Group {
                                            if g == .staged { DLCleanupRow(m: m, it: it) } else { DLRow(m: m, it: it) }
                                        }
                                        .id(it.id)
                                        if m.findItem?.id == it.id { DLFindPanel(m: m) }
                                        Hairline(color: Tokens.lineSoft)
                                    }
                                }
                            } header: {
                                DLGroupHeader(m: m, g: g)
                            }
                        }
                    }
                    // Room below the last section, so its last row never sits flush against the key hints.
                    Color.clear.frame(height: Tokens.s8)
                }
                .uiAnchor("dl.list")
                .onChange(of: m.cursor) { _, c in if let c { withAnimation(Tokens.quick) { proxy.scrollTo(c) } } }
                // A section opened by hand scrolls its first rows into view (the last sections sit at the bottom edge).
                .onChange(of: m.collapsed) { old, new in
                    guard let g = m.visibleGroups.first(where: { old.contains($0.rawValue) && !new.contains($0.rawValue) }) else { return }
                    let rows = m.items(g)
                    guard let target = rows.prefix(4).last else { return }
                    withAnimation(Tokens.quick) { proxy.scrollTo(target.id, anchor: .bottom) }
                }
                .onChange(of: m.findItem?.id) { _, id in if let id { withAnimation(Tokens.quick) { proxy.scrollTo(id, anchor: .top) } } }
            }
            Hairline(color: Tokens.lineSoft)
            HStack {
                Text(m.stagedItems.isEmpty ? DLS.listKeys : DLS.keys).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer()
                if m.selection.count > 1 { Text(DLS.bulk(m.selection.count)).font(Typo.body(10.5)).foregroundStyle(Tokens.muted) }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 22)
            .uiAnchor("dl.keys")
        }
        .focusable()
        .focused($focus)
        .focusEffectDisabled()
        .onAppear { focus = true }
        .onKeyPress(phases: .down) { k in key(k) }
        .onExitCommand { if m.findItem != nil { m.closeFind() } else { m.selection = []; m.cursor = nil } }
    }

    private func key(_ k: KeyPress) -> KeyPress.Result {
        let shift = k.modifiers.contains(.shift)
        switch k.key {
        case .upArrow: m.move(-1, extend: shift); return .handled
        case .downArrow: m.move(1, extend: shift); return .handled
        case .return, .space:
            guard !m.selection.isEmpty else { return .ignored }
            m.primaryAction(); return .handled
        case .delete, .deleteForward:
            let staged = m.selectedItems.filter { $0.groupKind == .staged }.map(\.id)
            guard !staged.isEmpty else { return .ignored }
            m.discard(staged); return .handled
        default: break
        }
        if k.characters == "a", k.modifiers.contains(.command) { m.selectAll(); return .handled }
        if k.characters.lowercased() == "i", k.modifiers.isEmpty || k.modifiers == .shift {
            let sel = m.selectedItems
            guard !sel.isEmpty else { return .ignored }
            let hidden = sel.filter { $0.groupKind == .ignored }.map(\.id)
            if hidden.count == sel.count { m.ignore(hidden, false) } else { m.ignore(sel.filter { DLGroup.new.contains($0.groupKind) }.map(\.id)) }
            return .handled
        }
        return .ignored
    }
}

// MARK: - group head

struct DLGroupHeader: View {
    @Environment(PlaylistStore.self) private var playlists
    @Bindable var m: DLModel
    let g: DLGroup

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let items = m.items(g)
        let open = !m.collapsed.contains(g.rawValue)
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Button { m.toggle(g) } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "chevron.right").font(.system(size: 8.5, weight: .bold)).foregroundStyle(Tokens.muted)
                            .rotationEffect(.degrees(open ? 90 : 0)).frame(width: 10)
                        Image(systemName: symbol).font(.system(size: 11)).foregroundStyle(color).frame(width: 14)
                        Text(DLS.group(g)).labelStyle(10.5, color: Tokens.tube, tracking: 1.8)
                        Text("\(items.count)").font(Typo.mono(11)).foregroundStyle(color)
                        Text(DLS.groupHelp(g)).font(Typo.body(11.5)).foregroundStyle(Tokens.faint).lineLimit(1).truncationMode(.tail)
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                trailing(items)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 32)
            Hairline()
        }
        .background(Tokens.bg)
        .uiAnchor("dl.group.\(g.rawValue)")
    }

    @ViewBuilder private func trailing(_ items: [DLItem]) -> some View {
        switch g {
        case .ready:
            FlatButton(DLS.openAll(items.count), icon: "arrow.up.right", compact: true) { m.fetch(items) }.tip(DLS.openAllTip)
        case .staged:
            let sel = items.filter { m.selection.contains($0.id) }
            let target = sel.isEmpty ? items : sel
            Menu {
                ForEach(DLPlaylistNames.all(m, playlists), id: \.self) { n in
                    Button(n) { m.togglePlaylist(n, for: target.map(\.id)) }
                }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "text.badge.plus").font(.system(size: 10))
                    Text(DLS.addPlaylist).font(Typo.label(10)).textCase(.uppercase).tracking(1)
                }
                .foregroundStyle(Tokens.tube).padding(.horizontal, 8).frame(height: 22).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
            FlatButton(DLS.resetNames, kind: .ghost, compact: true) { m.resetEdit(target.map(\.id)) }
        case .ignored:
            // In the (sticky) header, so Restore is in sight even while the rows are below the fold.
            if !items.isEmpty {
                FlatButton(DLS.restoreAll(items.count), icon: "arrow.uturn.backward", compact: true) { m.ignore(items.map(\.id), false) }
                    .uiAnchor("dl.restoreAll")
            }
        default: EmptyView()
        }
    }

    private var symbol: String {
        switch g {
        case .staged: return "pencil.and.list.clipboard"
        case .syncing: return "arrow.down.circle"
        case .handed: return "music.note"
        case .ready: return "arrow.down.to.line"
        case .needsYou: return "hand.tap"
        case .unavailable: return "magnifyingglass"
        case .toBuy: return "cart"
        case .have: return "checkmark"
        case .ignored: return "eye.slash"
        }
    }
    private var color: Color {
        switch g {
        case .staged, .ready: return Tokens.green
        case .needsYou: return Color(hex: 0xFFC46B)
        case .have, .ignored: return Tokens.faint
        default: return Tokens.cyan
        }
    }
}

enum DLPlaylistNames {
    /// Playlists a new track could go to: the lists' mirror playlists first, then the DJ's own.
    @MainActor static func all(_ m: DLModel, _ store: PlaylistStore) -> [String] {
        var out: [String] = []
        for s in m.delta?.sources ?? [] where s.enabled && !s.playlistName.isEmpty && !out.contains(s.playlistName) { out.append(s.playlistName) }
        for p in store.playlists where p.kind == "playlist" && !out.contains(p.name) { out.append(p.name) }
        return out
    }
}

// MARK: - a row

struct DLRow: View {
    @Bindable var m: DLModel
    let it: DLItem
    @State private var hover = false
    @State private var showOthers = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let selected = m.selection.contains(it.id)
        HStack(spacing: 10) {
            DLServiceBadge(service: it.service)
            VStack(alignment: .leading, spacing: 1) {
                Text(it.title.isEmpty ? "—" : it.title).font(Typo.body(12.5)).foregroundStyle(it.groupKind == .ignored ? Tokens.muted : Tokens.text).lineLimit(1)
                Text(sub).font(Typo.body(11)).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            .frame(minWidth: 180, maxWidth: .infinity, alignment: .leading)
            detail.frame(minWidth: 160, maxWidth: .infinity, alignment: .leading)
            Text(dlDuration(it.durationMs)).font(Typo.mono(11)).foregroundStyle(Tokens.faint).frame(width: 38, alignment: .trailing)
            actions.fixedSize().frame(minWidth: 150, alignment: .trailing)
        }
        .padding(.horizontal, Tokens.s4).frame(height: 42)
        .background(selected ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .leading) { if m.cursor == it.id { Rectangle().fill(Tokens.sign).frame(width: 2) } }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture { m.click(it.id, command: NSEvent.modifierFlags.contains(.command), shift: NSEvent.modifierFlags.contains(.shift)) }
        .contextMenu { menu }
        .uiAnchor("dl.row.\(it.id)")
    }

    private var sub: String {
        var p = [it.artist]
        if let a = it.album, !a.isEmpty, a != it.title { p.append(a) }
        let lists = it.sources.compactMap { id in m.delta?.sources.first { $0.id == id } }.map { $0.kind == "playlist" ? $0.name : DLS.listKind($0.kind) }
        if !lists.isEmpty { p.append(lists.joined(separator: ", ")) }
        return p.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    // The middle column: why it's here, in a sentence.
    @ViewBuilder private var detail: some View {
        switch it.groupKind {
        case .have:
            if let mt = it.match {
                VStack(alignment: .leading, spacing: 1) {
                    Text("= \(mt.artist.isEmpty ? "" : mt.artist + " – ")\(mt.title)").font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                    HStack(spacing: 6) {
                        Text(DLS.matched(DLS.why(mt.why, imported: it.imported))).font(Typo.body(11)).foregroundStyle(Tokens.faint).lineLimit(1)
                        if !it.imported && !mt.why.user { Text("\(Int((mt.why.confidence * 100).rounded()))%").font(Typo.mono(10)).foregroundStyle(mt.why.confidence >= 0.9 ? Tokens.green.opacity(0.8) : Color(hex: 0xFFC46B)) }
                    }
                }
            }
        case .syncing:
            if it.stage == "failed" {
                Text(it.stageError ?? DLS.downloadFailed).font(Typo.body(11.5)).foregroundStyle(Tokens.danger).lineLimit(2)
            } else if let j = m.job(it), j.state == "running" {
                HStack(spacing: 8) {
                    DLBar(value: j.progress ?? 0).frame(width: 140)
                    Text("\(Int(((j.progress ?? 0) * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                }
            } else {
                Text(DLS.queued).font(Typo.body(11.5)).foregroundStyle(Tokens.faint)
            }
        case .handed:
            HStack(spacing: 6) {
                ProgressView().controlSize(.small).scaleEffect(0.55).frame(width: 12, height: 12)
                Text(DLS.waitingMusic).font(Typo.body(11.5)).foregroundStyle(Tokens.muted)
            }
        default:
            VStack(alignment: .leading, spacing: 1) {
                if let line = stateLine { Text(line).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1) }
                if let h = it.match ?? it.others.first {
                    HStack(spacing: 6) {
                        Text(DLS.similar("\(h.title) (\(DLS.why(h.why, imported: false)))")).font(Typo.body(11)).foregroundStyle(Tokens.faint).lineLimit(1)
                        let more = it.others.count - (it.match == nil ? 1 : 0)
                        if more > 0 || true {
                            Button { showOthers = true } label: {
                                Text(more > 0 ? DLS.moreSimilar(more) : DLS.sameTrack + "?").font(Typo.body(11)).foregroundStyle(Tokens.cyan).underline()
                            }
                            .buttonStyle(.plain)
                            .popover(isPresented: $showOthers, arrowEdge: .bottom) { DLSimilarPopover(m: m, it: it) { showOthers = false } }
                        }
                    }
                }
            }
        }
    }

    private var stateLine: String? {
        if let c = it.carted, it.groupKind != .unavailable, DLGroup.new.contains(it.groupKind) {
            return c.result == "wishlisted" ? DLS.wishlisted(DLS.serviceName(c.service)) : DLS.inCart(DLS.serviceName(c.service))
        }
        switch it.groupKind {
        case .ready:
            return m.waiting(it) ? DLS.waitingFile : DLS.boughtLine
        case .needsYou:
            if m.waiting(it) { return DLS.waitingFile }
            if it.job == nil { return DLS.pastedLinkLine }
            if let g = it.link?.gate { return DLS.freeVia(g) }
            return DLS.freeOnPage
        case .unavailable:
            if let c = it.carted { return c.result == "wishlisted" ? DLS.wishlisted(DLS.serviceName(c.service)) : DLS.inCart(DLS.serviceName(c.service)) }
            if it.link?.how == "buy" { return DLS.artistLinks(DLS.serviceName(it.link?.store ?? "")) }
            return nil
        case .toBuy: return DLS.inWishlist
        default: return nil
        }
    }

    @ViewBuilder private var actions: some View {
        HStack(spacing: 6) {
            switch it.groupKind {
            case .ready, .needsYou:
                if m.waiting(it) { ProgressView().controlSize(.small).scaleEffect(0.6).frame(width: 14, height: 14) }
                if it.job == nil { FlatButton(DLS.find, compact: true) { m.find(it) }.tip(DLS.findTip) }
                FlatButton(DLS.openPage, icon: "arrow.up.right", compact: true) { m.open(it) }.tip(it.groupKind == .ready ? DLS.openBoughtTip : DLS.openPageTip)
            case .unavailable:
                if let c = it.carted {
                    Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Tokens.green)
                    if let u = c.url.flatMap(URL.init(string:)) { FlatButton(DLS.openCart, kind: .ghost, compact: true) { m.openInBrowser(u) } }
                } else {
                    if it.link?.how == "buy", let u = it.link?.url.flatMap(URL.init(string:)) { FlatButton(DLS.buyPage, kind: .ghost, compact: true) { m.openInBrowser(u) } }
                    FlatButton(DLS.find, icon: "magnifyingglass", compact: true) { m.find(it) }.tip(DLS.findTip)
                }
            case .toBuy:
                FlatButton(DLS.openPage, icon: "arrow.up.right", kind: .ghost, compact: true) { m.openPage(it) }
            case .have:
                if !it.imported, it.match != nil { FlatButton(DLS.different, compact: true) { m.different(it) }.tip(DLS.differentTip).uiAnchor("dl.different.\(it.id)") }
            case .ignored:
                FlatButton(DLS.restore, icon: "arrow.uturn.backward", compact: true) { m.ignore([it.id], false) }.uiAnchor("dl.restore.\(it.id)")
            case .syncing:
                if it.stage == "failed" { FlatButton(DLS.retry, compact: true) { m.fetch([it]) } }
            case .staged, .handed: EmptyView()
            }
            if DLGroup.new.contains(it.groupKind) {
                FlatButton("", icon: "eye.slash", kind: .outline, compact: true) { m.ignore([it.id]) }.tip(DLS.ignoreTip, key: "I")
                    .accessibilityLabel(DLS.ignore).opacity(hover || m.selection.contains(it.id) ? 1 : 0.7).uiAnchor("dl.hide.\(it.id)")
            }
        }
    }

    @ViewBuilder private var menu: some View {
        let sel = m.selection.contains(it.id) ? m.selectedItems : [it]
        if sel.contains(where: { [.ready, .needsYou].contains($0.groupKind) }) { Button(DLS.openPage) { m.fetch(sel) } }
        if it.groupKind == .unavailable || it.job == nil { Button(DLS.find) { m.find(it) } }
        if it.groupKind == .have, it.match != nil, !it.imported { Button(DLS.different) { m.different(it) } }
        if let h = it.match, it.groupKind != .have { Button(DLS.sameTrack + ": \(h.title)") { m.same(it, h) } }
        if sel.contains(where: { DLGroup.new.contains($0.groupKind) }) { Button(DLS.ignore) { m.ignore(sel.filter { DLGroup.new.contains($0.groupKind) }.map(\.id)) } }
        if sel.contains(where: { $0.groupKind == .ignored }) { Button(DLS.restore) { m.ignore(sel.filter { $0.groupKind == .ignored }.map(\.id), false) } }
        Divider()
        Button(DLS.openSourcePage) { m.openPage(it) }.disabled(it.url == nil)
        // [tagui] Rows already in the library: tag those tracks right here.
        let uids = sel.filter { $0.groupKind == .have }.compactMap { $0.match?.trackUid }
        if !uids.isEmpty {
            Divider()
            MenuItemsView(items: TagsUI.shared.menuItems(uids, surface: "downloads"))
        }
    }
}

/// "Similar tracks in your library": each candidate with why, and "Same track" to settle it.
struct DLSimilarPopover: View {
    let m: DLModel
    let it: DLItem
    let close: () -> Void
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let list = ([it.match].compactMap { $0 } + it.others)
        VStack(alignment: .leading, spacing: 0) {
            Text(DLS.similarTitle).labelStyle(9.5).padding(.bottom, 6)
            ForEach(Array(list.enumerated()), id: \.offset) { i, h in
                if i > 0 { Hairline(color: Tokens.lineSoft) }
                HStack(spacing: Tokens.s3) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(h.title).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1)
                        Text("\(h.artist) · \(DLS.why(h.why, imported: false))").font(Typo.body(11)).foregroundStyle(Tokens.muted).lineLimit(1)
                    }
                    Spacer(minLength: Tokens.s3)
                    FlatButton(DLS.sameTrack, compact: true) { m.same(it, h); close() }.tip(DLS.sameTip)
                }
                .padding(.vertical, 6)
            }
        }
        .padding(Tokens.s3).frame(width: 460).background(Tokens.menuBg)
    }
}

// MARK: - cleanup row

/// A downloaded track before hand-off: title / mix name / artist to fix, its cover (drop an image), the playlists
/// it goes to. Edits are saved as typed and written into the NEW file when it is sent.
struct DLCleanupRow: View {
    @Environment(PlaylistStore.self) private var playlists
    @Bindable var m: DLModel
    let it: DLItem
    @State private var hover = false
    @State private var dropping = false
    @State private var newPlaylist = false
    @State private var newName = ""

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let e = m.edit(it.id)
        let selected = m.selection.contains(it.id)
        HStack(alignment: .center, spacing: 10) {
            cover(e)
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    field(DLS.fTitle, e.title ?? "") { v in m.setEdit(it.id) { $0.title = v } }
                    field(DLS.fMix, e.mix ?? "") { v in m.setEdit(it.id) { $0.mix = v.isEmpty ? nil : v } }.frame(width: 200)
                }
                HStack(spacing: 8) {
                    field(DLS.fArtist, e.artist ?? "") { v in m.setEdit(it.id) { $0.artist = v } }.frame(minWidth: 160, maxWidth: 320)
                    chips(e)
                    Spacer(minLength: 0)
                }
            }
            VStack(alignment: .trailing, spacing: 2) {
                Text(fileLine).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                DLServiceBadge(service: it.service, size: 16)
            }
            .frame(width: 96, alignment: .trailing)
            IconButton("trash", size: 10.5, help: DLS.discard) { m.discard([it.id]) }.opacity(hover || selected ? 1 : 0.35)
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, 8)
        .background(selected ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .leading) { if m.cursor == it.id { Rectangle().fill(Tokens.sign).frame(width: 2) } }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture { m.click(it.id, command: NSEvent.modifierFlags.contains(.command), shift: NSEvent.modifierFlags.contains(.shift)) }
        .contextMenu {
            Button(DLS.resetNames) { m.resetEdit([it.id]) }
            Button(DLS.discard) { m.discard([it.id]) }
        }
        .uiAnchor("dl.clean.\(it.id)")
    }

    private var fileLine: String {
        let ext = (it.stagedPath.map { URL(fileURLWithPath: $0).pathExtension } ?? it.format ?? "").uppercased()
        return [ext == "M4A" ? "ALAC" : ext, dlDuration(it.durationMs)].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func cover(_ e: DLEdit) -> some View {
        ZStack {
            Rectangle().fill(Tokens.tint(0.04))
            if let p = e.artPath, let img = DLArt.image(p) {
                Image(nsImage: img).resizable().interpolation(.medium).aspectRatio(contentMode: .fill)
            } else {
                Image(systemName: "photo").font(.system(size: 13)).foregroundStyle(Tokens.faint)
            }
        }
        .frame(width: 44, height: 44).clipped()
        .overlay(Rectangle().strokeBorder(dropping ? Tokens.sign : Tokens.lineSoft, lineWidth: 1))
        .help(DLS.dropArt)
        .onDrop(of: [.fileURL], isTargeted: $dropping) { providers in
            guard let p = providers.first else { return false }
            _ = p.loadObject(ofClass: URL.self) { url, _ in
                guard let url, ["jpg", "jpeg", "png"].contains(url.pathExtension.lowercased()) else { return }
                Task { @MainActor in m.setArt(it.id, from: url) }
            }
            return true
        }
    }

    private func field(_ label: String, _ value: String, _ set: @escaping (String) -> Void) -> some View {
        DLField(label: label, text: Binding(get: { value }, set: set))
    }

    private func chips(_ e: DLEdit) -> some View {
        HStack(spacing: 5) {
            ForEach(e.playlists ?? [], id: \.self) { p in
                Chip(p, color: Tokens.cyan) { m.setEdit(it.id) { $0.playlists = ($0.playlists ?? []).filter { $0 != p } } }
            }
            Menu {
                ForEach(DLPlaylistNames.all(m, playlists).filter { !(e.playlists ?? []).contains($0) }, id: \.self) { n in
                    Button(n) { m.setEdit(it.id) { $0.playlists = ($0.playlists ?? []) + [n] } }
                }
                Divider()
                Button(DLS.newPlaylist) { newName = ""; newPlaylist = true }
            } label: {
                Image(systemName: "plus").font(.system(size: 9, weight: .bold)).foregroundStyle(Tokens.muted).frame(width: 20, height: 20)
                    .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(Tokens.line, style: StrokeStyle(lineWidth: 1, dash: [3, 2])))
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help(DLS.addPlaylist)
            .popover(isPresented: $newPlaylist, arrowEdge: .bottom) {
                TextField("", text: $newName, prompt: Text(DLS.newPlaylistPrompt).foregroundStyle(Tokens.faint))
                    .textFieldStyle(.plain).font(Typo.body(12.5)).frame(width: 200).padding(.horizontal, 6).frame(height: 26).background(Tokens.tint(0.05))
                    .onSubmit {
                        let n = newName.trimmingCharacters(in: .whitespaces)
                        if !n.isEmpty { m.setEdit(it.id) { e in if !(e.playlists ?? []).contains(n) { e.playlists = (e.playlists ?? []) + [n] } } }
                        newPlaylist = false
                    }
                    .padding(Tokens.s3).background(Tokens.menuBg)
            }
        }
    }
}

/// A flat text field with a small label in it when empty and an underline that lights up when focused.
struct DLField: View {
    let label: String
    @Binding var text: String
    @FocusState private var focused: Bool
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        TextField("", text: $text, prompt: Text(label).foregroundStyle(Tokens.faint))
            .textFieldStyle(.plain).font(Typo.body(12.5)).foregroundStyle(Tokens.text)
            .focused($focused)
            .padding(.horizontal, 6).frame(height: 22)
            .background(Tokens.tint(focused ? 0.06 : 0.03))
            .overlay(alignment: .bottom) { Rectangle().fill(focused ? Tokens.sign : Tokens.line).frame(height: 1) }
            .help(label)
    }
}

/// Cover images from the staging folder, decoded once.
@MainActor enum DLArt {
    private static var cache: [String: NSImage] = [:]
    static func image(_ path: String) -> NSImage? {
        if let i = cache[path] { return i }
        guard let i = NSImage(contentsOfFile: path) else { return nil }
        if cache.count > 200 { cache.removeAll() }
        cache[path] = i
        return i
    }
}
