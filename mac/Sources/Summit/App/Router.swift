import Foundation
import Observation
import SummitUI

/// Every screen in the sidebar. Each has a folder under Sources/Summit/<Folder>/ owned by one agent.
enum Screen: String, CaseIterable, Identifiable, Codable {
    case map, tagging, tree, search, discover, library, playlists, liked, perform, lighting, controllers, sync, settings, downloads   // [downloads]

    var id: String { rawValue }
    @MainActor var title: String {
        switch self {
        case .map: return L("mode.map")
        case .tagging: return L("nav.loudness", en: "Loudness", ja: "ラウドネス")   // was the rekordbox screen (dropped 2026-12-18)
        case .tree: return L("mode.tree")
        case .search: return L("nav.search")
        case .discover: return L("nav.discover")
        case .library: return L("nav.browse")
        case .playlists: return L("tab.playlists")
        case .liked: return L("tab.liked")
        case .perform: return L("nav.perform", en: "Perform", ja: "パフォーム")
        case .lighting: return L("nav.lighting", en: "Lighting", ja: "照明")
        case .controllers: return L("nav.controllers", en: "Controllers", ja: "コントローラー")   // Controllers agent
        case .downloads: return L("nav.downloads", en: "Downloads", ja: "ダウンロード")   // [downloads]
        case .sync: return L("mode.sync")
        case .settings: return L("nav.settings")
        }
    }
    var symbol: String {
        switch self {
        case .map: return "circle.hexagongrid"
        case .tagging: return "speaker.wave.2"
        case .tree: return "point.3.connected.trianglepath.dotted"
        case .search: return "magnifyingglass"
        case .discover: return "sparkles"
        case .library: return "books.vertical"
        case .playlists: return "music.note.list"
        case .liked: return "heart"
        case .perform: return "headphones"
        case .lighting: return "light.beacon.max"
        case .controllers: return "slider.vertical.3"
        case .downloads: return "arrow.down.circle"   // [downloads]
        case .sync: return "arrow.triangle.2.circlepath"
        case .settings: return "gearshape"
        }
    }
    /// ⌘1… shortcuts in the View menu, in sidebar order.
    static let sidebarOrder: [Screen] = [.map, .tagging, .tree, .search, .discover, .library, .playlists, .liked, .perform, .lighting, .controllers, .sync, .settings, .downloads]   // [downloads] appended: ⌘1–9 unchanged
}

/// Where the window is: a screen plus an optional parameter (playlist id, artist name, search query …).
struct Route: Hashable, Codable {
    var screen: Screen
    var param: String?
    init(_ screen: Screen, _ param: String? = nil) { self.screen = screen; self.param = param }
}

/// Navigation with back / forward history (⌘[ / ⌘]) and the global search box (⌘F).
/// "Is this screen the current one?", one observable flag per screen, so a route change re-renders only the two
/// sidebar items whose highlight changes instead of every item (tab switches stay within a frame).
@MainActor @Observable
final class NavFlag {
    fileprivate(set) var on = false
}

@MainActor @Observable
final class Router {
    private(set) var route: Route {
        didSet { if route.screen != oldValue.screen { syncFlags() }; if route != oldValue { onChange?(route) } }
    }
    // Windows agent (detached windows, Shell/ShellWindows.swift): `redirect` returns true when another window shows
    // the route (the screen lives there); `onChange` saves a detached window's route; `submittingSearch` is true while
    // `search(_:)` navigates, so the search follows the Search screen into its window.
    @ObservationIgnored var redirect: ((Route) -> Bool)?
    @ObservationIgnored var onChange: ((Route) -> Void)?
    @ObservationIgnored private(set) var submittingSearch = false
    @ObservationIgnored private let flags: [Screen: NavFlag] = Dictionary(uniqueKeysWithValues: Screen.allCases.map { ($0, NavFlag()) })
    /// The highlight flag for a sidebar item (read `.on` in the item's body).
    func flag(_ s: Screen) -> NavFlag { flags[s]! }
    private func syncFlags() { for (s, f) in flags where f.on != (s == route.screen) { f.on = s == route.screen } }
    private(set) var backStack: [Route] = []
    private(set) var forwardStack: [Route] = []
    /// The toolbar search text (vibe search). The Search screen reads and runs it.
    var searchQuery = ""
    /// Bumped to focus the toolbar search field (⌘F).
    var focusSearchToken = 0
    /// Bumped each time a search is submitted from the toolbar (Search screen re-runs on change).
    var searchSubmitToken = 0

    private let persist: Bool

    init(initial: Route? = nil, persist: Bool = true) {
        self.persist = persist
        if let initial { route = initial }
        else if persist, let d = UserDefaults.standard.data(forKey: "route"), let r = try? JSONDecoder().decode(Route.self, from: d) { route = r }
        else { route = Route(.library) }
        syncFlags()
    }

    var screen: Screen { route.screen }
    var canGoBack: Bool { !backStack.isEmpty }
    var canGoForward: Bool { !forwardStack.isEmpty }

    func go(_ screen: Screen, _ param: String? = nil) { go(Route(screen, param)) }

    func go(_ r: Route) {
        guard r != route else { return }
        if let redirect, redirect(r) { return }   // Windows agent: shown in another window
        backStack.append(route)
        if backStack.count > 100 { backStack.removeFirst() }
        forwardStack.removeAll()
        route = r
        save()
    }

    /// Change the current route's parameter without adding history (e.g. selection inside a screen).
    func replaceParam(_ param: String?) { route.param = param; save() }

    func back() {
        guard let r = backStack.popLast() else { return }
        forwardStack.append(route); route = r; save()
    }

    func forward() {
        guard let r = forwardStack.popLast() else { return }
        backStack.append(route); route = r; save()
    }

    /// Run a vibe search from anywhere: shows the Search screen with this query.
    func search(_ q: String) {
        searchQuery = q
        searchSubmitToken += 1
        // The Map shows results in place (search highlighting) — Map agent.
        if screen != .search && screen != .map { submittingSearch = true; go(.search); submittingSearch = false }
    }

    func focusSearch() { focusSearchToken += 1 }

    /// Windows agent: the current screen moved to its own window: go back to the latest route that `ok` accepts
    /// (dropping the history after it), else to `fallback`.
    func leave(to ok: (Route) -> Bool, fallback: Route) {
        if let i = backStack.lastIndex(where: ok) {
            let r = backStack[i]
            backStack.removeSubrange(i...)
            forwardStack.removeAll()
            route = r
        } else {
            backStack.append(route)
            forwardStack.removeAll()
            route = fallback
        }
        save()
    }

    private func save() {
        guard persist, let d = try? JSONEncoder().encode(route) else { return }
        UserDefaults.standard.set(d, forKey: "route")
    }
}
