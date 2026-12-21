import SummitKit
import SummitUI
import SwiftUI

/// Back / forward, the screen title, and the global vibe search (⌘F; Return runs it on the Search screen).
struct TopBar: View {
    let sidebarCollapsed: Bool
    @Environment(Router.self) private var router
    @Environment(\.trafficLights) private var trafficLights

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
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
                // [akshell] AppKit field: a keystroke changes no SwiftUI state (it re-rendered the bar, and the window).
                ShellSearchField(prompt: L("shell.searchPh", en: "Search a vibe or a name"), query: router.searchQuery,
                                 focusToken: router.focusSearchToken,
                                 onSubmit: { router.search($0) }, onEscape: { router.searchQuery = "" })
                .frame(minWidth: 160, idealWidth: 320, maxWidth: 360)
                .tip(L("searchTip", en: "Search by title, artist, or describe a sound: “rainy late night”, “acid”, “Daphni”"), key: "⌘F")
            }
            SearchOptionsButton()
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: Tokens.topBarHeight)
        .background(WindowDragArea())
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

/// [akshell] The top bar's vibe / name search box in AppKit (native text entry; FlatSearchField's look). Typing touches
/// no SwiftUI state: the text lives in the field and goes to the router on Return (the search runs then, as before);
/// Esc clears it and leaves the field. ⌘F focuses it (`focusToken`).
struct ShellSearchField: NSViewRepresentable {
    let prompt: String
    let query: String
    let focusToken: Int
    let onSubmit: (String) -> Void
    let onEscape: () -> Void

    final class Coordinator { var lastQuery = ""; var lastToken = 0 }
    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> FlatSearchBox {
        let b = FlatSearchBox(prompt: prompt)
        b.debounce = 0   // nothing reads the text before Return
        b.escapePassesThrough = false
        b.setText(query)
        context.coordinator.lastQuery = query
        context.coordinator.lastToken = focusToken
        b.uiAnchor("shell.search")
        return b
    }
    func updateNSView(_ b: FlatSearchBox, context: Context) {
        let c = context.coordinator
        b.onSubmit = onSubmit
        b.onEscape = onEscape
        if query != c.lastQuery {   // set from elsewhere (a search, the Search screen)
            c.lastQuery = query
            if b.field.currentEditor() == nil { b.setText(query) }
        }
        if focusToken != c.lastToken {
            c.lastToken = focusToken
            b.focus()
        }
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: FlatSearchBox, context: Context) -> CGSize? {
        CGSize(width: min(max(proposal.width ?? 320, 160), 360), height: 28)
    }
}
