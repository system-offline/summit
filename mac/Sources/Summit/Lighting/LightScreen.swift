import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Lighting: master switch, output, live controls and status on top; the 3D stage with the selected track's show
/// timeline ("why" view) on the left; the Shows panel (every track's show state, import, generate) on the right.
struct LightScreen: View {
    @Environment(AppModel.self) private var app
    @AppStorage("light.side") private var side = "tracks"
    /// Right panel width (drag its left edge; double-click resets). 0 = the default for the window's width.
    @AppStorage("light.panelWidth") private var panelWidth = 0.0
    @AppStorage("light.view") private var lightView = "stage"   // [video] stage | videos
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }

    /// [aklight] The SwiftUI composition (UI QA probes, snapshots, a screen in its own window). The main window's
    /// Lighting is `LightScreenView`: the same regions in their own hosting views, laid out by AppKit frames.
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { geo in
            let narrow = geo.size.width < 1000
            let short = geo.size.height < 640
            VStack(spacing: 0) {
                LightControlBar(narrow: narrow, width: geo.size.width)
                Hairline()
                if (SVPQueue.shared.snapshotView ?? lightView) == "videos" { SVPVideosView() } else {   // [video] Lighting › Videos
                if m.lastError != nil {
                    LightErrorLine()
                    Hairline()
                }
                LightDeckRow(compact: short)
                    .frame(height: LightScreenLayout.deckRowHeight(decks: perf.deckCount, short: short))
                Hairline()
                HStack(spacing: 0) {
                    VStack(spacing: 0) {
                        LightStageArea()
                            .frame(maxHeight: .infinity)
                        Hairline()
                        LightTimeline(compact: short)
                            .frame(height: LightScreenLayout.timelineHeight(short: short))
                            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)   // [lightfit] never centred over the sidebar (not clipped: snapshot inspectors draw above it)
                            .uiAnchor("light.timeline")   // [lightfit] layout tests
                        Hairline()
                        LightStatusLine(narrow: narrow)
                            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading).clipped()   // [lightfit]
                            .uiAnchor("light.status")   // [lightfit] layout tests
                    }
                    .frame(minWidth: 0, maxWidth: .infinity)
                    .uiAnchor("light.stageColumn")   // [uifix] layout tests
                    LightPanelDivider(width: $panelWidth, shown: Self.panelShown(panelWidth, geo.size.width), maxWidth: Self.panelMax(geo.size.width))
                    LightSidePanel(narrow: narrow)
                        .frame(width: Self.panelShown(panelWidth, geo.size.width))
                        .uiAnchor("light.panel")   // [uifix] layout tests
                }
                }   // [video]
            }
        }
        // Perform's waveforms and times on this screen are drawn from the display link this view hosts.
        .background(LightDisplayLinkHost().frame(width: 1, height: 1), alignment: .topLeading)
        .background(Tokens.bg)
        .overlay { LightScreenOverlays() }
        .modifier(LightScreenLogic())
    }

    /// [uifix] The widest the right panel may be: 60 % of the screen, and never so wide that the stage column gets
    /// less than `stageMin`. (It used to allow 60 % whatever the stage needed: past that point the row overflowed the
    /// window, the whole screen re-centred, and the deck strip above slid right as you dragged the divider.)
    static let stageMin: Double = 520
    /// [rig] Room for the four tabs and their margins.
    static let panelMin: Double = 300
    static func panelMax(_ width: Double) -> Double { max(LightScreen.panelMin, min(width * 0.6, width - stageMin - 1)) }
    /// [fixlight] The panel's default: 420, or 300 in a narrow window. Double-click on the divider goes back to it
    /// (stored as 0), so "reset" always shows the default and a chosen 420 stays 420 (QA lighting.md 18).
    static func panelDefault(_ width: Double) -> Double { width < 1000 ? 300 : 420 }
    static func panelShown(_ stored: Double, _ width: Double) -> Double {
        min(max(stored > 0 ? stored : panelDefault(width), LightScreen.panelMin), panelMax(width))
    }
}

/// [aklight] Fixed sizes of the Lighting screen's regions (shared by the SwiftUI composition and `LightScreenView`).
enum LightScreenLayout {
    static func deckRowHeight(decks: Int, short: Bool) -> CGFloat { decks > 2 ? 176 : (short ? 86 : 100) }   // [fixlight] short windows: room for whole decks (QA 1: C/D controls were cut off)
    static func timelineHeight(short: Bool) -> CGFloat { short ? 118 : 176 }
    static let statusHeight: CGFloat = 28
    static let tabsHeight: CGFloat = 34
    /// The control bar: the 40 pt top row, and (not on Videos) a hairline and one 36 pt row, or two rows (36 + 32)
    /// below full-screen sizes.
    static func controlBarHeight(width: CGFloat, videos: Bool) -> CGFloat {
        if videos { return 40 }
        return 40 + 1 + (LightControlBar.fit(rowWidth: width - 2 * Tokens.s4) != nil ? 36 : 68)
    }
}

/// The last output error, above the decks.
struct LightErrorLine: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s2) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(Tokens.danger)
            Text(m.lastError ?? "").font(Typo.small).foregroundStyle(Tokens.text).lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, 6)
    }
}

/// The right panel: Tracks / Light shows / Pixel bars tabs (and the jobs badge) over the chosen tab.
struct LightSidePanel: View {
    var narrow: Bool
    @AppStorage("light.side") private var side = "tracks"
    private var m: LightModel { LightModel.shared }

    /// Tracks / Light shows / Pixel bars.
    private var sideTabs: some View {
        Segmented(selection: Binding(get: { m.snapshotSide ?? side }, set: { m.snapshotSide = nil; side = $0 }), options: [("tracks", L("light.side.tracks", en: "Tracks")),
                                              ("shows", L("light.side.shows", en: "Shows")),
                                              ("pixels", L("light.side.pixels", en: "Pixel bars")),
                                              ("rig", L("light.side.rig", en: "Rig"))],   // [pixels]
                  compact: true)
            .fixedSize()
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            // The badge only when it fits beside the tabs: the row never asks the panel for more width.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 0) {
                    sideTabs
                    Spacer(minLength: Tokens.s2)
                    LightJobsBadge { m.snapshotSide = nil; side = "shows" }   // generation / listening progress on every tab
                }
                sideTabs
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Tokens.s3).frame(height: LightScreenLayout.tabsHeight)
            Hairline(color: Tokens.lineSoft)
            if (m.snapshotSide ?? side) == "shows" { LightShowsPanel(narrow: narrow) }
            else if (m.snapshotSide ?? side) == "pixels" { LightPixelPanel() }   // [pixels]
            else if (m.snapshotSide ?? side) == "rig" { LightRigPanel() }   // [rig]
            else { LightBrowser() }
        }
    }
}

/// The colour set editor in place over the screen, and (snapshots) the Generate sheet drawn in place.
struct LightScreenOverlays: View {
    private var m: LightModel { LightModel.shared }
    /// [aklight] Whether anything is shown (`LightScreenView` hides the overlay's hosting view otherwise).
    @MainActor static var shown: Bool { LColorSets.shared.editorOpen || (LightModel.isSnapshot && LightModel.shared.sheetIDs != nil) }
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ZStack {
            // [colorsets] the colour set editor: in place over the screen; Esc or a click outside closes it
            if LColorSets.shared.editorOpen {
                ZStack {
                    Color.black.opacity(0.5).contentShape(Rectangle()).onTapGesture { LColorSets.shared.editorOpen = false }
                    LColorSetEditor()
                }
            }
            // Snapshots can't capture sheet windows: draw the sheet in place.
            if LightModel.isSnapshot, let ids = m.sheetIDs {
                ZStack { Color.black.opacity(0.5); LightGenerateSheet(ids: ids).overlay(Rectangle().stroke(Tokens.line)) }
            }
        }
    }
}

/// The screen's behaviour: following the reference deck, lighting coming on when decks load / play, the Generate
/// sheet, and attaching the models when the screen is shown.
struct LightScreenLogic: ViewModifier {
    @Environment(AppModel.self) private var app
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }

    func body(content: Content) -> some View {
        content
        // The timeline follows the deck you're hearing (until you pick another track).
        .onChange(of: perf.reference) { _, r in followDeck(r) }
        .onChange(of: app.player.isPlaying) { _, playing in if playing && perf.audioOn { perf.pausePlayer() } }
        .onChange(of: perf.trackIDs) { old, new in
            followDeck(perf.reference)
            // Loading a track here means you want to see its show: lighting comes on (output stays as chosen).
            if !LightModel.isSnapshot, zip(old, new).contains(where: { $0 != $1 && $1 != nil }) { m.autoOn() }
        }
        .onChange(of: perf.decks.map(\.playing)) { _, playing in
            if !LightModel.isSnapshot, playing.contains(true) { m.autoOn() }
        }
        .sheet(isPresented: Binding(get: { m.sheetIDs != nil && !LightModel.isSnapshot }, set: { if !$0 { m.sheetIDs = nil } })) {
            LightGenerateSheet(ids: m.sheetIDs ?? [])
                .environment(app)
        }
        .onScreenShown {   // [fixedlayout] kept alive: shown / hidden
            perf.attach(api: app.api, library: app.library, playlists: app.playlists, player: app.player,
                        toasts: app.toasts, undo: app.undoManager)
            followDeck(perf.reference)
            if perf.audioOn { perf.pausePlayer() }   // one audio path: the decks
            m.attach(app)
            SVPQueue.shared.attach(app)   // [video]
            m.screenAppeared()
            LightShowsSort.shared.prepare(app.library.tracks)   // [aklight] the Light shows tab's order, off the main thread
            if LightModel.isSnapshot { snapshotSetup() }
        }
        .onScreenHidden { m.screenDisappeared() }
    }

    private func followDeck(_ r: Int?) {
        if let r, r < perf.trackIDs.count, let id = perf.trackIDs[r] { m.selectedID = id }
    }

    private func snapshotSetup() {
        if let p = app.router.route.param { m.runSnapshotScript(p); SVPQueue.shared.snapshot(p) }   // [video] videos, vsheet:<id>, vrender:<id>
    }
}

/// The stage: the 3D rig (live, demo, or the pixel-bar gallery) with its overlays and the pop-out button.
struct LightStageArea: View {
    @State private var demo = VizDemoSource(venue: .active)   // [spatial] the rig's venue (pixel bars when set)
    @AppStorage("light.side") private var side = "tracks"
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ZStack(alignment: .topLeading) {
            // Popped out (Windows agent): no second stage here.
            VizStageScreen(source: ShellWindows.shared?.isOpen(.visualizer) == true ? nil : (m.liveSource ?? (side == "pixels" ? LightPixelModel.shared.stage : demo)),   // [pixels] audition patterns
                           offscreen: LightModel.isSnapshot,
                           snapshotTime: LightModel.isSnapshot ? 12 : nil, showStats: m.isOn,
                           maxFPS: m.isOn || side == "pixels" ? nil : 12)   // [uifix] lighting off: a slow demo, not 120 fps
                .id(m.isOn ? "live" : side == "pixels" ? "pixels" : "demo\(m.rigRevision)")   // a new canvas when switching demo ↔ live ↔ [pixels] gallery ([spatial] or 8-ch ↔ pixel bars)
                .onChange(of: m.rigRevision) { demo = VizDemoSource(venue: .active) }   // [spatial] demo on the rig's venue
            if m.isOn {
                // [perf] the 4 Hz poll keeps `darkText` (set only when it changes): no 2 Hz TimelineView re-rendering
                if let why = m.darkText {
                    Label(why, systemImage: "moon.zzz").font(Typo.small).foregroundStyle(Tokens.muted)
                        .padding(.top, 38 + Tokens.s2).padding(.leading, Tokens.s3)
                        .allowsHitTesting(false)
                }
            }
            LightBuildCountdown()
            if !m.isOn { LightOffOverlay() }
            LSpatialBarsHint().frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)   // [spatial] 8-ch bars: why no segments
        }
        // Windows agent: pop the stage out (projector / second display); while out, this spot says where it is.
        .overlay { ShellPoppedOut(kind: .visualizer) }
        .overlay(alignment: .topTrailing) {
            if !LightModel.isSnapshot { ShellPopOutButton(kind: .visualizer).padding(.top, 38 + Tokens.s2).padding(.trailing, Tokens.s3) }
        }
    }
}


// MARK: - control bar

/// On/off, output, blackout, master dimmer, follow mode, autoloop.
///
/// [aklight2] The bar is AppKit (`LightControlBarView`, LightControlBarView.swift); this is its SwiftUI face for the
/// SwiftUI composition (`LightScreen`: UI QA probes, snapshots, a screen in its own window).
///
/// [fixlight] The second row is always ONE row of fixed height (QA lighting.md 2): at narrower widths it drops
/// lower-priority things first (the "Without a show" menu and the Follow caption go into a ⋯ menu, then the pads
/// become icons, then Hold), never wraps, so nothing below jumps. The mix half (Master · Follow · deck chips · Hold)
/// sits at the right edge with fixed widths, so it doesn't slide when the deck count, the lighting level or a pad's
/// live text changes. The pads' live labels draw over the gap after them; the row's size comes from the idle labels.
struct LightControlBar: NSViewRepresentable {
    var narrow: Bool
    /// The screen's width (0 = the width SwiftUI proposes).
    var width: CGFloat = 0
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router

    /// How much of the row is shown, widest first.
    enum Fit: Int, CaseIterable { case full, medium, compact, tight }

    /// [perf] Ideal width of each row variant (pt). Locked by `LightingBudgetTests.controlBarVariantWidths` (it
    /// measures the AppKit rows and fails if one no longer fits here, or wastes room).
    static let needs: [Fit: CGFloat] = [.full: 1464, .medium: 1232, .compact: 992, .tight: 888]   // [aklight2] the AppKit rows

    /// [perf] The widest variant that fits a row `rowWidth` wide; nil = the two-row layout.
    static func fit(rowWidth: CGFloat) -> Fit? {
        Fit.allCases.first { (needs[$0] ?? .infinity) <= rowWidth }
    }

    private var videos: Bool { (SVPQueue.shared.snapshotView ?? UserDefaults.standard.string(forKey: "light.view") ?? "stage") == "videos" }

    func makeNSView(context: Context) -> LightControlBarView { LightControlBarView(ctx: LightRegionContext(app: app, router: router)) }
    func updateNSView(_ v: LightControlBarView, context: Context) {
        v.videos = videos
        v.setActive(context.environment.screenActive)
    }
    func sizeThatFits(_ p: ProposedViewSize, nsView v: LightControlBarView, context: Context) -> CGSize? {
        let w = p.width ?? (width > 0 ? width : 1512)
        return CGSize(width: w, height: LightScreenLayout.controlBarHeight(width: w, videos: videos))
    }
}

// MARK: - status line

/// [perf] The render rate readout (its own observation scope).
struct LightFpsLabel: View {
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        // [livelayer] a live label in a fixed frame (its 4 Hz value never goes through SwiftUI)
        PerformLiveReadout(model: PerformModel.shared, size: 10.5, sample: "00 fps", align: .left) { _ in
            let fps = LightModel.shared.fps
            return (String(format: "%.0f fps", fps), fps >= 40 ? NSColor(Tokens.green) : NSTokens.tube)
        }
            .uiFitAnchor("light.status.fps")
            .help(L("light.fps.help", en: "Lighting render rate (target 44 per second)"))
    }
}

/// [perf] The render time readout. [perfwave] An AppKit label set from the frame loop (PerformLiveLabel) in a fixed
/// width, never a SwiftUI update: its 4 Hz changes ("10 µs" ↔ "11 µs") made SwiftUI lay out the whole Lighting
/// window, 20-30 ms (debug) each with every pop-up button re-measuring (LightingBudgetTests' worst stalls).
struct LightRenderMicrosLabel: View {
    static let font: NSFont = Typo.nsMono(10.5)
    /// Room for three digits ("999 µs").
    /// [aklight] Its widest value (every digit pattern of "000 µs", with the kerning between mixed digits: "111 µs"
    /// needed 37 pt where "000 µs" measured 35).
    /// [swperf] + 2: mixed digits ("358 µs") still needed 2 pt more; only seen on a busy Mac, where the time has three digits.
    static let width: CGFloat = LiveFont.width("000 µs", font) + 2

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        LightMicrosRep().modifier(ScreenActiveLeaf())
            .frame(width: Self.width, height: ceil(Self.font.ascender - Self.font.descender + Self.font.leading) + 1)
            .uiFitAnchor("light.status.us")
            .help(L("light.us.help", en: "Render + send time per frame"))
    }
}

private struct LightMicrosRep: NSViewRepresentable {
    func makeNSView(context: Context) -> PerformLiveLabel {
        let l = PerformLiveLabel(font: LightRenderMicrosLabel.font, align: .right)
        l.model = PerformModel.shared
        l.provider = { _ in (String(format: "%.0f µs", LightModel.shared.renderMicros), NSColor(Tokens.faint)) }
        return l
    }
    func updateNSView(_ l: PerformLiveLabel, context: Context) {
        PerformModel.shared.setSink(l, suspended: !context.environment.screenActive)
    }
}

/// Venue info, render rate, output health.
struct LightStatusLine: View {
    var narrow: Bool
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s3) {
            Image(systemName: "rectangle.3.group").font(.system(size: 10)).foregroundStyle(Tokens.faint)
            // [fixlight] The venue goes first: whole if it fits, else its name and fixture count, never cut in the
            // middle (it used to read "Venue…MX 1, 2" with a wide panel; QA lighting.md 8). The source status and
            // the render time give way before it.
            ViewThatFits(in: .horizontal) {
                Text(venueText).fixedSize()
                Text(venueShort).fixedSize()
                Text(venueShort).lineLimit(1)
            }
            .font(Typo.small).foregroundStyle(Tokens.muted)
            .layoutPriority(1)
            .help([venueText, m.venueSource ?? ""].filter { !$0.isEmpty }.joined(separator: "\n"))
            Hairline(.vertical).frame(height: 14)
            LightSourceMenu()
            if !narrow { LightSourceStatusText().layoutPriority(-1) }
            Spacer(minLength: Tokens.s2)
            if m.isOn {
                // [perf] own leaf views: the 4 Hz fps / µs readouts re-render only themselves, not the status line
                LightFpsLabel()
                if !narrow { LightRenderMicrosLabel() }
                outputHealth
            } else {
                Text(L("light.status.off", en: "Not running")).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize()
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 28)
    }

    @ViewBuilder private var outputHealth: some View {
        if m.output == .none {
            Text(L("light.health.none", en: "No output")).font(Typo.small).foregroundStyle(Tokens.faint)
                .fixedSize()
                .uiFitAnchor("light.status.health")
        } else if let e = m.outputError {
            Label(e, systemImage: "exclamationmark.triangle.fill").font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1)
                .help(e)
        } else {
            Label(m.outputOK ? L("light.health.ok", en: "{o} OK", ["o": m.outputName ?? LightNames.output(m.output)])
                             : L("light.health.wait", en: "{o} connecting…", ["o": LightNames.output(m.output)]),
                  systemImage: m.outputOK ? "checkmark.circle.fill" : "clock")
                .font(Typo.small).foregroundStyle(m.outputOK ? Tokens.green : Tokens.tube).lineLimit(1)
        }
    }

    private var venueShort: String {
        guard let v = m.venue else { return L("light.venue.none.short", en: "Venue MAIN: not imported yet") }
        return L("light.venue.short", en: "{name} · {n} fixtures", ["name": v.name, "n": v.fixtures.count])
    }

    private var venueText: String {
        guard let v = m.venue else {
            return L("light.venue.none", en: "Venue MAIN is imported from SoundSwitch when Lighting first turns on")
        }
        let counts = Dictionary(grouping: v.fixtures, by: \.kind).map { (LightNames.kind($0.key, $0.value.count), $0.value.count) }
            .sorted { $0.1 > $1.1 }.map(\.0).joined(separator: ", ")
        let unis = Set(v.fixtures.map(\.universe)).sorted().map { String($0 + 1) }.joined(separator: ", ")
        return L("light.venue", en: "Venue {name} · {counts} · DMX {u}",
                 ["name": v.name, "counts": counts, "u": unis])
    }
}

// MARK: - names

@MainActor
enum LightNames {
    static func style(_ s: String) -> String {
        switch s {
        case "club": L("light.style.club", en: "Club")
        case "chill": L("light.style.chill", en: "Chill")
        case "party": L("light.style.party", en: "Party")
        case "big_room": L("light.style.bigroom", en: "Big room")
        case "restraint": L("light.style.restraint", en: "Restraint")   // [blocks]
        default: s.capitalized
        }
    }

    static func autoloop(_ a: String) -> String {
        switch a {
        case "dynamic": L("light.al.dynamic", en: "Dynamic")
        case "upbeat": L("light.al.upbeat", en: "Upbeat")
        case "smooth": L("light.al.smooth", en: "Smooth")
        case "random": L("light.al.random", en: "Random")
        default: a.capitalized
        }
    }

    static func palette(_ p: String) -> String {
        switch p {
        case "auto": L("light.pal.auto", en: "Auto")
        case "warm": L("light.pal.warm", en: "Warm")
        case "cool": L("light.pal.cool", en: "Cool")
        case "neon": L("light.pal.neon", en: "Neon")
        case "pastel": L("light.pal.pastel", en: "Pastel")
        case "rainbow": L("light.pal.rainbow", en: "Rainbow")
        default: p.capitalized
        }
    }

    static func output(_ o: LightOutputChoice) -> String {
        switch o {
        case .none: L("light.out.none.short", en: "None")
        case .artNet(let t): LightModel.isLocalTarget(t) ? L("light.out.artnet.short", en: "Art-Net · this Mac") : "Art-Net · \(t)"
        case .enttec(let p, let u): "Enttec · " + (p as NSString).lastPathComponent + (u > 0 ? " · DMX \(u + 1)" : "")
        case .controlOne: "Control One"
        }
    }

    static func kind(_ k: String, _ n: Int) -> String {
        switch k {
        case "wedge": L("light.kind.wedge", en: "{n} wedges", ["n": n])
        case "bar": L("light.kind.bar", en: "{n} bars", ["n": n])
        case "par": L("light.kind.par", en: "{n} pars", ["n": n])
        case "mover": L("light.kind.mover", en: "{n} moving heads", ["n": n])
        default: "\(n) \(k)"
        }
    }

    static func state(_ s: LightShowState?, available: Bool) -> String {
        switch s {
        case .soundswitch: L("light.st.ss", en: "SoundSwitch script")
        case .generated(let st): L("light.st.gen", en: "Generated · {s}", ["s": style(st)])
        case .other(let g): g.isEmpty ? L("light.st.other", en: "Show") : g
        case nil: available ? L("light.st.avail", en: "Script in SoundSwitch") : L("light.st.none", en: "No show")
        }
    }

    static func sectionKind(_ k: String) -> String {
        switch k {
        case "intro": L("light.sec.intro", en: "Intro")
        case "verse": L("light.sec.verse", en: "Groove")
        case "chorus": L("light.sec.chorus", en: "Chorus")
        case "build": L("light.sec.build", en: "Build")
        case "drop": L("light.sec.drop", en: "Drop")
        case "break": L("light.sec.break", en: "Break")
        case "bridge": L("light.sec.bridge", en: "Bridge")
        case "outro": L("light.sec.outro", en: "Outro")
        default: k.capitalized
        }
    }

    /// The generator's label ("Drop 2") in English; the kind in the UI language plus the number otherwise.
    static func sectionTitle(_ kind: String, _ label: String?) -> String {
        if let label { return label }
        let n = label?.split(separator: " ").last.flatMap { Int($0) }
        return sectionKind(kind) + (n.map { " \($0)" } ?? "")
    }

    static func sectionColor(_ k: String) -> Color {
        switch k {
        case "intro": Color(hex: 0x3A5BD9)
        case "verse": Tokens.cyan
        case "chorus": Color(hex: 0xE0409A)
        case "build": Color(hex: 0xF2A33A)
        case "drop": Color(hex: 0xFF3B5C)
        case "break": Tokens.violet
        case "bridge": Color(hex: 0x7AD1C0)
        case "outro": Color(hex: 0x4A5A7A)
        default: Tokens.muted
        }
    }
}

/// Drag to resize the Tracks / Light shows panel (280 pt … 60 % of the screen); double-click goes back to the default.
struct LightPanelDivider: View {
    @Binding var width: Double
    /// The width on screen (the stored value may be 0 = default).
    var shown: Double
    var maxWidth: Double
    @State private var start: Double?
    @State private var hover = false
    /// [fixlight] Whether this divider pushed the resize cursor: push and pop stay balanced even when the view
    /// re-lays out or goes away mid-hover (the cursor used to stick).
    @State private var pushed = false
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Rectangle().fill(hover || start != nil ? Tokens.sign.opacity(0.6) : Tokens.line)
            .frame(width: 1)
            .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                .onHover { h in hover = h; setCursor(h || start != nil) }
                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { g in
                        if start == nil { start = shown }
                        width = min(max((start ?? shown) - g.translation.width, LightScreen.panelMin), max(LightScreen.panelMin, maxWidth))
                    }
                    .onEnded { _ in start = nil; setCursor(hover) })
                .onTapGesture(count: 2) { width = 0 })
            .onDisappear { setCursor(false) }
            .help(L("light.panel.resize", en: "Drag to resize · double-click to reset"))
    }

    private func setCursor(_ on: Bool) {
        if on && !pushed { NSCursor.resizeLeftRight.push(); pushed = true }
        else if !on && pushed { NSCursor.pop(); pushed = false }
    }
}
