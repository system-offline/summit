import SummitKit
import SummitUI
import SwiftUI

/// Sections as in the web app: Explore (Map, Tagging, Tree), Library (Search, Discover, Library, Playlists, Liked,
/// Perform), Devices (Sync); Settings at the foot with the library database's status.
struct Sidebar: View {
    var compact = false
    @Environment(Router.self) private var router
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var model
    @Environment(\.trafficLights) private var trafficLights

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Room for the traffic lights (windowed), then the brand.
            Color.clear.frame(height: trafficLights ? 40 : Tokens.s4).contentShape(Rectangle())
            HStack(spacing: 8) {
                Image(systemName: "mountain.2.fill").font(.system(size: 13)).foregroundStyle(Tokens.sign)
                    .shadow(color: Tokens.sign, radius: 6)
                if !compact {
                Text("Summit").font(Typo.display(13)).textCase(.uppercase).tracking(2.4).foregroundStyle(Tokens.hi)
                    .lineLimit(1).fixedSize()
                    .shadow(color: Tokens.sign.opacity(0.9), radius: 8)
                Text("氷").font(Typo.label(9)).foregroundStyle(Tokens.tube).tracking(3)
                }
            }
            .frame(maxWidth: compact ? .infinity : nil, alignment: compact ? .center : .leading)
            .padding(.horizontal, compact ? 0 : Tokens.s4).padding(.bottom, compact ? Tokens.s2 : Tokens.s4)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 1) {
                    section(L("nav.explore"), [.map, .tagging, .tree])
                    section(L("nav.library"), [.search, .discover, .library, .playlists, .liked, .downloads, .perform, .lighting, .controllers])
                    if model.syncAvailable { section(L("nav.devices"), [.sync]) }
                }
                .padding(.bottom, Tokens.s4)
            }
            Spacer(minLength: 0)
            Hairline()
            NavItem(screen: .settings, count: nil, compact: compact)
                .padding(.top, Tokens.s1)
            ConnectionBadge(compact: compact)
                .padding(.horizontal, compact ? 0 : Tokens.s4).padding(.vertical, Tokens.s2)
                .frame(maxWidth: .infinity, alignment: compact ? .center : .leading)
        }
        .background(Tokens.panel)
    }

    @ViewBuilder func section(_ title: String, _ screens: [Screen]) -> some View {
        if compact {
            Hairline().padding(.horizontal, 14).padding(.vertical, 4)
        } else {
            Text(title).labelStyle(9.5, color: Tokens.faint, tracking: 2).lineLimit(1)
                .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s3).padding(.bottom, Tokens.s1)
        }
        ForEach(screens) { s in NavItem(screen: s, count: count(s), led: s == .sync ? syncLED : nil, compact: compact) }
    }

    /// Sync LED: green = a device connected, blinking yellow-white = syncing; tooltip names them.
    var syncLED: NavItem.LED? {
        let on = model.syncDevices.filter(\.connected)
        guard !on.isEmpty else { return nil }
        return NavItem.LED(busy: on.contains { $0.busy == true }, help: on.map(\.name).joined(separator: ", "))
    }

    func count(_ s: Screen) -> Int? {
        switch s {
        case .playlists: return playlists.state.isLoaded ? playlists.playlists.count : nil
        case .liked: return library.state.isLoaded ? library.liked.count : nil
        case .library: return library.state.isLoaded ? library.tracks.count : nil
        default: return nil
        }
    }
}

struct NavItem: View {
    struct LED { var busy: Bool; var help: String }
    let screen: Screen
    let count: Int?
    var led: LED? = nil
    var compact = false
    @Environment(Router.self) private var router
    @State private var hover = false
    private var detached: Bool { ShellWindows.shared?.entry(slot: screen) != nil && screen != .liked }

    var body: some View {
        let on = router.flag(screen).on   // not router.screen: only the items whose highlight changes re-render
        Button { router.go(screen) } label: {
            HStack(spacing: 10) {
                Image(systemName: screen.symbol).font(.system(size: compact ? 14 : 12, weight: .medium)).frame(width: 16)
                    .overlay(alignment: .topTrailing) {
                        if compact, let led { Circle().fill(led.busy ? Tokens.tube : Tokens.green).frame(width: 5, height: 5).offset(x: 5, y: -3) }
                    }
                if !compact {
                // Never wrap mid-word ("PLAYLIST/S"): one line, shrink a little, then truncate.
                Text(screen.title).font(Typo.label(11.5)).textCase(.uppercase).tracking(1.2)
                    .lineLimit(1).minimumScaleFactor(0.8).truncationMode(.tail)
                    .layoutPriority(1)
                Spacer(minLength: 4)
                if let led {
                    // [uifix] a stepped blink on the shared clock while busy (a repeatForever animation re-rendered the
                    // window every display frame, even when the LED wasn't blinking)
                    PerformBlink(active: led.busy) { on in
                        Circle().fill(led.busy ? Tokens.tube : Tokens.green).frame(width: 6, height: 6)
                            .shadow(color: led.busy ? Tokens.tube : Tokens.green, radius: 3)
                            .opacity(led.busy && !on ? 0.3 : 1)
                    }
                    .help(led.help)
                }
                if let count { Text("\(count)").font(Typo.mono(10)).foregroundStyle(on ? Tokens.tube : Tokens.faint).lineLimit(1).fixedSize() }
                if detached { Image(systemName: "macwindow").font(.system(size: 9.5)).foregroundStyle(Tokens.faint).help(L("shell.win.inOwn", en: "Open in its own window", ja: "別ウィンドウで表示中")).uiAnchor("nav.win.\(screen.rawValue)") }
                }
            }
            .frame(maxWidth: .infinity, alignment: compact ? .center : .leading)
            .foregroundStyle(on ? Tokens.tube : hover ? Tokens.text : Tokens.muted)
            .padding(.horizontal, compact ? 0 : Tokens.s4).frame(height: 30)
            .background(on ? Tokens.sign.opacity(0.14) : hover ? Tokens.tint(0.04) : .clear)
            .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.sign).frame(width: 2).shadow(color: Tokens.sign, radius: 4) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .shellDragOut(screen)   // Windows agent: drag out of the window → its own window
        .contextMenu {
            if let e = ShellWindows.shared?.entry(slot: screen) {
                Button(L("shell.win.show", en: "Show window", ja: "ウィンドウを表示")) { ShellWindows.shared?.focus(e) }
                Button(L("shell.win.back", en: "Back to main window", ja: "メインウィンドウに戻す")) { ShellWindows.shared?.returnToMain(e) }
            } else {
                Button(L("shell.win.open", en: "Open in New Window", ja: "新しいウィンドウで開く")) { ShellWindows.shared?.open(.screen(screen)) }
            }
        }
        .navTrackDrop(screen)
        .uiAnchor("nav.\(screen.rawValue)")   // Library agent: drop tracks on Liked; spring-load Playlists / Perform / Tree
        .tip(screen.title, key: Screen.sidebarOrder.firstIndex(of: screen).flatMap { $0 < 9 ? "⌘\($0 + 1)" : nil })
    }
}

/// Green dot + "Library": Summit's own database at a glance (opening, ready, or why it didn't open).
struct ConnectionBadge: View {
    var compact = false
    @Environment(AppModel.self) private var app
    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 6, height: 6).shadow(color: color, radius: 3)
            if !compact { Text(text).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1) }
        }
        .tip(help)
    }
    var color: Color {
        switch app.core.phase { case .ready: return Tokens.green; case .failed: return Tokens.danger; default: return Tokens.tube }
    }
    var text: String {
        switch app.core.phase {
        case .ready: return L("shell.db.ready", en: "Library", ja: "ライブラリ")
        case .failed: return L("shell.db.failed", en: "Database error", ja: "データベース エラー")
        default: return L("shell.db.opening", en: "Opening…", ja: "開いています…")
        }
    }
    var help: String {
        if case .failed(let m) = app.core.phase { return L("shell.db.failedTip", en: "Summit's library database didn't open: {m}. Details in Settings › Library database.", ja: "ライブラリ データベースを開けませんでした: {m}。詳しくは 設定 › ライブラリ データベース。", ["m": m]) }
        return app.core.paths.map { L("shell.db.tip", en: "Summit's library database: {p}", ja: "ライブラリ データベース: {p}", ["p": $0.db.path]) } ?? ""
    }
}
