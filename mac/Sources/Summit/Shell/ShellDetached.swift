import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// A detached window: a slim title bar (screen name, full screen, back to the main window) over the screen.
/// Same stores as the main window; only the Router is the window's own. In full screen the bar hides (content only,
/// e.g. the visualizer on a projector); the system title bar still slides in at the top edge.
struct ShellDetachedRoot: View {
    let entry: ShellWindowEntry
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(spacing: 0) {
            if !entry.isFullScreen {
                ShellDetachedBar(entry: entry)
                Hairline()
            }
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .overlay { if ShellWindows.shared?.activeID == entry.id { ToastOverlay(center: model.toasts) } }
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
        .environment(entry.router)
        .environment(model.server)
        .environment(\.artCache, model.art)
        .sheet(isPresented: Binding(get: { model.trackInfoIndex != nil && ShellWindows.shared?.activeID == entry.id },
                                    set: { if !$0 { model.trackInfoIndex = nil } })) {
            if let i = model.trackInfoIndex { TrackInfoSheet(index: i).environment(model).environment(\.artCache, model.art) }
        }
    }

    @ViewBuilder private var content: some View {
        switch entry.kind {
        case .screen: ScreenHost()
        case .visualizer: ShellVisualizer()
        }
    }
}

struct ShellDetachedBar: View {
    let entry: ShellWindowEntry
    @Environment(AppModel.self) private var model

    var body: some View {
        HStack(spacing: Tokens.s2) {
            Color.clear.frame(width: 64)   // traffic lights
            Image(systemName: icon).font(.system(size: 12, weight: .medium)).foregroundStyle(Tokens.tube)
            Text(title).titleStyle(13).lineLimit(1)
            Spacer(minLength: Tokens.s4)
            IconButton("arrow.up.left.and.arrow.down.right", size: 11,
                       help: L("shell.win.fullTip", en: "Full screen: drag the window to the display first (e.g. the projector)",
                               ja: "フルスクリーン：先にウィンドウを表示先（プロジェクターなど）へ移動")) {
                entry.window.toggleFullScreen(nil)
            }
            .tip(L("shell.win.full", en: "Full screen", ja: "フルスクリーン"), key: "⌃⌘F")
            FlatButton(L("shell.win.back", en: "Back to main window", ja: "メインウィンドウに戻す"), icon: "arrow.uturn.left", compact: true) {
                ShellWindows.shared?.returnToMain(entry)
            }
            .uiAnchor("win.back.\(entry.kind.key)")
            .tip(L("shell.win.backTip", en: "Close this window and show it in the main window again",
                   ja: "このウィンドウを閉じて、メインウィンドウに表示します"))
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
        .background(WindowDragArea())
    }

    private var icon: String {
        if case .screen = entry.kind { return entry.router.screen.symbol }
        return entry.kind.symbol
    }
    private var title: String {
        if case .screen = entry.kind { return entry.router.screen.title }
        return entry.kind.title
    }
}

/// The Lighting visualizer on its own: the live show when Lighting is on, else the demo preview (as on the Lighting
/// screen). The stage stops when the window is hidden, miniaturised or closed.
struct ShellVisualizer: View {
    @Environment(AppModel.self) private var model
    @State private var demo = VizDemoSource()
    var body: some View {
        let m = LightModel.shared
        ZStack(alignment: .topLeading) {
            VizStageScreen(source: m.liveSource ?? demo, showStats: m.isOn)
                .id(m.isOn)
            if !m.isOn {
                Text(L("light.preview", en: "Preview", ja: "プレビュー")).labelStyle(9.5, color: Tokens.ink, tracking: 1.5)
                    .padding(.horizontal, 6).padding(.vertical, 2)
                    .background(Tokens.tube)
                    .padding(.top, 38 + Tokens.s2).padding(.leading, Tokens.s3)
                    .allowsHitTesting(false)
            }
        }
        .task(id: model.library.revision) { if model.library.state.isLoaded { m.attach(model) } }
    }
}

/// Shown in the main window when its route points at a screen that lives in its own window (e.g. after Back).
struct ShellElsewhere: View {
    let entry: ShellWindowEntry
    var body: some View {
        EmptyState(L("shell.win.elsewhere", en: "{name} is open in its own window", ja: "{name} は別ウィンドウで開いています",
                     ["name": entry.kind.title]),
                   symbol: "macwindow.on.rectangle",
                   message: L("shell.win.elsewhereMsg", en: "Show that window, or bring the screen back here.",
                              ja: "そのウィンドウを表示するか、ここに戻せます。"),
                   actionTitle: L("shell.win.show", en: "Show window", ja: "ウィンドウを表示")) {
            ShellWindows.shared?.focus(entry)
        }
        .overlay(alignment: .bottom) {
            FlatButton(L("shell.win.back", en: "Back to main window", ja: "メインウィンドウに戻す"), icon: "arrow.uturn.left", kind: .ghost) {
                ShellWindows.shared?.returnToMain(entry)
            }
            .padding(.bottom, Tokens.s8)
        }
    }
}

/// "Pop out" for a view that can live in its own window (the visualizer). When it's already out, it brings that
/// window forward.
struct ShellPopOutButton: View {
    let kind: ShellWindowKind
    var body: some View {
        let open = ShellWindows.shared?.isOpen(kind) == true
        IconButton(open ? "macwindow" : "rectangle.portrait.and.arrow.right", size: 12, active: open,
                   help: open ? L("shell.win.showOut", en: "Show its window", ja: "そのウィンドウを表示")
                              : L("shell.win.popTip", en: "Pop out into its own window (e.g. full screen on a projector)",
                                  ja: "別ウィンドウに切り離す（プロジェクターで全画面表示など）")) {
            ShellWindows.shared?.open(kind)
        }
        .uiAnchor("win.pop.\(kind.key)")
    }
}

/// Stand-in for a view that's popped out: says where it is, offers to bring it back.
struct ShellPoppedOut: View {
    let kind: ShellWindowKind
    var body: some View {
        if let e = ShellWindows.shared?.entry(kind: kind) {
            VStack(spacing: Tokens.s3) {
                Image(systemName: "macwindow.on.rectangle").font(.system(size: 22)).foregroundStyle(Tokens.faint)
                Text(L("shell.win.elsewhere", en: "{name} is open in its own window", ja: "{name} は別ウィンドウで開いています",
                       ["name": kind.title])).foregroundStyle(Tokens.muted)
                HStack(spacing: Tokens.s2) {
                    FlatButton(L("shell.win.show", en: "Show window", ja: "ウィンドウを表示"), icon: "macwindow", compact: true) {
                        ShellWindows.shared?.focus(e)
                    }
                    FlatButton(L("shell.win.bringBack", en: "Bring back here", ja: "ここに戻す"), icon: "arrow.uturn.left", compact: true) {
                        ShellWindows.shared?.close(e)
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Tokens.bg)
        }
    }
}
