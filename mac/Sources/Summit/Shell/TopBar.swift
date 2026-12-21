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

    func makeNSView(context: Context) -> ShellSearchBox {
        let b = ShellSearchBox(prompt: prompt)
        b.field.stringValue = query
        b.lastQuery = query
        b.lastToken = focusToken
        b.refresh()
        return b
    }
    func updateNSView(_ b: ShellSearchBox, context: Context) {
        b.onSubmit = onSubmit
        b.onEscape = onEscape
        if query != b.lastQuery {   // set from elsewhere (a search, the Search screen)
            b.lastQuery = query
            if b.field.currentEditor() == nil { b.field.stringValue = query; b.refresh() }
        }
        if focusToken != b.lastToken {
            b.lastToken = focusToken
            b.window?.makeFirstResponder(b.field)
        }
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: ShellSearchBox, context: Context) -> CGSize? {
        CGSize(width: min(max(proposal.width ?? 320, 160), 360), height: 28)
    }
}

final class ShellSearchBox: NSView, NSTextFieldDelegate {
    let field = ShellSearchTextField()
    private let glass = NSImageView()
    private let clear = NSButton()
    private let underline = CALayer()
    var onSubmit: (String) -> Void = { _ in }
    var onEscape: () -> Void = {}
    var lastQuery = ""
    var lastToken = 0
    private var focused = false

    init(prompt: String) {
        super.init(frame: NSRect(x: 0, y: 0, width: 320, height: 28))
        wantsLayer = true
        glass.image = NSImage(systemSymbolName: "magnifyingglass", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = Typo.nsBody(12.5)
        field.textColor = NSTokens.text
        field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: Typo.nsBody(12.5)])   // as SwiftUI drew the prompt
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.lineBreakMode = .byClipping
        field.delegate = self
        field.setAccessibilityLabel(prompt)
        field.box = self
        clear.isBordered = false
        clear.image = NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: "Clear")?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        clear.contentTintColor = NSTokens.faint
        clear.target = self
        clear.action = #selector(clearText)
        clear.toolTip = "Clear"
        [glass, field, clear].forEach(addSubview)
        layer?.addSublayer(underline)
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        let h = bounds.height
        glass.frame = CGRect(x: 8, y: (h - 14) / 2, width: 13, height: 14)
        let clearW: CGFloat = clear.isHidden ? 0 : 17
        clear.frame = CGRect(x: bounds.width - 8 - 13, y: (h - 14) / 2, width: 13, height: 14)
        let fh = ceil(field.intrinsicContentSize.height)
        field.frame = CGRect(x: 27, y: (h - fh) / 2, width: max(0, bounds.width - 27 - 8 - clearW), height: fh)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        underline.frame = CGRect(x: 0, y: h - 1, width: bounds.width, height: 1)
        CATransaction.commit()
    }

    func setFocused(_ f: Bool) { focused = f; refresh() }

    func refresh() {
        glass.contentTintColor = focused ? NSTokens.tube : NSTokens.faint
        layer?.backgroundColor = NSColor(Tokens.tint(focused ? 0.05 : 0.03)).cgColor
        underline.backgroundColor = (focused ? NSTokens.sign : NSTokens.line).cgColor
        let empty = field.stringValue.isEmpty
        if clear.isHidden != empty { clear.isHidden = empty; needsLayout = true }
    }

    @objc private func clearText() { field.stringValue = ""; refresh() }

    func controlTextDidChange(_ n: Notification) { refresh() }
    func controlTextDidEndEditing(_ n: Notification) { setFocused(false) }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.insertNewline(_:)) { onSubmit(field.stringValue); return true }
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            field.stringValue = ""; refresh()
            window?.makeFirstResponder(nil)
            onEscape()
            return true
        }
        return false
    }
}

final class ShellSearchTextField: NSTextField {
    weak var box: ShellSearchBox?
    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { box?.setFocused(true) }
        return ok
    }
}
