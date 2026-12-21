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
                    .uiAnchor("light.deckRow")   // [uifix] layout tests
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
    static func panelMax(_ width: Double) -> Double { max(280, min(width * 0.6, width - stageMin - 1)) }
    /// [fixlight] The panel's default: 420, or 300 in a narrow window. Double-click on the divider goes back to it
    /// (stored as 0), so "reset" always shows the default and a chosen 420 stays 420 (QA lighting.md 18).
    static func panelDefault(_ width: Double) -> Double { width < 1000 ? 300 : 420 }
    static func panelShown(_ stored: Double, _ width: Double) -> Double {
        min(max(stored > 0 ? stored : panelDefault(width), 280), panelMax(width))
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
                                              ("shows", L("light.side.shows", en: "Light shows")),
                                              ("pixels", L("light.side.pixels", en: "Pixel bars"))],   // [pixels]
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
                .id(m.isOn ? "live" : side == "pixels" ? "pixels" : "demo\(LightPixelModel.shared.pixelBars)")   // a new canvas when switching demo ↔ live ↔ [pixels] gallery ([spatial] or 8-ch ↔ pixel bars)
                .onChange(of: LightPixelModel.shared.pixelBars) { demo = VizDemoSource(venue: .active) }   // [spatial] demo on the rig's venue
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
/// [fixlight] The second row is always ONE row of fixed height (QA lighting.md 2): at narrower widths it drops
/// lower-priority things first (the "Without a show" menu and the Follow caption go into a ⋯ menu, then the pads
/// become icons, then Hold), never wraps, so nothing below jumps. The mix half (Master · Follow · deck chips · Hold)
/// sits at the right edge with fixed widths (the slider, a slot for all four deck chips, the widest autoloop label),
/// so it doesn't slide when the deck count, the lighting level or a pad's live text changes. The pads' live labels
/// ("House · drop in 4", "Set clock 12′") draw over the gap after them; the row's size comes from the idle labels.
struct LightControlBar: View {
    var narrow: Bool
    /// [perf] The screen's width: the row variant is chosen from it once (no ViewThatFits measuring every variant,
    /// with all their menus, on each update). 0 = measure (ViewThatFits), for hosts that don't know their width.
    var width: CGFloat = 0
    @AppStorage("light.view") private var lightView = "stage"
    private var m: LightModel { LightModel.shared }

    /// How much of the row is shown, widest first.
    enum Fit: Int, CaseIterable { case full, medium, compact, tight }

    /// [perf] Ideal width of each row variant (pt), i.e. what ViewThatFits measured. Locked by
    /// `LightingBudgetTests.controlBarVariantWidths` (it measures the real rows and fails if one no longer fits here).
    static let needs: [Fit: CGFloat] = [.full: 1398, .medium: 1141, .compact: 904, .tight: 836]

    /// [perf] The widest variant that fits a row `rowWidth` wide; nil = the two-row layout.
    static func fit(rowWidth: CGFloat) -> Fit? {
        Fit.allCases.first { (needs[$0] ?? .infinity) <= rowWidth }
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                LightEnergyControl()   // [energy] Off / Low / High (was the on/off switch; LightEnergy.swift)
                    .uiAnchor("light.top.energy")
                Text(LightEnergy.shared.statusText)
                    .font(Typo.small).foregroundStyle(m.isOn ? Tokens.green : Tokens.faint).lineLimit(1)
                    .fixedSize()   // [colorsets] whole: the theme chips drop their names first
                SVPViewSwitch()   // [video] Stage | Videos
                    .uiAnchor("light.top.view")
                Spacer(minLength: Tokens.s2)
                // [colorsets] the night's colour set + one chip per theme (LightColorSets.swift); right-aligned, so the
                // level's status line changing length never moves it
                LColorSetControl()
                Hairline(.vertical).frame(height: 16)
                LightOutputMenu()
                    .uiAnchor("light.top.output")
            }
            .frame(height: 40)
            if !videos {
                Hairline(color: Tokens.lineSoft)
                if width > 0 {
                    if let fit = Self.fit(rowWidth: width - 2 * Tokens.s4) { row(fit) } else { twoRows }
                } else {
                    ViewThatFits(in: .horizontal) {
                        ForEach(Fit.allCases, id: \.self) { row($0) }
                        twoRows
                    }
                }
            }
        }
        .padding(.horizontal, Tokens.s4)
        .uiAnchor("light.toolbar")
    }

    /// Windowed below full-screen sizes only: two rows rather than clipping.
    private var twoRows: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) { pads(.tight); Spacer(minLength: 0) }.frame(height: 36)
            HStack(spacing: Tokens.s3) { Spacer(minLength: 0); mixControls(.tight) }.frame(height: 32)
        }
    }

    /// [fixlight] Lighting › Videos shows films, not the rig: no pads, decks or follow controls there (QA 10).
    private var videos: Bool { (SVPQueue.shared.snapshotView ?? lightView) == "videos" }

    func row(_ fit: Fit) -> some View {
        HStack(spacing: 0) {
            pads(fit)
            Spacer(minLength: 56)   // room for the pads' live labels
            mixControls(fit)
        }
        .frame(height: 36)
    }

    /// The pads, laid out at their idle size (a template that never changes while you play), drawn live on top.
    private func pads(_ fit: Fit) -> some View {
        let icons = fit.rawValue >= Fit.compact.rawValue
        return padRow(icons: icons, template: true).hidden()
            .overlay(alignment: .leading) { padRow(icons: icons, template: false).fixedSize() }
            .uiAnchor("light.tb.pads")
    }

    private func padRow(icons: Bool, template: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            Button { m.setBlackout(!m.blackout) } label: {
                if icons { Image(systemName: "moon.fill").frame(height: 14) }
                else { Label(L("light.blackout", en: "Blackout"), systemImage: "moon.fill") }
            }
            .buttonStyle(FlatButtonStyle(m.blackout ? .danger : .outline, active: m.blackout, compact: true))
            .fixedSize()
            .help(L("light.blackout.help", en: "All lights dark until you press it again"))
            LightBuildButton(iconOnly: icons, template: template)
            LightBlockPads(iconOnly: icons, template: template)   // [blocks] House · Freeze · set clock (LightBlocks.swift)
        }
        .fixedSize()
    }

    private func mixControls(_ fit: Fit) -> some View {
        HStack(spacing: Tokens.s3) {
            HStack(spacing: Tokens.s2) {
                Text(L("light.master", en: "Master")).labelStyle(10).fixedSize()
                Slider(value: Binding(get: { m.master }, set: { m.setMaster($0) }), in: 0...1)
                    .controlSize(.small).tint(Tokens.sign)
                    .frame(width: fit == .full ? 140 : fit == .tight ? 72 : 100)
                Text("\(Int((m.master * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                    .frame(width: 34, alignment: .trailing)
            }
            .help(L("light.master.help", en: "Master dimmer for every fixture"))
            .uiAnchor("light.tb.master")
            Hairline(.vertical).frame(height: 16)
            HStack(spacing: Tokens.s2) {
                if fit == .full { Text(L("light.follow", en: "Follow")).labelStyle(10).fixedSize() }
                Segmented(selection: Binding(get: { m.followMode == .auto }, set: { m.setFollow($0 ? .auto : .faders) }),
                          options: [(true, L("light.follow.auto", en: "The mix")),
                                    (false, L("light.follow.faders", en: "Faders"))],
                          compact: true)
                    .fixedSize()
                    .help(L("light.follow.help2", en: "The mix: the lights work out who leads by themselves (the bass swap hands over; layers add on top; no crossfader needed). Faders: every deck's show weighted by its channel fader and the crossfader."))
            }
            .uiAnchor("light.tb.follow")
            // [mixlight] who leads, the blend, Hold. Its room is kept under Faders too (nothing slides).
            LightFollowIndicator(holdIconOnly: fit == .tight)
                .opacity(m.followMode == .auto ? 1 : 0)
                .allowsHitTesting(m.followMode == .auto)
                .accessibilityHidden(m.followMode != .auto)
                .uiAnchor("light.tb.chips")
            Hairline(.vertical).frame(height: 16)
            if fit == .full { autoloopMenu } else { moreMenu }
        }
        .fixedSize()
    }

    private var autoloopTitle: String {
        L("light.autoloop", en: "Without a show: {a}",
          ["a": m.autoloop.map(LightNames.autoloop) ?? L("light.autoloop.off", en: "Dark")])
    }

    /// [aklight] native pull-down (LNativePopUp), sized for the widest choice so picking another one doesn't move the row
    private var autoloopMenu: some View {
        LNativePopUp(title: autoloopTitle, sizedFor: ([nil] + m.autoloops.map(Optional.some)).map { a in
                         L("light.autoloop", en: "Without a show: {a}", ["a": a.map(LightNames.autoloop) ?? L("light.autoloop.off", en: "Dark")])
                     },
                     help: L("light.autoloop.help", en: "What tracks without a light show get: a beat-locked autoloop, or dark"),
                     items: { autoloopNSItems })
            .fixedSize()
    }

    /// [aklight] the autoloop choices as native menu items (built when the menu opens)
    private var autoloopNSItems: [NSMenuItem] {
        let m = LightModel.shared
        return [LMenu.item(L("light.autoloop.off", en: "Dark") + (m.autoloop == nil ? "  ✓" : "")) { m.setAutoloop(nil) }, LMenu.divider]
            + m.autoloops.map { a in LMenu.item(LightNames.autoloop(a) + (m.autoloop == a ? "  ✓" : "")) { m.setAutoloop(a) } }
    }

    /// Narrower rows: what didn't fit, in one menu.
    private var moreMenu: some View {
        LMenuButton(items: { [LMenu.header(L("light.autoloop.section", en: "Tracks without a show"))] + autoloopNSItems }) {
            Image(systemName: "ellipsis.circle").font(.system(size: 13)).foregroundStyle(Tokens.sign)   // [aklight] tinted, as SwiftUI's Menu drew it
        }
        .fixedSize()
        .help(autoloopTitle)
        .accessibilityLabel(L("light.autoloop.section", en: "Tracks without a show"))
    }
}

/// Output picker. Real hardware appears only as an explicit choice, with its detection status; nothing is opened
/// until the user picks it (and Lighting is on).
struct LightOutputMenu: View {
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: Tokens.s2) {
            Text(L("light.output", en: "Output")).labelStyle(10).fixedSize()
            // [aklight] native pull-down; items built when it opens
            LNativePopUp(title: outputTitle, help: outputHelp, items: { outputItems })
                .fixedSize()
            Circle().fill(dotColor).frame(width: 7, height: 7).shadow(color: dotColor, radius: 3).help(outputHelp)
            controlOneState
        }
        .onAppear { m.refreshDevices() }
    }

    private func item(_ t: String, _ on: Bool, _ run: @escaping @MainActor () -> Void) -> NSMenuItem { LMenu.item(t + (on ? "  ✓" : ""), run) }

    private var outputItems: [NSMenuItem] {
        var r: [NSMenuItem] = [
            item(L("light.out.none", en: "None (preview only)"), m.output == .none) { m.setOutput(.none) },
            item(L("light.out.artnet", en: "Art-Net → this Mac (LightViz)"), m.output == .artNet("127.0.0.1")) { m.setOutput(.artNet("127.0.0.1")) },
            LMenu.divider,
            LMenu.header(L("light.out.controlOne", en: "SoundSwitch Control One")),
        ]
        if m.controlOnes.isEmpty { r.append(LMenu.note(L("light.out.c1.none", en: "Not connected: plug it in via USB and quit SoundSwitch"))) }
        for d in m.controlOnes {
            r.append(item("\(d.model)\(d.serial.map { " · \($0)" } ?? "")", m.output == .controlOne(d.serial)) { m.setOutput(.controlOne(d.serial)) })
        }
        r.append(LMenu.header(L("light.out.enttec", en: "Enttec DMX USB Pro")))
        if m.serialPorts.isEmpty { r.append(LMenu.note(L("light.out.enttec.none", en: "No USB-DMX adapter found"))) }
        for p in m.serialPorts { r.append(item(p, m.output == .enttec(p)) { m.setOutput(.enttec(p)) }) }
        return r
    }

    private var outputTitle: String { LightNames.output(m.output) }

    private var dotColor: Color {
        if m.output == .none { return Tokens.faint }
        if !m.isOn { return Tokens.faint }
        if m.outputError != nil { return Tokens.danger }
        return m.outputOK ? Tokens.green : Tokens.tube
    }

    private var outputHelp: String {
        if let e = m.outputError { return e }
        if m.output == .none { return L("light.out.help.none", en: "No DMX is sent. Pick an output to drive real lights or LightViz.") }
        if !m.isOn { return L("light.out.help.off", en: "Opens when Lighting is turned on.") }
        return m.outputOK ? L("light.out.help.ok", en: "Sending DMX") : L("light.out.help.wait", en: "Connecting…")
    }

    /// Control One detection, always visible (never auto-selected).
    @ViewBuilder private var controlOneState: some View {
        let found = !m.controlOnes.isEmpty
        let inUse: Bool = { if case .controlOne = m.output { return true }; return false }()
        let icon = Image(systemName: "cable.connector").font(.system(size: 10)).foregroundStyle(found ? Tokens.green : Tokens.faint)
        ViewThatFits(in: .horizontal) {   // narrow: just the icon (the tooltip still says it)
        HStack(spacing: 4) {
            icon
            Text(found ? (inUse ? L("light.c1.inuse", en: "Control One in use")
                                : L("light.c1.found", en: "Control One found · not used"))
                       : L("light.c1.missing", en: "No Control One"))
                .font(Typo.small).foregroundStyle(found ? Tokens.muted : Tokens.faint).lineLimit(1)
        }
        .fixedSize()
            icon
        }
        .help(found ? L("light.c1.help.found", en: "Detected on USB. Summit only sends to it if you choose it in Output.")
                    : L("light.c1.help.missing", en: "Plug the Control One in by USB (and quit SoundSwitch) to use it."))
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
    static let font: NSFont = {
        guard let base = NSFont(name: "Inter", size: 10.5) else { return .monospacedDigitSystemFont(ofSize: 10.5, weight: .regular) }
        let d = base.fontDescriptor.addingAttributes([.featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                                                                          NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]]])
        return NSFont(descriptor: d, size: 10.5) ?? base
    }()
    /// Room for three digits ("999 µs").
    static let width: CGFloat = ceil(("000 µs" as NSString).size(withAttributes: [.font: font]).width) + 2

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        LightMicrosRep()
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
        case .enttec(let p): "Enttec · " + (p as NSString).lastPathComponent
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
                        width = min(max((start ?? shown) - g.translation.width, 280), max(280, maxWidth))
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
