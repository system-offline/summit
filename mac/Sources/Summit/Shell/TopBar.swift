import SummitKit
import SummitUI
import SwiftUI

/// Back / forward, the screen title, and the global vibe search (⌘F; Return runs it on the Search screen).
struct TopBar: View {
    let sidebarCollapsed: Bool
    @Environment(Router.self) private var router
    @Environment(\.trafficLights) private var trafficLights
    @FocusState private var searchFocused: Bool

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        @Bindable var router = router
        HStack(spacing: Tokens.s2) {
            if sidebarCollapsed && trafficLights { Color.clear.frame(width: 64) } // traffic lights (windowed only)
            // [fixlib] Show / hide the sidebar from the screen itself (QA: once hidden, only a menu brought it back).
            IconButton("sidebar.left", size: 12, help: sidebarCollapsed ? L("shell.showSidebar", en: "Show the sidebar (⌃⌘S)")
                                                                        : L("shell.hideSidebar", en: "Hide the sidebar (⌃⌘S)")) {
                UserDefaults.standard.set(!sidebarCollapsed, forKey: "sidebar.collapsed")
            }
            .uiAnchor("sidebar.toggle")
            IconButton("chevron.left", size: 12, help: L("backTip")) { router.back() }.disabled(!router.canGoBack).uiAnchor("topbar.back")
            IconButton("chevron.right", size: 12, help: L("fwdTip")) { router.forward() }.disabled(!router.canGoForward)
            Text(router.screen.title).titleStyle(14).padding(.leading, Tokens.s2)
                .lineLimit(1)
                .uiAnchor("topbar.title")
            Spacer(minLength: Tokens.s4)
            StemsActivityButton()   // Stems: "STEMS 3/12 · 1:10" while preparing (StemsQueue.swift)
            ToolsButton()
            // The Search screen has its own big field: one search box per screen (QA P2-9).
            if router.screen != .search {
                FlatSearchField(L("shell.searchPh", en: "Search a vibe or a name"), text: $router.searchQuery, focus: $searchFocused) {
                    router.search(router.searchQuery)
                }
                .frame(minWidth: 160, idealWidth: 320, maxWidth: 360)
                .tip(L("searchTip", en: "Search by title, artist, or describe a sound: “rainy late night”, “acid”, “Daphni”"), key: "⌘F")
                .onExitCommand { router.searchQuery = ""; searchFocused = false }
            }
            SearchOptionsButton()
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: Tokens.topBarHeight)
        .background(WindowDragArea())
        .onChange(of: router.focusSearchToken) { if router.screen != .search { searchFocused = true } }
    }
}

/// Empty top-bar space drags the window (the title bar is hidden).
struct WindowDragArea: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { DragView() }
    func updateNSView(_ v: NSView, context: Context) {}
    final class DragView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }
        override func mouseDown(with e: NSEvent) {
            if e.clickCount == 2 { window?.performZoom(nil) } else { window?.performDrag(with: e) }
        }
    }
}

/// ⚙ next to the search box: result count (25 / 60 / 150 / 500 or any 1–2000) and match mode; re-runs the search.
struct SearchOptionsButton: View {
    @Environment(AppModel.self) private var model
    @State private var open = false
    @State private var countText = ""
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        @Bindable var model = model
        IconButton("slider.horizontal.3", size: 11, help: L("searchOptsTip")) { open.toggle() }
            .popover(isPresented: $open, arrowEdge: .bottom) {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    Text(L("searchResults")).labelStyle(10)
                    HStack(spacing: Tokens.s2) {
                        Segmented(selection: Binding(get: { [25, 60, 150, 500].contains(model.searchCount) ? model.searchCount : -1 },
                                                     set: { if $0 > 0 { model.searchCount = $0; rerun() } }),
                                  options: [(25, "25"), (60, "60"), (150, "150"), (500, "500")], compact: true)
                        TextField("", text: $countText).textFieldStyle(.plain).font(Typo.mono(11.5)).frame(width: 50)
                            .padding(.horizontal, 6).frame(height: 22)
                            .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
                            .onSubmit {
                                if let n = Int(countText), (1...2000).contains(n) { model.searchCount = n; rerun() }
                                countText = String(model.searchCount)
                            }
                    }
                    Text(L("searchMatch")).labelStyle(10)
                    Segmented(selection: Binding(get: { model.searchMode }, set: { model.searchMode = $0; rerun() }),
                              options: [(.both, L("match.both")), (.vibe, L("match.vibe")), (.name, L("match.name"))], compact: true)
                    Text(L("searchOptsHint")).font(Typo.small).foregroundStyle(Tokens.muted).frame(width: 320, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(Tokens.s4)
                .background(Tokens.menuBg)
                .onAppear { countText = String(model.searchCount) }
            }
    }
    func rerun() { if !model.router.searchQuery.isEmpty { model.router.search(model.router.searchQuery) } }
}
