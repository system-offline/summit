import SummitKit
import SummitUI
import SwiftUI

/// The window: sidebar | (top bar / screen), player bar along the bottom, toasts above it.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @AppStorage("sidebar.width") private var sidebarWidth: Double = Tokens.sidebarWidth
    @AppStorage("sidebar.collapsed") private var collapsed = false

    var body: some View {
        GeometryReader { g in
        // Narrow windows get the icon-only sidebar, like the web app at ≤ 1180 px: below 1100 pt, or earlier when the
        // sidebar is dragged wide enough to squeeze the screen under ~880 pt.
        let compact = g.size.width < 1100 || g.size.width - sidebarWidth < 880
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if !collapsed {
                    Sidebar(compact: compact)
                        .frame(width: compact ? 60 : max(176, sidebarWidth))
                        .transition(.move(edge: .leading))
                    if compact { Hairline(.vertical) } else { SidebarDivider(width: $sidebarWidth) }
                }
                VStack(spacing: 0) {
                    TopBar(sidebarCollapsed: collapsed)
                    Hairline()
                    ScreenHost()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            Hairline()
            PlayerBar()
        }
        }
        .overlay { if ShellWindows.shared?.activeID == nil { ToastOverlay(center: model.toasts).padding(.bottom, Tokens.playerBarHeight) } }   // toasts in the window in use (Windows agent)
        .background(Tokens.bg)
        .ignoresSafeArea(.container, edges: .top)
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
        Group {
            if model.library.state.isLoaded || router.screen == .controllers || router.screen == .settings {
                screen   // Controllers and Settings work without the library (Settings shows why it didn't open)
            } else if case .failed(let m) = model.core.phase {
                EmptyState(L("core.failedTitle", en: "Summit's library database didn't open", ja: "ライブラリ データベースを開けませんでした"),
                           symbol: "exclamationmark.triangle", message: m,
                           actionTitle: L("core.openSettings", en: "Library database settings", ja: "ライブラリ データベースの設定")) {
                    router.go(.settings)
                }
            } else if let err = model.library.state.errorMessage {
                EmptyState("Library didn't load", symbol: "exclamationmark.triangle", message: err, actionTitle: "Try again") {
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
        switch router.screen {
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
}

struct LoadingView: View {
    let text: String
    var body: some View {
        VStack(spacing: Tokens.s3) {
            ProgressView().controlSize(.small).tint(Tokens.sign)
            Text(text).labelStyle(10.5)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Drag to resize the sidebar (176…360 pt); double-click resets.
struct SidebarDivider: View {
    @Binding var width: Double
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
                        width = min(max((start ?? width) + g.translation.width, 176), 360)
                    }
                    .onEnded { _ in start = nil })
                .onTapGesture(count: 2) { width = Tokens.sidebarWidth })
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
