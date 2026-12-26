import SummitKit
import SummitUI
import SwiftUI

/// [akshell] The top bar itself is AppKit: `ShellTopBar` (ShellTopBar.swift). This file keeps its search box and
/// the search options button.

/// Empty space that drags the window (the title bar is hidden); a double-click zooms. Detached windows use it.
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
            .framedPopover("search options", isPresented: $open) {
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

