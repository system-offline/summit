import SummitKit
import SummitUI
import SwiftUI

/// The window: sidebar | (top bar / screen), player bar along the bottom, toasts above it.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @AppStorage("sidebar.width") private var sidebarWidth: Double = Tokens.sidebarWidth
    @AppStorage("sidebar.collapsed") private var collapsed = false
    /// [fixlib] Whether the window shows its traffic lights (windowed), or not (full screen, borderless).
    @State private var chrome = WindowChrome.State()

    /// [fixlib] The widest the sidebar may be in a window this wide: 360 pt, never over 30 % of the window, and the
    /// screen keeps ≥ 880 pt. Dragging wider stops there (it used to flip to the 60 pt icon rail).
    static func sidebarCap(_ windowWidth: CGFloat) -> CGFloat {
        max(176, min(360, windowWidth * 0.3, windowWidth - 880))
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { g in
        // Narrow windows get the icon-only sidebar, like the web app at ≤ 1180 px. Only the window's width decides:
        // dragging the sidebar wider never turns it into the rail (QA: wider became narrower).
        let compact = g.size.width < 1100
        let cap = Self.sidebarCap(g.size.width)
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if !collapsed {
                    Sidebar(compact: compact)
                        .frame(width: compact ? 60 : min(max(176, sidebarWidth), cap))
                        .uiAnchor("sidebar")
                        .transition(.move(edge: .leading))
                    if compact { Hairline(.vertical) } else { SidebarDivider(width: $sidebarWidth, maxWidth: cap).uiAnchor("sidebar.divider") }
                }
                VStack(spacing: 0) {
                    TopBar(sidebarCollapsed: collapsed).uiAnchor("shell.topbar")   // [uilint] screen regions
                    Hairline()
                    ScreenHost()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .uiAnchor("shell.main")
                }
            }
            // Toasts in the window in use (Windows agent), over the content area: above the player bar whatever its
            // height ([uilint]: Perform's 36 pt deck strip had the toast over it when padded by the 64 pt shell bar).
            .overlay { if ShellWindows.shared?.activeID == nil { ToastOverlay(center: model.toasts) } }
            Hairline()
            PlayerBar().uiAnchor("shell.player")
        }
        }
        .background(Tokens.bg)
        // Windowed, the content runs under the hidden title bar (the traffic lights sit over the sidebar / top bar).
        // Full screen it stays inside the safe area, so nothing sits under the notch or the menu bar.
        .ignoresSafeArea(.container, edges: chrome.fullScreen ? [] : .top)
        .background(WindowChrome(state: chrome))
        .environment(\.trafficLights, chrome.trafficLights)
        .foregroundStyle(Tokens.text)
        .font(Typo.body())
        .preferredColorScheme(.dark)
        .tint(Tokens.sign)
        .environment(model.library)
        .environment(model.playlists)
        .environment(model.player)
        .environment(model.toasts)
        .environment(model.router)
        .environment(\.artCache, model.art)
        .animation(Tokens.smooth, value: collapsed)
        .sheet(isPresented: Binding(get: { model.trackInfoIndex != nil && ShellWindows.shared?.activeID == nil }, set: { if !$0 { model.trackInfoIndex = nil } })) {
            if let i = model.trackInfoIndex { TrackInfoSheet(index: i).environment(model).environment(\.artCache, model.art) }
        }
    }
}

/// The current screen, or the library database's loading / failure state.
struct ScreenHost: View {
    @Environment(AppModel.self) private var model
    @Environment(Router.self) private var router

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Group {
            if model.library.state.isLoaded || router.screen == .controllers || router.screen == .settings {
                screen   // Controllers and Settings work without the library (Settings shows why it didn't open)
            } else if case .failed(let m) = model.core.phase {
                EmptyState(L("core.failedTitle", en: "Summit's library database didn't open"),
                           symbol: "exclamationmark.triangle", message: m,
                           actionTitle: L("core.openSettings", en: "Library database settings")) {
                    router.go(.settings)
                }
            } else if let err = model.library.state.errorMessage {
                EmptyState(L("shell.libFailed", en: "Library didn't load"), symbol: "exclamationmark.triangle", message: err, actionTitle: L("set.retry", en: "Try again")) {
                    Task { await model.reload() }
                }
            } else {
                LoadingView(text: model.coreLoadingText ?? (L("loading") + "…"))
            }
        }
        .background(Tokens.bg)
        .task(id: model.library.revision) { LightModel.shared.attach(model) }   // Lighting: show badges + track menu
        .task(id: model.library.revision) { if model.library.state.isLoaded { StemsQueue.shared.attach(model) } }   // Stems: row glyphs
    }

    @ViewBuilder var screen: some View {
        // Windows agent: the main window's route points at a screen that lives in its own window (e.g. after Back).
        if router === model.router, let e = ShellWindows.shared?.entry(slot: router.screen) { ShellElsewhere(entry: e) } else {
        // [fixedlayout] Kept screens: one NSHostingView each, switched by isHidden (KeptScreensHost). Others: here.
        let slot = KeepAlive.slot(router.screen)
        let kept = KeepAlive.screens.contains(slot)
        ScreenFillLayout {
            KeptScreensHost(current: kept ? slot : nil) { [model, router] s in
                AnyView(screenView(s).modifier(ShellEnvironment(model: model, router: router)))
            }
            if !kept { screenView(router.screen) }
        }
        }
    }

    @ViewBuilder private func screenView(_ s: Screen) -> some View {
        switch s {
        case .map: MapScreen()
        case .tagging: TaggingScreen()
        case .tree: TreeScreen()
        case .search: SearchScreen()
        case .discover: DiscoverScreen()
        case .library, .liked: LibraryScreen()   // one view for both: tab switches don't rebuild (Library agent)
        case .playlists: PlaylistsScreen()
        case .perform: PerformScreen()
        case .lighting: LightScreen()
        case .controllers: CtlScreen()   // Controllers agent
        case .downloads: DLScreen()   // [downloads]
        case .sync: SyncScreen()
        case .settings: SettingsScreen()
        }
    }
}

struct LoadingView: View {
    let text: String
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: Tokens.s3) {
            ProgressView().controlSize(.small).tint(Tokens.sign)
            Text(text).labelStyle(10.5)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Drag to resize the sidebar (176 pt … `maxWidth`, at most 360); double-click resets.
struct SidebarDivider: View {
    @Binding var width: Double
    var maxWidth: CGFloat = 360
    @State private var start: Double?
    @State private var hover = false
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Rectangle().fill(hover || start != nil ? Tokens.sign.opacity(0.6) : Tokens.line)
            .frame(width: 1)
            .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                .onHover { h in hover = h; if h { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { g in
                        // Start from what is shown (a stored width over the cap is shown at the cap).
                        if start == nil { start = min(width, Double(maxWidth)) }
                        width = min(max((start ?? width) + g.translation.width, 176), Double(maxWidth))
                    }
                    .onEnded { _ in start = nil })
                .onTapGesture(count: 2) { width = Tokens.sidebarWidth })
    }
}

/// [fixlib] Reads the hosting window's chrome: full screen or not, traffic lights shown or not (a borderless or
/// full-screen window has none). The top bar's traffic-light gap and the safe-area handling follow it.
struct WindowChrome: NSViewRepresentable {
    @Observable final class State {
        var fullScreen = false
        var trafficLights = false
    }
    let state: State

    func makeNSView(context: Context) -> Reader { Reader(state: state) }
    func updateNSView(_ v: Reader, context: Context) {}

    final class Reader: NSView {
        let state: State
        private var observers: [NSObjectProtocol] = []
        init(state: State) { self.state = state; super.init(frame: .zero) }
        required init?(coder: NSCoder) { fatalError() }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            guard let w = window else { return }
            for n in [NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification,
                      NSWindow.willEnterFullScreenNotification, NSWindow.willExitFullScreenNotification] {
                observers.append(NotificationCenter.default.addObserver(forName: n, object: w, queue: .main) { [weak self] note in
                    MainActor.assumeIsolated { self?.read(entering: note.name == NSWindow.willEnterFullScreenNotification ? true
                                                          : note.name == NSWindow.willExitFullScreenNotification ? false : nil) }
                })
            }
            read(entering: nil)
        }
        private func read(entering: Bool?) {
            guard let w = window else { return }
            let full = entering ?? w.styleMask.contains(.fullScreen)
            let lights = !full && w.styleMask.contains(.titled) && w.standardWindowButton(.closeButton).map { !$0.isHidden } == true
            if state.fullScreen != full { state.fullScreen = full }
            if state.trafficLights != lights { state.trafficLights = lights }
        }
        deinit { observers.forEach(NotificationCenter.default.removeObserver) }
    }
}

private struct TrafficLightsKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    /// [fixlib] The window shows traffic lights at its top left (windowed); false in full screen.
    var trafficLights: Bool {
        get { self[TrafficLightsKey.self] }
        set { self[TrafficLightsKey.self] = newValue }
    }
}

// MARK: - environment

private struct ArtCacheKey: EnvironmentKey { static let defaultValue: ArtCache? = nil }
extension EnvironmentValues {
    /// The shared cover-art cache (`ArtView(id:size:cache:)`).
    var artCache: ArtCache? {
        get { self[ArtCacheKey.self] }
        set { self[ArtCacheKey.self] = newValue }
    }
}

/// Cover art from the environment's cache: `Art(id: track.id, size: 40)`.
struct Art: View {
    let id: String?
    let size: CGFloat
    @Environment(\.artCache) private var cache
    var body: some View { ArtView(id: id, size: size, cache: cache) }
}

/// [fixedlayout] What RootView gives every screen, for screens hosted in their own NSHostingView (KeptScreensHost).
struct ShellEnvironment: ViewModifier {
    let model: AppModel
    let router: Router
    func body(content: Content) -> some View {
        content
            .background(Tokens.bg)
            .foregroundStyle(Tokens.text)
            .font(Typo.body())
            .environment(\.colorScheme, .dark)
            .tint(Tokens.sign)
            .environment(model)
            .environment(model.library)
            .environment(model.playlists)
            .environment(model.player)
            .environment(model.toasts)
            .environment(router)
            .environment(\.artCache, model.art)
    }
}
