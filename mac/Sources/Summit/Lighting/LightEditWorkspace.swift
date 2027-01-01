import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Dedicated Lighting Edit workspace (rekordbox Edit mode equivalent).
/// Separate from Perform mode so batch pattern generation, Show Color Scheme curation,
/// multi-rig configuration, and video authoring have full window space without interrupting a live set.
struct LightEditWorkspace: View {
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            tabBar
            Hairline()
            switch m.editTab {
            case .patterns:
                LightEditPatternsView()
            case .shows:
                LightShowBuilderView()
            case .rigs:
                LightRigPanel()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .videos:
                SVPVideosView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Tokens.bg)
        .uiAnchor("light.editWorkspace")
    }

    private var tabBar: some View {
        HStack(spacing: Tokens.s3) {
            Segmented(
                selection: Binding(get: { m.editTab }, set: { m.editTab = $0 }),
                options: [
                    (.patterns, L("light.edit.patterns", en: "Track Patterns")),
                    (.shows, L("light.edit.shows", en: "Shows")),
                    (.rigs, L("light.edit.rigs", en: "Rigs")),
                    (.videos, L("light.edit.videos", en: "Videos")),
                ],
                compact: true
            )
            .fixedSize()
            .uiAnchor("light.edit.tabs")

            if LiveActivityGate.shared.isActive {
                HStack(spacing: 5) {
                    Image(systemName: "shield.lefthalf.filled").font(.system(size: 10)).foregroundStyle(Tokens.green)
                    Text(L("light.edit.liveGuard", en: "Live set active · fast pattern generation only"))
                        .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                }
                .padding(.horizontal, 8).padding(.vertical, 3)
                .background(Tokens.green.opacity(0.10))
                .overlay(Rectangle().stroke(Tokens.green.opacity(0.35), lineWidth: 1))
            }
            Spacer()
            Button {
                m.mode = .perform
            } label: {
                Label(L("light.edit.backPerform", en: "Back to Perform"), systemImage: "play.circle")
            }
            .buttonStyle(FlatButtonStyle(.outline, compact: true))
            .fixedSize()
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 36)
        .background(Tokens.panel.opacity(0.5))
    }
}

/// Edit › Track Patterns: spacious multi-select table with playlist/search/tag/status filters on the left,
/// live Rig + Show preview and pattern timeline editor on the right.
struct LightEditPatternsView: View {
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @State private var filter: LightShowFilter = .all
    @State private var query = ""
    @State private var tagFilter = TrackFilter()
    private var m: LightModel { LightModel.shared }

    private var activePlaylistKey: String { m.editPlaylistFilter ?? "all" }

    private var playlistTrackIDSet: Set<String>? {
        switch activePlaylistKey {
        case "all": return nil
        case "liked": return Set(library.liked)
        case let k where k.hasPrefix("pl:"):
            guard let id = Int(k.dropFirst(3)), let pl = playlists.playlist(id) else { return nil }
            return Set(pl.ids)
        case let k where k.hasPrefix("rb:"):
            let key = String(k.dropFirst(3))
            guard let pl = playlists.rbPlaylists.first(where: { $0.key == key }) else { return nil }
            return Set(pl.ids)
        default: return nil
        }
    }

    private var playlistLabel: String {
        switch activePlaylistKey {
        case "all": return L("light.edit.allTracks", en: "All Tracks")
        case "liked": return L("light.edit.liked", en: "Liked")
        case let k where k.hasPrefix("pl:"):
            if let id = Int(k.dropFirst(3)), let pl = playlists.playlist(id) { return pl.name }
            return L("light.edit.allTracks", en: "All Tracks")
        case let k where k.hasPrefix("rb:"):
            let key = String(k.dropFirst(3))
            if let pl = playlists.rbPlaylists.first(where: { $0.key == key }) { return pl.name }
            return L("light.edit.allTracks", en: "All Tracks")
        default: return L("light.edit.allTracks", en: "All Tracks")
        }
    }

    private var baseRows: [Track] {
        guard let sorted = LightShowsSort.sorted(library.tracks) else { return [] }
        var list = sorted
        if let allow = playlistTrackIDSet {
            list = list.filter { allow.contains($0.id) }
        }
        if !query.isEmpty {
            let hits = Set(library.filter(query))
            list = list.filter { hits.contains($0.index) }
        }
        if tagFilter.isActive {
            list = app.tags.filter(list, tagFilter)
        }
        return list
    }

    private var counts: [LightShowFilter: Int] {
        let b = baseRows
        let withLights = b.filter { m.shows[$0.id] != nil }.count
        return [.withLights: withLights, .none: max(0, b.count - withLights), .all: b.count]
    }

    private var rows: [Track] {
        let b = baseRows
        switch filter {
        case .withLights: return b.filter { m.shows[$0.id] != nil || m.jobs[$0.id] != nil }
        case .none: return b.filter { m.shows[$0.id] == nil }
        case .all: return b
        }
    }

    private var selectionIDs: [String] {
        guard !m.selectedIDs.isEmpty else { return [] }
        return rows.map(\.id).filter { m.selectedIDs.contains($0) }
    }

    private var missingIDs: [String] {
        rows.map(\.id).filter { m.shows[$0] == nil }
    }

    private var rowsVersion: Int {
        var h = Hasher()
        h.combine(m.selectedID); h.combine(m.selectedIDs); h.combine(m.showsRevision); h.combine(m.shows.count)
        h.combine(PerformModel.shared.trackIDs)
        for (k, j) in m.jobs.sorted(by: { $0.key < $1.key }) { h.combine(k); h.combine(Int(j.progress * 1000)); h.combine(j.label) }
        return h.finalize()
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { geo in
            let leftW = max(420, (geo.size.width * 0.56).rounded())
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    controlsHeader
                    Hairline(color: Tokens.lineSoft)
                    if m.generateBanner != nil {
                        LightJobsBanner {}
                        Hairline(color: Tokens.lineSoft)
                    }
                    LightShowsTable(rows: rows, version: rowsVersion)
                }
                .frame(width: leftW)
                Hairline()
                VStack(spacing: 0) {
                    LightStageArea()
                        .frame(maxHeight: .infinity)
                    Hairline()
                    LightTimeline(compact: true)
                        .frame(height: 196)
                        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                }
                .frame(minWidth: 0, maxWidth: .infinity)
            }
        }
    }

    private var controlsHeader: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: Tokens.s2) {
                Menu {
                    Button { m.editPlaylistFilter = nil } label: {
                        if activePlaylistKey == "all" { Label(L("light.edit.allTracks", en: "All Tracks"), systemImage: "checkmark") }
                        else { Text(L("light.edit.allTracks", en: "All Tracks")) }
                    }
                    Button { m.editPlaylistFilter = "liked" } label: {
                        if activePlaylistKey == "liked" { Label(L("light.edit.liked", en: "Liked"), systemImage: "checkmark") }
                        else { Text(L("light.edit.liked", en: "Liked")) }
                    }
                    let pls = playlists.playlists.filter { $0.kind == "playlist" }
                    if !pls.isEmpty {
                        Divider()
                        ForEach(pls, id: \.id) { pl in
                            let path = (playlists.path(of: pl.folder) + [pl.name]).joined(separator: " › ")
                            Button { m.editPlaylistFilter = "pl:\(pl.id)" } label: {
                                let label = "\(path) (\(pl.ids.count))"
                                if activePlaylistKey == "pl:\(pl.id)" { Label(label, systemImage: "checkmark") }
                                else { Text(label) }
                            }
                        }
                    }
                    if !playlists.rbPlaylists.isEmpty {
                        Divider()
                        ForEach(playlists.rbPlaylists, id: \.key) { pl in
                            Button { m.editPlaylistFilter = "rb:\(pl.key)" } label: {
                                let label = "\(pl.name) (\(pl.ids.count))"
                                if activePlaylistKey == "rb:\(pl.key)" { Label(label, systemImage: "checkmark") }
                                else { Text(label) }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "music.note.list").font(.system(size: 10)).foregroundStyle(Tokens.sign)
                        Text(playlistLabel).font(Typo.small).foregroundStyle(Tokens.hi).lineLimit(1)
                        Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.sign)
                    }
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(Tokens.panel)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                .fixedSize()

                FlatSearchField(L("light.search", en: "Filter tracks"), text: $query)
                TrackFilterButton(filter: $tagFilter, compact: true)
            }

            if tagFilter.isActive {
                TrackFilterChips(filter: $tagFilter)
            }

            HStack(spacing: Tokens.s2) {
                Segmented(selection: $filter, options: LightShowFilter.allCases.map { ($0, $0.title(counts)) }, compact: true)
                    .fixedSize()
                Spacer(minLength: 4)
                if let g = m.generateProgress {
                    ProgressView(value: m.activeGenerateFraction, total: 1).controlSize(.small).tint(Tokens.violet).frame(width: 60)
                    Text("\(g.done)/\(g.total)").font(Typo.mono(10)).foregroundStyle(Tokens.muted).monospacedDigit()
                    IconButton("xmark", size: 10, help: L("light.gen.stop", en: "Stop after this track")) { m.cancelGenerating() }
                } else {
                    let sel = selectionIDs
                    let miss = missingIDs
                    Button {
                        m.generate(sel, params: m.params, preserveTrackVariation: true)
                    } label: {
                        Text(sel.count > 1
                             ? L("light.edit.genSelN", en: "Auto-Generate ({n})", ["n": sel.count])
                             : L("light.edit.genSel", en: "Auto-Generate"))
                    }
                    .buttonStyle(FlatButtonStyle(.primary, compact: true))
                    .disabled(sel.isEmpty)
                    .fixedSize()

                    Button {
                        m.generate(miss, params: m.params, preserveTrackVariation: true)
                    } label: {
                        Text(L("light.edit.genMissing", en: "Generate Missing ({n})", ["n": miss.count]))
                    }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true))
                    .disabled(miss.isEmpty)
                    .fixedSize()

                    Button {
                        m.askGenerate(sel)
                    } label: {
                        Text(L("light.edit.options", en: "Options…"))
                    }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true))
                    .disabled(sel.isEmpty)
                    .fixedSize()
                }
            }
        }
        .padding(.horizontal, Tokens.s3)
        .padding(.vertical, Tokens.s2)
    }
}

/// Edit › Shows: build named Shows as curated subsets of Color Schemes from `LSchemeCatalog`.
struct LightShowBuilderView: View {
    @State private var store = LightingShowStore.shared
    @State private var selectedShowID: String = LightingShowStore.shared.activeShowID
    @State private var nameDraft: String = ""
    @FocusState private var nameFocused: Bool
    private var m: LightModel { LightModel.shared }

    private var currentShow: LightingShow? {
        store.show(id: selectedShowID) ?? store.activeShow
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 0) {
            showListColumn
                .frame(width: 250)
            Hairline()
            schemeGridColumn
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onAppear {
            if store.show(id: selectedShowID) == nil { selectedShowID = store.activeShowID }
            nameDraft = currentShow?.name ?? ""
        }
        .onChange(of: selectedShowID) { _, newID in
            nameDraft = store.show(id: newID)?.name ?? ""
        }
    }

    private var showListColumn: some View {
        VStack(spacing: 0) {
            HStack {
                Text(L("light.showsBuilder.title", en: "Shows")).labelStyle(11, color: Tokens.text)
                Spacer()
                Button {
                    let created = store.createShow(name: "Show \(store.shows.count + 1)")
                    selectedShowID = created.id
                } label: {
                    Label(L("light.showsBuilder.new", en: "New"), systemImage: "plus")
                }
                .buttonStyle(FlatButtonStyle(.primary, compact: true))
                .fixedSize()
            }
            .padding(.horizontal, Tokens.s3)
            .frame(height: 40)
            Hairline(color: Tokens.lineSoft)

            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(store.shows) { sh in
                        let isSel = sh.id == currentShow?.id
                        let isLive = sh.id == store.activeShowID
                        HStack(spacing: Tokens.s2) {
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 5) {
                                    Text(sh.name).font(Typo.body(12.5, isSel ? .semibold : .regular))
                                        .foregroundStyle(isSel ? Tokens.hi : Tokens.text).lineLimit(1)
                                    if isLive {
                                        Text("LIVE").font(Typo.label(8)).foregroundStyle(Tokens.green)
                                            .padding(.horizontal, 4).padding(.vertical, 1)
                                            .overlay(Rectangle().stroke(Tokens.green.opacity(0.6), lineWidth: 1))
                                    }
                                }
                                Text(L("light.showsBuilder.count", en: "{n} color schemes", ["n": sh.schemeIDs.count]))
                                    .font(Typo.small).foregroundStyle(Tokens.faint)
                            }
                            Spacer()
                        }
                        .padding(.horizontal, Tokens.s3).padding(.vertical, 8)
                        .background(isSel ? Tokens.selection : Color.clear)
                        .contentShape(Rectangle())
                        .onTapGesture { selectedShowID = sh.id }
                        Hairline(color: Tokens.lineSoft)
                    }
                }
            }
        }
        .background(Tokens.panel.opacity(0.35))
    }

    private var schemeGridColumn: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let sh = currentShow {
                HStack(spacing: Tokens.s2) {
                    TextField(L("light.showsBuilder.name", en: "Show name"), text: $nameDraft)
                        .textFieldStyle(.plain)
                        .font(Typo.body(14, .semibold))
                        .foregroundStyle(Tokens.hi)
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .background(Tokens.panel)
                        .overlay(Rectangle().stroke(Tokens.line, lineWidth: 1))
                        .frame(maxWidth: 260)
                        .focused($nameFocused)
                        .onSubmit { store.renameShow(sh.id, to: nameDraft) }
                        .onChange(of: nameFocused) { _, focused in
                            if !focused, nameDraft != sh.name { store.renameShow(sh.id, to: nameDraft) }
                        }

                    Spacer()
                    Button {
                        if let copy = store.duplicateShow(sh.id) { selectedShowID = copy.id }
                    } label: {
                        Text(L("light.showsBuilder.dup", en: "Duplicate"))
                    }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true))
                    .fixedSize()

                    Button {
                        store.deleteShow(sh.id)
                        selectedShowID = store.activeShowID
                    } label: {
                        Text(L("light.showsBuilder.del", en: "Delete"))
                    }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true))
                    .disabled(store.shows.count <= 1)
                    .fixedSize()

                    Button {
                        store.selectShow(sh.id)
                        m.mode = .perform
                    } label: {
                        Text(L("light.showsBuilder.useLive", en: "Use Live in Perform"))
                    }
                    .buttonStyle(FlatButtonStyle(.primary, compact: true))
                    .fixedSize()
                }
                .padding(.horizontal, Tokens.s4)
                .frame(height: 48)
                Hairline(color: Tokens.lineSoft)

                HStack(spacing: Tokens.s3) {
                    Text(L("light.showsBuilder.hint", en: "Select which Color Schemes belong to this Show. Track patterns keep their movement and accents; live color always comes from the Show."))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                    Spacer()
                    Toggle(L("light.showsBuilder.autoCycle", en: "Auto-cycle on track change"), isOn: Binding(
                        get: { store.autoCycleEnabled },
                        set: { store.setAutoCycle($0) }
                    ))
                    .toggleStyle(.checkbox)
                    .font(Typo.small)
                }
                .padding(.horizontal, Tokens.s4)
                .padding(.vertical, 8)
                Hairline(color: Tokens.lineSoft)

                if let catalog = LSchemeCatalog.shared, !catalog.schemes.isEmpty {
                    ScrollView {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 250, maximum: 340), spacing: 10)], spacing: 10) {
                            ForEach(catalog.schemes) { scheme in
                                let included = sh.schemeIDs.contains(scheme.id)
                                schemeCard(scheme, included: included, showID: sh.id)
                            }
                        }
                        .padding(Tokens.s4)
                    }
                } else {
                    EmptyState(
                        L("light.showsBuilder.noCatalog", en: "Scheme catalog unavailable"),
                        symbol: "paintpalette",
                        message: L("light.showsBuilder.noCatalogMsg", en: "Turn on lighting once to load the full color scheme library.")
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    private func schemeCard(_ s: LSchemeCatalog.Scheme, included: Bool, showID: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Image(systemName: included ? "checkmark.square.fill" : "square")
                    .font(.system(size: 13))
                    .foregroundStyle(included ? Tokens.sign : Tokens.faint)
                Text(LSchemeCatalog.name(s))
                    .font(Typo.body(12.5, included ? .semibold : .regular))
                    .foregroundStyle(included ? Tokens.hi : Tokens.text)
                    .lineLimit(1)
                Spacer()
                Text(LSchemeCatalog.kind(s.kind))
                    .font(Typo.label(8.5))
                    .foregroundStyle(Tokens.faint)
            }
            LSchemeSwatches(scheme: s, size: 16)
            Text(LSchemeCatalog.summary(s))
                .font(Typo.small)
                .foregroundStyle(Tokens.muted)
                .lineLimit(2)
            HStack {
                Spacer()
                Button {
                    try? m.liveLighting?.setLiveScheme(s.id)
                } label: {
                    Text(L("light.showsBuilder.preview", en: "Preview"))
                }
                .buttonStyle(FlatButtonStyle(.outline, compact: true))
                .disabled(!m.isOn)
                .fixedSize()
            }
        }
        .padding(10)
        .background(included ? Tokens.sign.opacity(0.08) : Tokens.panel.opacity(0.45))
        .overlay(Rectangle().stroke(included ? Tokens.sign.opacity(0.65) : Tokens.line, lineWidth: 1))
        .contentShape(Rectangle())
        .onTapGesture {
            store.toggleScheme(s.id, in: showID)
        }
    }
}
