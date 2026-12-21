import SummitKit
import SummitUI
import SwiftUI

/// The sound map: every track a star, placed by how it sounds (Metal, up to 120 Hz), with a side panel for the open
/// track and the current selection (lasso, search, playlist).
struct MapScreen: View {
    @Environment(AppModel.self) private var model
    var body: some View { MapScreenBody(m: MapModel.shared(for: model)) }
}

private struct MapScreenBody: View {
    @Bindable var m: MapModel
    @Environment(LibraryStore.self) private var library
    @Environment(Router.self) private var router
    @Environment(PlayerStore.self) private var player
    @Environment(PlaylistStore.self) private var playlists

    var body: some View {
        GeometryReader { g in
            let narrow = g.size.width < 640
            VStack(spacing: 0) {
                MapToolbar(m: m)
                Hairline()
                if narrow {
                    VStack(spacing: 0) {
                        MapArea(m: m)
                        Hairline()
                        MapPanel(m: m, narrow: true)
                            .frame(height: m.panelHidden ? 36 : max(180, (g.size.height - 41) * 0.42))
                    }
                } else {
                    HStack(spacing: 0) {
                        MapArea(m: m)
                        if !m.panelHidden { PanelSplitter(width: $m.panelWidth, maxWidth: max(300, g.size.width - 320)) } else { Hairline(.vertical) }
                        MapPanel(m: m, narrow: false)
                            .frame(width: m.panelHidden ? 36 : MapLayout.panelWidth(m.panelWidth, area: g.size.width, compact: m.compact))
                    }
                }
            }
            // Small windows (under ~1100 pt): the panel stays a thin strip until there's something to show in it.
            .onChange(of: g.frame(in: .global).maxX < 1100, initial: true) { _, small in m.compact = small }
        }
        .background(Tokens.bg)
        .onAppear { m.prepareAhead() }   // [aksearch] built ahead (hidden): region names off the main thread, then sync in an idle step
        .onScreenHidden { m.engine?.setSuspended(true) }   // [aksearch] kept alive: no Metal frames while hidden
        .onScreenShown {   // [fixedlayout] kept alive: every revisit
            m.engine?.setSuspended(false)
            m.sync()
            m.handleRoute(router.route.param)
            m.updatePlaying()
        }
        .onChange(of: library.revision) { m.sync() }
        .onChange(of: router.route) { if router.screen == .map { m.handleRoute(router.route.param) } }
        .onChange(of: router.searchSubmitToken) { if router.screen == .map { m.runSearch(router.searchQuery) } }
        .onChange(of: player.currentID) { m.updatePlaying() }
        .onChange(of: player.isPlaying) { m.updatePlaying() }
        .onChange(of: playlists.playlists) { m.refreshPlaylistSelection() }
        .onChange(of: TrackGenres.shared.revision) { m.namesChanged() }
    }
}

// MARK: - toolbar

private struct MapToolbar: View {
    @Bindable var m: MapModel
    @Environment(LibraryStore.self) private var library

    var body: some View {
        HStack(spacing: Tokens.s2) {
            if library.spaceList.count > 1 {
                ViewThatFits(in: .horizontal) {
                    spacePicker(label: true)
                    spacePicker(label: false)
                }
                .fixedSize()
            }
            FlatButton(MapStr.threeD, icon: "cube", active: m.threeD, compact: true) { m.toggle3D() }
                .tip(m.has3D ? MapStr.threeDTip : MapStr.no3D)
                .opacity(m.has3D ? 1 : 0.5)
            Hairline(.vertical).frame(height: 16)
            MapMenuButton(title: MapStr.colorBy(m.colorMode), icon: "paintpalette") {
                MapColorMode.allCases.map { mode in .action(MapStr.colorMode(mode), symbol: mode == m.colorMode ? "checkmark" : nil) { m.setColorMode(mode) } }
            }
            .tip(MapStr.colorTip)
            ViewThatFits(in: .horizontal) {
                labelToggles(prefix: true)
                labelToggles(prefix: false)
            }
            .fixedSize()
            .layoutPriority(-1)
            Spacer(minLength: Tokens.s2)
            if m.searching {
                ProgressView().controlSize(.mini).tint(Tokens.sign)
                Text(MapStr.searching).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            FlatButton(MapStr.lassoTool, icon: "lasso", active: m.lassoTool, compact: true) { m.lassoTool.toggle() }
                .tip(MapStr.lassoToolTip, key: "⌃-drag")
            IconButton("arrow.down.right.and.arrow.up.left", size: 12, help: MapStr.wholeMapTip) { m.fitAll() }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 40)
        .background(Tokens.bg)
    }

    /// "Arrange by  SOUND · STYLE · BOTH", each with a tooltip naming the model behind it.
    private func spacePicker(label: Bool) -> some View {
        HStack(spacing: Tokens.s2) {
            if label { Text(MapStr.space).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize() }
            MapSpacePicker(selection: m.space,
                           options: library.spaceList.filter { library.spaces[$0.key] != nil }.map { ($0.key, MapStr.spaceName($0.key, fallback: $0.label)) },
                           onSelect: { m.setSpace($0) })
        }
        .tip(MapStr.spaceTip)
    }

    /// "Labels  ☑ Genres  ☐ Subgenres": checkboxes, so on / off reads at a glance.
    private func labelToggles(prefix: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            if prefix { Text(MapStr.labels).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize() }
            MapCheckToggle(title: MapStr.genres, on: m.showFamilies, help: MapStr.genresTip) { m.showFamilies.toggle() }
            MapCheckToggle(title: MapStr.subgenres, on: m.showSubs, help: MapStr.subgenresTip) { m.showSubs.toggle() }
        }
    }
}

/// The space picker: looks like `Segmented`, but every option has its own tooltip.
private struct MapSpacePicker: View {
    let selection: String
    let options: [(String, String)]
    let onSelect: (String) -> Void
    @Namespace private var ns

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.offset) { k, o in
                let on = o.0 == selection
                Button { withAnimation(Tokens.smooth) { onSelect(o.0) } } label: {
                    Text(o.1)
                        .font(Typo.label(10)).textCase(.uppercase).tracking(1.2)
                        .foregroundStyle(on ? Tokens.hi : Tokens.muted)
                        .lineLimit(1).fixedSize()
                        .padding(.horizontal, 8)
                        .frame(height: 22)
                        .background {
                            if on {
                                Rectangle().fill(Tokens.sign.opacity(0.24))
                                    .overlay(Rectangle().strokeBorder(Tokens.sign, lineWidth: 1))
                                    .matchedGeometryEffect(id: "seg", in: ns)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .tip(MapStr.spaceTip(o.0))
                if k < options.count - 1 && options[k + 1].0 != selection && !on { Hairline(.vertical).frame(height: 12) }
            }
        }
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
    }
}

/// A flat checkbox: ☑ filled accent when on, ☐ outline when off.
private struct MapCheckToggle: View {
    let title: String
    let on: Bool
    let help: String
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: on ? "checkmark.square.fill" : "square")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(on ? Tokens.sign : Tokens.faint)
                Text(title).font(Typo.label(10)).textCase(.uppercase).tracking(1.2)
                    .foregroundStyle(on ? Tokens.hi : (hover ? Tokens.text : Tokens.muted))
                    .lineLimit(1).fixedSize()
            }
            .frame(height: 22)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .tip(help + " (" + MapStr.onOff(on) + ")")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

// MARK: - map area

private struct MapArea: View {
    @Bindable var m: MapModel
    @Environment(LibraryStore.self) private var library

    var body: some View {
        ZStack {
            Tokens.mapBg
            if m.engine == nil {
                EmptyState(MapStr.noMetal, symbol: "exclamationmark.triangle", message: MapStr.noMetalMore)
            } else if library.tracks.isEmpty {
                EmptyState(MapStr.noTracks, symbol: "circle.hexagongrid", message: MapStr.noTracksMore)
            } else if !m.hasLayout {
                EmptyState(MapStr.noLayout, symbol: "circle.hexagongrid", message: MapStr.noLayoutMore)
            } else if let canvas = m.canvas {
                MapCanvasRep(view: canvas)
                MapOverlays(m: m)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
    }
}

private struct MapCanvasRep: NSViewRepresentable {
    let view: MapCanvasView
    func makeNSView(context: Context) -> MapCanvasView { view.removeFromSuperview(); return view }
    func updateNSView(_ v: MapCanvasView, context: Context) {}
}

/// Everything floating over the stars: tooltip, selection line, hint, zoom buttons, frame-time readout.
/// No boxes: text and icons straight on the map (the tooltip is a popover-like surface with a hairline edge).
private struct MapOverlays: View {
    @Bindable var m: MapModel

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .topLeading) {
                Color.clear
                MapTooltip(hover: m.hover, m: m, size: g.size)
                VStack(alignment: .leading, spacing: 0) {
                    if m.selKind != .none {
                        HStack(spacing: 8) {
                            Circle().fill(Color(hex: 0xFFD84D)).frame(width: 6, height: 6).shadow(color: Color(hex: 0xFFD84D), radius: 4)
                            Text(m.selectionLabel).font(Typo.body(12, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                            Text(MapStr.trackCount(m.selection.count)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                            Button { m.clearSelection() } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }
                                .buttonStyle(.plain).foregroundStyle(Tokens.muted).tip(MapStr.clearSelection, key: "esc")
                        }
                        .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s3)
                        .shadow(color: .black, radius: 4)
                    }
                    Spacer()
                    if !m.helpHidden {
                        HStack(alignment: .top, spacing: 8) {
                            Text(MapStr.help).font(Typo.body(11.5)).foregroundStyle(Tokens.muted)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: min(420, max(160, g.size.width - 90)), alignment: .leading)
                            Button { m.helpHidden = true } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }
                                .buttonStyle(.plain).foregroundStyle(Tokens.faint).tip(MapStr.dismiss)
                        }
                        .padding(Tokens.s3).padding(.trailing, 40)
                        .shadow(color: .black, radius: 6)
                    }
                }
                VStack(spacing: 2) {
                    Spacer()
                    IconButton("plus", size: 12, help: MapStr.zoomIn + "  (+)") { m.zoom(0.6) }
                    IconButton("minus", size: 12, help: MapStr.zoomOut + "  (−)") { m.zoom(1 / 0.6) }
                    IconButton("arrow.down.right.and.arrow.up.left", size: 12, help: MapStr.wholeMapTip) { m.fitAll() }
                }
                .padding(Tokens.s2)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                if m.showPerf {
                    Text(m.perfText).font(Typo.mono(10)).foregroundStyle(Tokens.green)
                        .padding(Tokens.s2)
                        .frame(maxWidth: .infinity, alignment: .topTrailing)
                        .allowsHitTesting(false)
                }
            }
        }
    }
}

private struct MapTooltip: View {
    let hover: MapHover
    let m: MapModel
    let size: CGSize
    @Environment(LibraryStore.self) private var library

    var body: some View {
        if let i = hover.index, let t = library.track(at: i) {
            let p = hover.point
            let left = p.x > size.width - 300
            let up = p.y > size.height - 90
            VStack(alignment: .leading, spacing: 2) {
                Text(t.displayTitle).font(Typo.body(12.5, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
                Text([t.artist, t.bpm.map { "\($0) BPM" } ?? "— BPM", t.key ?? "—"].joined(separator: " · "))
                    .font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                if let sp = m.spaceData, i < sp.c.count {
                    HStack(spacing: 5) {
                        Circle().fill(mapColor(m.taxonomy.leafColor(sp.c[i]))).frame(width: 6, height: 6)
                        Text(m.taxonomy.clusterName(sp.c[i])).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                    }
                    .padding(.top, 2)
                }
            }
            .padding(.horizontal, 10).padding(.vertical, 7)
            .frame(maxWidth: 290, alignment: .leading)
            .fixedSize()
            .background(Tokens.menuBg)
            .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
            .alignmentGuide(.leading) { d in left ? d.width + 14 - p.x : -(p.x + 14) }
            .alignmentGuide(.top) { d in up ? d.height + 14 - p.y : -(p.y + 14) }
            .allowsHitTesting(false)
            .transition(.opacity)
        }
    }
}

enum MapLayout {
    /// The side panel's width: the user's (drag the edge), at most 42% of the screen, and at most 320 pt in small windows.
    static func panelWidth(_ user: Double, area: CGFloat, compact: Bool) -> CGFloat {
        let w = min(max(CGFloat(user), 300), max(300, area * 0.42))
        return compact ? min(w, 320) : w
    }
}

func mapColor(_ c: SIMD3<Float>) -> Color { Color(.sRGB, red: Double(c.x), green: Double(c.y), blue: Double(c.z)) }

// MARK: - splitter

private struct PanelSplitter: View {
    @Binding var width: Double
    let maxWidth: CGFloat
    @State private var start: Double?
    @State private var hover = false
    var body: some View {
        Rectangle().fill(hover || start != nil ? Tokens.sign.opacity(0.6) : Tokens.line)
            .frame(width: 1)
            .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                .onHover { h in hover = h; if h { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { g in
                        if start == nil { start = width }
                        width = min(max((start ?? width) - g.translation.width, 300), min(900, Double(maxWidth)))
                    }
                    .onEnded { _ in start = nil })
                .onTapGesture(count: 2) { width = 380 })
    }
}
