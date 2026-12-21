// [downloads] The Downloads page: the lists you follow on the left; on the right one list of what's in them that
// isn't in your library, grouped by what to do about it. Sync downloads what's ready, the downloads are cleaned up
// in place, and "Send to Apple Music" takes them the rest of the way. Flat: hairlines, no panels.
import AppKit
import SummitKit
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

struct DLScreen: View {
    @Environment(AppModel.self) private var app
    @State private var m = DLModel.shared
    @FocusState private var listFocus: Bool

    /// Snapshots: `SUMMIT_DL_SHOT=<state>` scripts the page into a state (DLShots.swift).
    static let shot = ProcessInfo.processInfo.environment["SUMMIT_DL_SHOT"]

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            header
            Hairline()
            if m.isMock {
                HStack(spacing: 8) {
                    Image(systemName: "theatermasks").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    Text(DLS.mockBanner).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    Spacer()
                }
                .padding(.horizontal, Tokens.s4).frame(height: 24)
                Hairline(color: Tokens.lineSoft)
            }
            content
        }
        .background(Tokens.bg)
        .onScreenShown {   // [fixedlayout] kept alive: shown / hidden
            if app.snapshot, let s = Self.shot { DLShots.run(s, app: app) } else { m.appear(app) }
        }
        .onScreenHidden { m.disappear() }
        .sheet(isPresented: Binding(get: { m.connectService != nil && !app.snapshot }, set: { if !$0 { m.connectService = nil } })) {
            if let s = m.connectService { DLConnectSheet(m: m, service: s) }
        }
        .overlay {
            // Sheets are separate windows the offscreen snapshot can't capture: draw them over the page instead.
            if app.snapshot, m.showOptions {
                DLOptionsView(m: m).padding(Tokens.s4).frame(width: 520).background(Tokens.menuBg).border(Tokens.line)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing).padding(.top, Tokens.topBarHeight).padding(.trailing, Tokens.s3)
            }
            if app.snapshot {
                if let s = m.connectService { DLConnectSheet(m: m, service: s).frame(width: 620, height: 470).background(Tokens.bg).border(Tokens.line) }
            }
        }
    }

    // MARK: header

    private var header: some View {
        HStack(spacing: Tokens.s3) {
            if m.checking {
                ProgressView().controlSize(.small).tint(Tokens.sign).scaleEffect(0.7).frame(width: 14, height: 14)
                Text(m.checkStep ?? DLS.stepLists).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1)
            } else if m.hasContent {
                Text(statusLine).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s3)
            if m.hasContent {
                NativeSearchField(DLS.searchPrompt, text: $m.search).frame(width: 170)
                FlatButton(DLS.sync, icon: "arrow.triangle.2.circlepath", kind: .primary) { m.sync() }
                    .disabled(m.busy).tip(DLS.syncTip, key: "⌘R").uiAnchor("dl.sync")
                    .screenShortcut("r", modifiers: .command)   // [fixedlayout] not while hidden
            }
            IconButton("folder.badge.gearshape", active: m.showOptions, help: DLS.options) { m.showOptions.toggle() }
                .popover(isPresented: Binding(get: { m.showOptions && !app.snapshot }, set: { m.showOptions = $0 }), arrowEdge: .bottom) {
                    DLOptionsView(m: m).padding(Tokens.s4).frame(width: 520).background(Tokens.menuBg)
                }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: Tokens.topBarHeight)
    }

    private var statusLine: String {
        guard let d = m.delta, let at = m.lastCheckedAt else { return m.anyFollowed ? DLS.neverChecked : "" }
        let f = RelativeDateTimeFormatter()
        f.locale = Locale(identifier: "en_US")
        f.unitsStyle = .full
        let ago = Date().timeIntervalSince(at) < 60 ? "just now" : f.localizedString(for: at, relativeTo: Date())
        let n = NumberFormatter.localizedString(from: NSNumber(value: d.libraryTracks), number: .decimal)
        return DLS.checkedAgo(ago) + " · " + DLS.libraryN(Int(d.libraryTracks)).replacingOccurrences(of: "\(d.libraryTracks)", with: n)
    }

    // MARK: content

    @ViewBuilder private var content: some View {
        if m.unavailable && m.attached {
            EmptyState(DLS.noServiceTitle, symbol: "arrow.down.circle.dotted", message: DLS.noServiceMsg)
        } else if !m.loaded {
            LoadingView(text: L("loading") + "…")
        } else if !m.hasContent {
            DLWelcome(m: m)
        } else {
            HStack(spacing: 0) {
                DLSourcesColumn(m: m).frame(width: 272).uiAnchor("dl.sources")
                Hairline(.vertical)
                VStack(spacing: 0) {
                    DLPipelineStrip(m: m)
                    main
                }
            }
        }
    }

    @ViewBuilder private var main: some View {
        if !m.anyFollowed && (m.delta?.items.isEmpty ?? true) {
            EmptyState(DLS.pickTitle, symbol: "checklist", message: DLS.pickMsg)
        } else if m.delta == nil || (m.lastCheckedAt == nil && m.delta?.items.isEmpty == true) {
            if m.checking { LoadingView(text: m.checkStep ?? DLS.stepLists) } else {
                EmptyState(DLS.neverChecked, symbol: "arrow.triangle.2.circlepath", message: DLS.syncTip, actionTitle: DLS.sync) { m.sync() }
            }
        } else if m.visibleGroups.isEmpty {
            if !m.search.isEmpty || m.filterSource != nil { EmptyState(DLS.nothingMatches, symbol: "line.3.horizontal.decrease") }
            else { EmptyState(DLS.allHaveTitle, symbol: "checkmark.circle", message: DLS.allHaveMsg) }
        } else {
            DLList(m: m)
                .onDrop(of: [.fileURL], isTargeted: nil) { providers in
                    for p in providers {
                        _ = p.loadObject(ofClass: URL.self) { url, _ in
                            if let url { Task { @MainActor in m.dropped([url]) } }
                        }
                    }
                    return true
                }
        }
    }
}

// MARK: - welcome (nothing connected)

/// The teaching empty state: what each service gives you, a Connect button each, and what happens next.
struct DLWelcome: View {
    let m: DLModel
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: Tokens.s6) {
            Image(systemName: "arrow.down.circle").font(.system(size: 28, weight: .light)).foregroundStyle(Tokens.sign).shadow(color: Tokens.sign.opacity(0.6), radius: 10)
            Text(DLS.emptyTitle).font(Typo.label(13)).textCase(.uppercase).tracking(1.6).foregroundStyle(Tokens.tube).multilineTextAlignment(.center)
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(["soundcloud", "bandcamp", "beatport"].enumerated()), id: \.offset) { i, s in
                    if i > 0 { Hairline(color: Tokens.lineSoft) }
                    row(s)
                }
            }
            .frame(width: 620)
            DLPasteLink(m: m).frame(width: 620)
            Text(DLS.emptyHow).font(Typo.body(12)).foregroundStyle(Tokens.faint).multilineTextAlignment(.center).frame(maxWidth: 560).fixedSize(horizontal: false, vertical: true)
        }
        .padding(Tokens.s8)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder func row(_ s: String) -> some View {
        let a = m.accounts.first { $0.service == s }
        HStack(spacing: Tokens.s3) {
            DLServiceBadge(service: s, size: 26)
            VStack(alignment: .leading, spacing: 2) {
                Text(DLS.serviceName(s)).font(Typo.body(13, .medium)).foregroundStyle(Tokens.text)
                Text(a?.hint ?? (s == "soundcloud" ? DLS.emptySC : s == "bandcamp" ? DLS.emptyBC : DLS.emptyBP))
                    .font(Typo.body(12)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: Tokens.s3)
            if a?.signIn == "none" || (a == nil && s == "beatport") {
                Text(DLS.searchOnly).font(Typo.small).foregroundStyle(Tokens.faint)
            } else {
                FlatButton(a?.state == "expired" ? DLS.signInAgain : a?.state == "needs_setup" ? DLS.setUp : DLS.connect, kind: s == "bandcamp" ? .primary : .outline) { m.connect(s) }
                    .uiAnchor("dl.connect.\(s)")
            }
        }
        .padding(.vertical, Tokens.s3)
    }
}

/// "Paste a SoundCloud track link": adds the track and opens its page; the file saved from there is picked up.
struct DLPasteLink: View {
    let m: DLModel
    @State private var text = ""
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 6) {
            Image(systemName: "link").font(.system(size: 10.5)).foregroundStyle(Tokens.faint)
            TextField("", text: $text, prompt: Text(DLS.pastePrompt).foregroundStyle(Tokens.faint))
                .textFieldStyle(.plain).font(Typo.body(12)).foregroundStyle(Tokens.text)
                .onSubmit { go() }
            if !text.isEmpty { FlatButton(DLS.openPage, compact: true) { go() } }
        }
        .padding(.horizontal, 6).frame(height: 26)
        .background(Tokens.tint(0.03))
        .overlay(alignment: .bottom) { Rectangle().fill(Tokens.line).frame(height: 1) }
        .help(DLS.pasteTip)
        .uiAnchor("dl.paste")
    }
    private func go() {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        m.pasteLink(t)
        text = ""
    }
}

/// A small flat square with the service's initials (no remote artwork is fetched for rows).
struct DLServiceBadge: View {
    let service: String
    var size: CGFloat = 18
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Text(DLS.serviceTag(service)).font(Typo.label(size * 0.42)).tracking(0.4)
            .foregroundStyle(color)
            .frame(width: size, height: size)
            .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(color.opacity(0.5), lineWidth: 1))
    }
    var color: Color {
        switch service { case "soundcloud": return Color(hex: 0xFF9A5C); case "bandcamp": return Tokens.cyan; case "beatport": return Tokens.green; default: return Tokens.muted }
    }
}

// MARK: - sources column

struct DLSourcesColumn: View {
    @Environment(AppModel.self) private var app
    @Bindable var m: DLModel

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    allRow
                    ForEach(["soundcloud", "bandcamp", "beatport"], id: \.self) { s in
                        Hairline(color: Tokens.lineSoft).padding(.vertical, 6)
                        service(s)
                    }
                }
                .padding(.vertical, Tokens.s2)
            }
            Spacer(minLength: 0)
            Hairline()
            footer
        }
        .background(Tokens.panel.opacity(0.5))
    }

    private var allRow: some View {
        let on = m.filterSource == nil
        let n = DLGroup.new.reduce(0) { $0 + (m.delta?.counts[$1.rawValue] ?? 0) }
        return Button { m.filterSource = nil } label: {
            HStack(spacing: 8) {
                Image(systemName: "tray.full").font(.system(size: 11)).frame(width: 16)
                Text(DLS.allLists).font(Typo.body(12.5, on ? .medium : .regular))
                Spacer()
                if n > 0 { Text(DLS.newN(n)).font(Typo.mono(10.5)).foregroundStyle(Tokens.tube) }
            }
            .foregroundStyle(on ? Tokens.hi : Tokens.text)
            .padding(.horizontal, Tokens.s3).frame(height: 28)
            .background(on ? Tokens.sign.opacity(0.14) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder private func service(_ s: String) -> some View {
        let a = m.accounts.first { $0.service == s }
        let lists = m.collections.filter { $0.service == s }
        HStack(spacing: 8) {
            DLServiceBadge(service: s)
            VStack(alignment: .leading, spacing: 1) {
                Text(DLS.serviceName(s)).labelStyle(10.5, color: Tokens.tube, tracking: 1.6)
                Text(sub(a)).font(Typo.body(10.5)).foregroundStyle(a?.state == "expired" ? Tokens.danger : Tokens.faint).lineLimit(1)
            }
            Spacer(minLength: 4)
            if let a, a.signIn != "none" {
                if a.connected {
                    Menu {
                        Button(DLS.signOut) { m.signOut(s) }
                    } label: { Image(systemName: "ellipsis").font(.system(size: 11)).foregroundStyle(Tokens.muted).frame(width: 22, height: 22).contentShape(Rectangle()) }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                } else {
                    FlatButton(a.state == "expired" ? DLS.signInAgain : a.state == "needs_setup" ? DLS.setUp : DLS.connect, compact: true) { m.connect(s) }
                }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.bottom, 4)
        if let a, !a.connected, a.signIn != "none" {
            Text(a.state == "needs_setup" && s == "soundcloud" ? DLS.scNeedsSetup : (a.hint ?? "")).font(Typo.body(10.5)).foregroundStyle(Tokens.muted)
                .fixedSize(horizontal: false, vertical: true).padding(.horizontal, Tokens.s3).padding(.bottom, 4)
        }
        ForEach(lists) { c in DLListRow(m: m, c: c) }
        if s == "soundcloud" {
            if let src = m.delta?.sources.first(where: { $0.extId == DLModel.linksSource }), src.total > 0 {
                let on = m.filterSource == src.id
                Button { m.filterSource = on ? nil : src.id } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "link").font(.system(size: 10.5)).foregroundStyle(Tokens.faint).frame(width: 18)
                        Text(DLS.pastedLinks).font(Typo.body(12.5, on ? .medium : .regular)).foregroundStyle(on ? Tokens.hi : Tokens.text)
                        Spacer(minLength: 2)
                        if src.newCount > 0 { Text(DLS.newN(src.newCount)).font(Typo.mono(10.5)).foregroundStyle(Tokens.tube) }
                        Text("\(src.total)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                    }
                    .padding(.horizontal, Tokens.s3).frame(height: 26).background(on ? Tokens.sign.opacity(0.14) : .clear).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            DLPasteLink(m: m).padding(.horizontal, Tokens.s3).padding(.top, 4)
        }
    }

    private func sub(_ a: DLAccount?) -> String {
        guard let a else { return DLS.notConnected }
        if a.signIn == "none" { return DLS.searchOnly }
        if a.connected { return DLS.connectedAs(a.username ?? "") }
        return a.state == "expired" ? DLS.signInAgain : DLS.notConnected
    }

    /// "And rekordbox?": one line in the footer; the answer is a short popover (Esc or a click outside closes it).
    private var footer: some View {
        HStack(spacing: 0) {
            Button { m.rekordboxHelp.toggle() } label: {
                HStack(spacing: 5) {
                    Image(systemName: "questionmark.circle").font(.system(size: 10.5))
                    Text(DLS.rbQuestion).font(Typo.body(11.5))
                }
                .foregroundStyle(m.rekordboxHelp ? Tokens.hi : Tokens.muted).contentShape(Rectangle())
            }
            .buttonStyle(.plain).tip(DLS.rbTitle).uiAnchor("dl.rb")
            .popover(isPresented: Binding(get: { m.rekordboxHelp && !app.snapshot }, set: { m.rekordboxHelp = $0 }), arrowEdge: .top) {
                DLRekordboxHelp().padding(Tokens.s3).frame(width: 360).background(Tokens.menuBg)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 32)
        .uiAnchor("dl.rbfooter")
    }
}

/// How new tracks reach rekordbox, in one paragraph, plus the export button.
struct DLRekordboxHelp: View {
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 8) {
            Text(DLS.rbTitle).labelStyle(9.5, color: Tokens.tube)
            Text(DLS.rbBody).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            ExpOpenButton()
        }
    }
}

/// One list: a tick to follow it, its name (click = show only this list), how many are new.
struct DLListRow: View {
    @Bindable var m: DLModel
    let c: DLCollection
    @State private var hover = false
    @State private var editPlaylist = false
    @State private var playlistName = ""

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let src = m.source(for: c)
        let on = src != nil && m.filterSource == src?.id
        HStack(spacing: 7) {
            Button { m.follow(c, !c.selected) } label: {
                Image(systemName: c.selected ? "checkmark.square.fill" : "square").font(.system(size: 12.5))
                    .foregroundStyle(c.selected ? Tokens.sign : Tokens.faint).frame(width: 18, height: 26).contentShape(Rectangle())
            }
            .buttonStyle(.plain).tip(DLS.followTip)
            Button { if let src, c.selected { m.filterSource = on ? nil : src.id } else if !c.selected { m.follow(c, true) } } label: {
                HStack(spacing: 6) {
                    Text(title).font(Typo.body(12.5, on ? .medium : .regular)).foregroundStyle(c.selected ? (on ? Tokens.hi : Tokens.text) : Tokens.muted).lineLimit(1)
                    Spacer(minLength: 2)
                    if let e = src?.lastError, c.selected {
                        Image(systemName: "exclamationmark.triangle").font(.system(size: 10)).foregroundStyle(Tokens.danger).help(e)
                    }
                    if let src, c.selected, src.lastCheckedAt != nil {
                        if src.newCount > 0 { Text(DLS.newN(src.newCount)).font(Typo.mono(10.5)).foregroundStyle(Tokens.tube) }
                        Text("\(src.total)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                    } else if let n = c.trackCount {
                        Text("\(n)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .padding(.leading, Tokens.s3).padding(.trailing, Tokens.s3).frame(height: 26)
        .background(on ? Tokens.sign.opacity(0.14) : hover ? Tokens.hover : .clear)
        .onHover { hover = $0 }
        .help(src.map { $0.playlistName.isEmpty ? "" : DLS.goesTo($0.playlistName) } ?? "")
        .contextMenu {
            if let src {
                Button(DLS.playlistFor + "…") { playlistName = src.playlistName; editPlaylist = true }
                if !src.playlistName.isEmpty { Button(DLS.noPlaylist) { m.setPlaylistName(src, "") } }
            }
            if let u = c.url.flatMap(URL.init(string:)) { Button(DLS.openSourcePage) { m.openInBrowser(u) } }
        }
        .popover(isPresented: $editPlaylist, arrowEdge: .trailing) {
            VStack(alignment: .leading, spacing: 8) {
                Text(DLS.playlistFor).labelStyle(9.5)
                TextField("", text: $playlistName).textFieldStyle(.plain).font(Typo.body(12.5)).frame(width: 220)
                    .padding(.horizontal, 6).frame(height: 26).background(Tokens.tint(0.05))
                    .onSubmit { if let src { m.setPlaylistName(src, playlistName) }; editPlaylist = false }
            }
            .padding(Tokens.s3).background(Tokens.menuBg)
        }
    }

    private var title: String { c.kind == "playlist" ? c.title : DLS.listKind(c.kind) }
}

// MARK: - pipeline strip

/// One line that says where the sync is: downloading → ready to clean up → Music importing → "12 added · analysing
/// 4/12". Hidden when nothing is going on.
struct DLPipelineStrip: View {
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router
    let m: DLModel

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let rows = lines
        if !rows.isEmpty {
            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { i, r in
                    if i > 0 { Hairline(color: Tokens.lineSoft) }
                    r.padding(.horizontal, Tokens.s4).frame(minHeight: 34)
                }
                Hairline()
            }
            .background(Tokens.sign.opacity(0.05))
            .uiAnchor("dl.strip")
        }
    }

    private var lines: [AnyView] {
        var out: [AnyView] = []
        let dl = m.downloading
        if !dl.isEmpty {
            let jobs = Set(dl.compactMap(\.job))
            let total = jobs.count + m.stagedJobsThisRun
            let frac = jobs.compactMap { m.jobs[$0]?.progress }.reduce(0, +)
            out.append(AnyView(HStack(spacing: Tokens.s3) {
                Image(systemName: "arrow.down.circle").foregroundStyle(Tokens.sign).font(.system(size: 12))
                Text(DLS.downloadingN(min(total, m.stagedJobsThisRun + 1), max(total, 1))).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                DLBar(value: (Double(m.stagedJobsThisRun) + frac) / Double(max(total, 1))).frame(width: 180)
                Spacer()
                FlatButton(DLS.stop, kind: .ghost, compact: true) { m.cancelDownloads() }
            }))
        }
        let waiting = Set((m.delta?.items ?? []).filter { m.waiting($0) }.map { $0.job ?? "\($0.id)" }).count
        if waiting > 0 {
            out.append(AnyView(HStack(spacing: Tokens.s3) {
                ProgressView().controlSize(.small).tint(Tokens.sign).scaleEffect(0.65).frame(width: 14, height: 14)
                Text(DLS.waitingN(waiting)).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                Text(DLS.waitingHow).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1)
                Spacer()
            }))
        }
        let staged = m.stagedItems
        if !staged.isEmpty {
            let sel = staged.filter { m.selection.contains($0.id) }
            out.append(AnyView(HStack(spacing: Tokens.s3) {
                Image(systemName: "checkmark.circle").foregroundStyle(Tokens.green).font(.system(size: 12))
                Text(DLS.stagedN(staged.count)).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                if let p = m.handoffProblem { Text(p).font(Typo.body(11.5)).foregroundStyle(Tokens.danger).lineLimit(2) }
                Spacer()
                if !sel.isEmpty && sel.count < staged.count {
                    FlatButton(DLS.sendSelected(sel.count), compact: true) { m.send(sel.map(\.id)) }.disabled(m.sending || m.handoffProblem != nil)
                }
                FlatButton(DLS.sendN(staged.count), icon: "music.note", kind: .primary, compact: true) { m.send() }
                    .disabled(m.sending || m.handoffProblem != nil).tip(DLS.sendTip, key: "⌘↩").uiAnchor("dl.send")
                    .screenShortcut(.return, modifiers: .command)   // [fixedlayout] not while hidden
            }))
        }
        if let b = m.showBatch {
            out.append(AnyView(batchLine(b)))
        }
        for p in m.problems {
            out.append(AnyView(HStack(spacing: Tokens.s3) {
                Image(systemName: "exclamationmark.triangle").foregroundStyle(Tokens.danger).font(.system(size: 11))
                Text(p).font(Typo.body(12)).foregroundStyle(Tokens.text).lineLimit(2).textSelection(.enabled)
                Spacer()
                if p == m.problems.last { IconButton("xmark", size: 9, help: DLS.dismiss) { m.clearProblems() } }
            }))
        }
        return out
    }

    @ViewBuilder private func batchLine(_ b: DLBatch) -> some View {
        HStack(spacing: Tokens.s3) {
            if b.waiting > 0 {
                ProgressView().controlSize(.small).tint(Tokens.sign).scaleEffect(0.65).frame(width: 14, height: 14)
                Text(DLS.importing(b.imported, b.total)).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                if !m.musicRunning && b.inFolder > 0 {
                    Text(DLS.musicClosed).font(Typo.body(12)).foregroundStyle(Tokens.muted)
                    FlatButton(DLS.openMusic, compact: true) { m.openMusic() }
                }
            } else {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(Tokens.green).font(.system(size: 12))
            }
            if b.imported > 0 {
                let done = b.analysed >= b.imported
                Text(DLS.added(b.imported) + " · " + (done ? DLS.analysed : DLS.analysing(b.analysed, b.imported)))
                    .font(Typo.body(12.5, b.waiting > 0 ? .regular : .medium)).foregroundStyle(b.waiting > 0 ? Tokens.muted : Tokens.text)
                if !b.playlists.isEmpty {
                    Text(DLS.inPlaylists(b.playlists.joined(separator: ", "))).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1)
                }
            }
            if b.failed > 0 { Text(DLS.notAdded(b.failed)).font(Typo.body(12)).foregroundStyle(Tokens.danger) }
            Spacer(minLength: Tokens.s2)
            if b.imported > 0 {
                FlatButton(DLS.showInLibrary, kind: .ghost, compact: true) { router.go(.playlists) }
                FlatButton(DLS.rbQuestion, kind: .ghost, compact: true) { m.rekordboxHelp = true }
            }
            if b.waiting == 0 { IconButton("xmark", size: 9, help: DLS.dismiss) { m.dismissBatch() } }
        }
    }
}

extension DLModel {
    /// Jobs of the current run that already finished downloading (for "Downloading 3 of 5").
    var stagedJobsThisRun: Int { Set(stagedItems.compactMap(\.job)).count }
}

struct DLBar: View {
    var value: Double
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Rectangle().fill(Tokens.tint(0.08))
                Rectangle().fill(Tokens.sign).frame(width: g.size.width * min(max(value, 0), 1))
            }
        }
        .frame(height: 3)
    }
}

// MARK: - options

/// Folders and options: the gear popover on the page, and Settings › Downloads.
struct DLOptionsView: View {
    @Bindable var m: DLModel
    @State private var musicPlaylists = DLEnv.musicPlaylists
    @State private var watchDownloads = DLEnv.watchDownloads

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(DLS.optTitle)
            if m.scratch { SyncNote(text: DLS.scratchNote, kind: .warn) }
            SyncOption(DLS.optHandoff, subtitle: DLS.optHandoffHelp) {
                VStack(alignment: .trailing, spacing: 4) {
                    HStack(spacing: 6) {
                        FlatButton(DLS.choose, compact: true) { choose() }.disabled(m.scratch)
                        if m.handoffIsCustom { FlatButton(DLS.reset, kind: .ghost, compact: true) { m.setHandoff(nil) } }
                    }
                }
            }
            path(m.handoffDir, problem: m.handoffProblem)
            Hairline(color: Tokens.lineSoft)
            SyncOption(DLS.optMusicPlaylists, subtitle: DLS.optMusicPlaylistsHelp) {
                Segmented(selection: Binding(get: { musicPlaylists }, set: { musicPlaylists = $0; DLEnv.musicPlaylists = $0 }),
                          options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
            }
            Hairline(color: Tokens.lineSoft)
            SyncOption(DLS.optWatchDownloads, subtitle: DLS.optWatchDownloadsHelp) {
                Segmented(selection: Binding(get: { watchDownloads }, set: { watchDownloads = $0; DLEnv.watchDownloads = $0; m.foldersChanged() }),
                          options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
            }
            Hairline(color: Tokens.lineSoft)
            SyncOption(DLS.optStaging) {
                FlatButton(DLS.reveal, kind: .ghost, compact: true) { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: m.stagingDir) }.disabled(m.stagingDir.isEmpty)
            }
            path(m.stagingDir, problem: nil)
        }
        .task { if !m.attached { m.resolveHandoff() } }
    }

    private func path(_ p: String, problem: String?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(p.replacingOccurrences(of: FileManager.default.homeDirectoryForCurrentUser.path, with: "~")).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                .lineLimit(2).truncationMode(.middle).textSelection(.enabled)
            if let problem { Text(problem).font(Typo.body(11.5)).foregroundStyle(Tokens.danger).fixedSize(horizontal: false, vertical: true) }
        }
    }

    private func choose() {
        let p = NSOpenPanel()
        p.canChooseFiles = false; p.canChooseDirectories = true; p.allowsMultipleSelection = false
        p.directoryURL = URL(fileURLWithPath: m.handoffDir)
        if p.runModal() == .OK, let u = p.url { m.setHandoff(u.path) }
    }
}

extension DLModel {
    /// The "also watch ~/Downloads" switch changed: tell the service layer.
    func foldersChanged() {
        Task {
            guard let service, !scratch else { return }
            let also = DLEnv.watchDownloads ? [FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads").path] : []
            _ = try? await service.setFolders(staging: nil, inbox: nil, alsoWatch: also)
        }
    }
}

/// Settings › Downloads.
struct DLSettingsSection: View {
    @Environment(AppModel.self) private var app
    @State private var m = DLModel.shared
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        DLOptionsView(m: m).task { await m.attach(app) }
    }
}
