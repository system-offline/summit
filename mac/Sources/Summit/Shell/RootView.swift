import SummitKit
import SummitUI
import SwiftUI

/// The window: sidebar | (top bar / screen), player bar along the bottom, toasts above it.
/// [akshell] The shell is AppKit (`ShellView`, the main window's content view). This wrapper hosts it in SwiftUI for
/// the UI QA harness (`UIHost { RootView().environment(app) }`) and keeps the sidebar cap in one place.
struct RootView: View {
    @Environment(AppModel.self) private var model

    /// [fixlib] The widest the sidebar may be in a window this wide: 360 pt, never over 30 % of the window, and the
    /// screen keeps ≥ 880 pt. Dragging wider stops there (it used to flip to the 60 pt icon rail).
    static func sidebarCap(_ windowWidth: CGFloat) -> CGFloat {
        max(176, min(360, windowWidth * 0.3, windowWidth - 880))
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ShellRepresentable(model: model)
    }
}

/// The screens' SwiftUI views, by screen (the AppKit shell hosts them: `ShellMainView`).
enum ScreenHost {
    @ViewBuilder static func screenView(_ s: Screen) -> some View {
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
