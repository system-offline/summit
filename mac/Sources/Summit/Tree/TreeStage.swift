import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// The centre of Tree mode: cards on a pannable, zoomable stage with bezier edges. Drag the background or scroll to
/// pan (Shift = sideways), pinch or ⌘+scroll to zoom at the cursor. Arrow keys walk the tree.
struct TreeStage: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var store
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @State private var tree = TreeModel.shared
    /// Narrow windows: shows a "Playlist" toggle in the bar (the column is hidden until it's on).
    var playlistToggle: Binding<Bool>? = nil
    @State private var panStart: TreeCamera?
    @State private var refit: Task<Void, Never>?
    @FocusState private var focused: Bool

    var body: some View {
        let L = tree.state.layout()
        let cam = tree.state.cam
        let inPl = Set(tree.state.plId.flatMap { store.playlist($0)?.ids } ?? [])
        let hot = tree.state.path(to: tree.state.focus)
        let nodes = tree.state.visible()
        VStack(spacing: 0) {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                // Background: catches pan drags, scroll and pinch.
                StageEvents(tree: tree)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 2)
                        .onChanged { g in
                            if panStart == nil { panStart = tree.state.cam; NSCursor.closedHand.push() }
                            if let s = panStart { tree.state.cam.x = s.x + g.translation.width; tree.state.cam.y = s.y + g.translation.height }
                        }
                        .onEnded { _ in panStart = nil; NSCursor.pop() })
                    .onTapGesture { focused = true }

                // World: edges + cards, one transform for all (cheap panning).
                ZStack(alignment: .topLeading) {
                    TreeEdges(layout: L, nodes: nodes, hot: hot, colors: colorMap(nodes))
                        .frame(width: max(L.width + 400, 1), height: max(L.height + 200, 1), alignment: .topLeading)
                        .allowsHitTesting(false)
                    ForEach(nodes, id: \.id) { n in
                        if let p = L.pos[n.id] {
                            TreeCard(node: n, added: inPl.contains(n.tid), focused: tree.state.focus == n.id,
                                     playing: player.currentID == n.tid, loading: tree.loading.contains(n.id))
                                .offset(x: p.x, y: p.y)
                                .transition(.asymmetric(insertion: .opacity.combined(with: .offset(x: -60)), removal: .opacity))
                        }
                    }
                    ForEach(Array(L.more.keys), id: \.self) { id in
                        if let p = L.more[id] {
                            MoreButton(id: id).offset(x: p.x, y: p.y + 4)
                        }
                    }
                }
                .scaleEffect(cam.s, anchor: .topLeading)
                .offset(x: cam.x, y: cam.y)

            }
            .frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
            .clipped()
            .uiAnchor("tree.canvas")
            .overlay { if nodes.isEmpty { emptyHint } }
            .onAppear {
                tree.stage = geo.size
                // [fixlib] Opening Tree always fits the tree to this canvas (QA: a camera saved in a smaller window
                // left it in a corner of a full screen, cut off at the top). Too big to read when fitted: the focused
                // song and its children, readably.
                if !tree.state.isEmpty, geo.size.width > 0 { tree.autoFit(animated: false) }
                else if let f = tree.state.focus { tree.reveal(f, animated: false) }
            }
            .onChange(of: geo.size) { _, s in
                tree.stage = s
                // Window or pane resized: keep the focused song in view now, fit the whole tree once it settles.
                if let f = tree.state.focus { tree.reveal(f, animated: false) }
                refit?.cancel()
                refit = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(180))
                    if !Task.isCancelled && !tree.state.isEmpty { tree.autoFit() }
                }
            }
        }
        .background(Tokens.mapBg)
        Hairline()
        controls
        }
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onKeyPress(phases: .down) { k in key(k) }
    }

    func colorMap(_ nodes: [TreeNode]) -> [Int: Color] {
        Dictionary(uniqueKeysWithValues: nodes.map { ($0.id, TreeColors.color($0.i, library)) })
    }

    var emptyHint: some View {
        VStack(spacing: Tokens.s3) {
            Image(systemName: "point.3.connected.trianglepath.dotted").font(.system(size: 36, weight: .light)).foregroundStyle(Tokens.faint)
            Text(L("treeEmpty")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center).frame(maxWidth: 380)
            Text(PLS.treeHelpPlain).font(Typo.body(11)).foregroundStyle(Tokens.faint).multilineTextAlignment(.center).frame(maxWidth: 380)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .allowsHitTesting(false)
    }

    /// The bar under the stage (outside the canvas, so it never covers a card): keys hint · Show 5 / 8 / 12 similar ·
    /// zoom · (narrow windows) the playlist column toggle.
    var controls: some View {
        HStack(spacing: Tokens.s2) {
            // [sw-bugs] All of the hint, a shorter one, or none: never cut off in the middle (narrow windows).
            ViewThatFits(in: .horizontal) {
                keysHint(PLS.treeKeys)
                keysHint(PLS.treeKeysShort)
                Color.clear.frame(width: 0, height: 0)
            }
            .opacity(tree.state.isEmpty ? 0 : 1)
            .layoutPriority(-1)
            Spacer(minLength: Tokens.s2)
            HStack(spacing: Tokens.s2) {
                Text(PLS.treeShow).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                Segmented(selection: Binding(get: { tree.state.branch }, set: { tree.state.branch = $0 }),
                          options: [(5, "5"), (8, "8"), (12, "12")], compact: true)
                Text(PLS.treeSimilarSuffix).font(Typo.body(11)).foregroundStyle(Tokens.muted)
            }
            .fixedSize()
            .tip(L("treeBranchTip"))
            Hairline(.vertical).frame(height: 16)
            IconButton("minus", size: 11, help: PLS.treeZoomOut) { zoomButton(1 / 1.25) }
            FlatButton(L("treeFit"), kind: .ghost, compact: true) { tree.fit() }.fixedSize().tip(PLS.treeFitTip)
            IconButton("plus", size: 11, help: PLS.treeZoomIn) { zoomButton(1.25) }
            if let open = playlistToggle {
                Hairline(.vertical).frame(height: 16)
                FlatButton(PLS.treePlaylistToggle, icon: "sidebar.right", kind: .outline, active: open.wrappedValue, compact: true) {
                    open.wrappedValue.toggle()
                }
                .fixedSize()
                .tip(PLS.treePlaylistToggleTip)
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 34)
        .background(Tokens.bg)
    }

    private func keysHint(_ s: String) -> some View {
        Text(s).font(Typo.body(10)).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize().help(PLS.treeKeys)
    }

    func zoomButton(_ f: Double) {
        withAnimation(.easeOut(duration: 0.18)) { tree.zoom(by: f, at: CGPoint(x: tree.stage.width / 2, y: tree.stage.height / 2)) }
    }

    func key(_ k: KeyPress) -> KeyPress.Result {
        guard k.modifiers.intersection([.command, .option, .control, .shift]).isEmpty, let f = tree.state.focus, let n = tree.state.nodes[f] else { return .ignored }
        switch k.key {
        case .upArrow: tree.move(-1)
        case .downArrow: tree.move(1)
        case .rightArrow:
            if n.open, let first = n.kids.first { tree.state.focus = first; tree.reveal(first) }
            else { Task { await tree.expand(f, library: library, api: model.api, toasts: toasts) } }
        case .leftArrow: tree.toParent()
        case .return: TreeActions.toggleAdd(n, model: model)
        default:
            switch k.characters {
            case "a": TreeActions.toggleAdd(n, model: model)
            case "p": TreeActions.play(n, model: model)
            default: return .ignored
            }
        }
        return .handled
    }
}

// MARK: - edges

struct TreeEdges: View {
    let layout: TreeState.Layout
    let nodes: [TreeNode]
    let hot: Set<Int>
    let colors: [Int: Color]

    var body: some View {
        Canvas { ctx, _ in
            for n in nodes {
                guard let pid = n.parent, let a = layout.pos[pid], let b = layout.pos[n.id] else { continue }
                let ah = (layout.pos[pid] != nil && nodes.first(where: { $0.id == pid })?.parent == nil) ? TreeState.rootH : TreeState.cardH
                let p0 = CGPoint(x: a.x + TreeState.cardW, y: a.y + ah / 2)
                let p1 = CGPoint(x: b.x, y: b.y + TreeState.cardH / 2)
                var path = Path()
                path.move(to: p0)
                let mx = (p0.x + p1.x) / 2
                path.addCurve(to: p1, control1: CGPoint(x: mx, y: p0.y), control2: CGPoint(x: mx, y: p1.y))
                let c = colors[n.id] ?? Tokens.faint
                let isHot = hot.contains(n.id) && hot.contains(pid)
                if isHot {
                    ctx.stroke(path, with: .color(c.opacity(0.35)), style: StrokeStyle(lineWidth: 6, lineCap: .round))
                    ctx.stroke(path, with: .color(c), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
                } else {
                    ctx.stroke(path, with: .color(c.opacity(0.45)), style: StrokeStyle(lineWidth: 1.2, lineCap: .round))
                }
            }
        }
    }
}

// MARK: - card

struct TreeCard: View {
    let node: TreeNode
    let added: Bool
    let focused: Bool
    let playing: Bool
    let loading: Bool
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router
    @State private var tree = TreeModel.shared
    @State private var hover = false
    @State private var flashOn = false

    var body: some View {
        let t = library.track(id: node.tid)
        let root = node.parent == nil
        let color = TreeColors.color(node.i, library)
        HStack(spacing: 0) {
            Rectangle().fill(color).frame(width: root || focused ? 4 : 3).shadow(color: color, radius: root || focused ? 4 : 0)
            VStack(alignment: .leading, spacing: 1) {
                Text((playing ? "▶ " : "") + (t?.title ?? "?"))
                    .font(Typo.body(root ? 13 : 12, .semibold)).foregroundStyle(root ? Tokens.hi : Tokens.text).lineLimit(1)
                Text(t?.artist ?? "").font(Typo.body(11)).foregroundStyle(Tokens.muted).lineLimit(1)
                Text(meta(t)).font(Typo.mono(10)).foregroundStyle(Tokens.faint).lineLimit(1)
            }
            .padding(.leading, 8)
            Spacer(minLength: 4)
            VStack(spacing: 2) {
                cardButton(added ? "checkmark" : "plus", tip: added ? PLS.treeAddedTip : L("treeAdd"), on: added) {
                    TreeActions.toggleAdd(node, model: model)
                }
                .uiAnchor("tree.add.\(node.id)")
                if loading {
                    ProgressView().controlSize(.mini).frame(width: 22, height: 22)
                } else {
                    cardButton(node.open && !node.kids.isEmpty ? "chevron.left" : "chevron.right",
                               tip: node.open && !node.kids.isEmpty ? L("treeCollapse") : L("treeExpand"), on: false) {
                        if node.open && !node.kids.isEmpty { tree.collapse(node.id) }
                        else { Task { await tree.expand(node.id, library: library, api: model.api, toasts: toasts) } }
                    }
                    .uiAnchor("tree.expand.\(node.id)")
                }
            }
            .padding(.trailing, 5)
        }
        .frame(width: TreeState.cardW, height: root ? TreeState.rootH : TreeState.cardH)
        // No card: a left accent bar and a hairline under it; tinted only when focused, hovered or flashing.
        .background(flashOn ? Tokens.sign.opacity(0.22) : focused ? Tokens.sign.opacity(0.12) : hover ? Tokens.tint(0.04) : .clear)
        .overlay(alignment: .bottom) {
            Hairline(color: focused ? Tokens.tube.opacity(0.7) : root ? Tokens.sign.opacity(0.6) : Tokens.line)
        }
        .overlay(alignment: .topTrailing) {
            if hover {
                Button { tree.remove(node.id, title: t?.title ?? "", toasts: toasts) } label: {
                    Image(systemName: "xmark").font(.system(size: 8, weight: .bold)).foregroundStyle(Tokens.muted)
                        .frame(width: 16, height: 16).background(Circle().fill(Tokens.bg)).overlay(Circle().strokeBorder(Tokens.line))
                }
                .buttonStyle(.plain).offset(x: 6, y: -6).help(L("treeRemove"))
            }
        }
        .opacity(added ? 0.42 : 1)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .uiAnchor("tree.card.\(node.id)")
        .onTapGesture(count: 2) { router.go(.map, "track:\(node.i)") }
        .simultaneousGesture(TapGesture().onEnded { TreeActions.play(node, model: model) })
        .onDrag { TrackDrag.provider(ids: [node.tid]) }
        .help(L("treeCardTip"))
        .contextMenu {
            Button(added ? L("removeFromPl") : L("treeAdd")) { TreeActions.toggleAdd(node, model: model) }
            Button(L("treeMore")) { Task { await tree.expand(node.id, more: true, library: library, api: model.api, toasts: toasts) } }
            Divider()
            Button(PLS.playNext) { model.player.playNext([node.tid]) }
            Button(L("showOnMap")) { router.go(.map, "track:\(node.i)") }
            Divider()
            Button(L("treeRemove")) { tree.remove(node.id, title: t?.title ?? "", toasts: toasts) }
            Divider()
            MenuItemsView(items: TagsUI.shared.menuItems([node.tid], surface: "tree.card"))   // [tagui]
        }
        .onChange(of: tree.flashToken) { if tree.flash == node.id { runFlash() } }
    }

    func meta(_ t: Track?) -> String {
        guard let t else { return "" }
        return [t.bpm.map { "\($0) BPM" }, t.key, t.durationText].compactMap { $0 }.joined(separator: " · ")
    }

    func cardButton(_ symbol: String, tip: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 10, weight: .bold))
                .foregroundStyle(on ? Tokens.green : Tokens.muted)
                .frame(width: 22, height: 22).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(tip)
    }

    func runFlash() {
        Task { @MainActor in
            for _ in 0..<2 {
                withAnimation(.easeOut(duration: 0.18)) { flashOn = true }
                try? await Task.sleep(for: .milliseconds(260))
                withAnimation(.easeIn(duration: 0.18)) { flashOn = false }
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
    }
}

/// "＋ more like this" under an open node's last child.
struct MoreButton: View {
    let id: Int
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(ToastCenter.self) private var toasts
    @State private var hover = false
    var body: some View {
        Button { Task { await TreeModel.shared.expand(id, more: true, library: library, api: model.api, toasts: toasts) } } label: {
            // A ghost row (no dashed box): "+" and the label, lit on hover.
            HStack(spacing: 6) {
                Image(systemName: "plus").font(.system(size: 10, weight: .semibold))
                Text(L("treeMore").replacingOccurrences(of: "＋", with: "").trimmingCharacters(in: .whitespaces)).font(Typo.body(11))
                Spacer(minLength: 0)
            }
            .foregroundStyle(hover ? Tokens.tube : Tokens.muted)
            .padding(.leading, 10)
            .frame(width: TreeState.cardW, height: 24)
            .background(hover ? Tokens.tint(0.05) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help(L("treeBranchTip"))
    }
}

// MARK: - scroll / pinch

/// A real NSView behind the stage: catches scroll-wheel and pinch anywhere over the stage (cards included) through
/// a local event monitor, so trackpad panning and zooming are smooth and never scroll anything else.
struct StageEvents: NSViewRepresentable {
    let tree: TreeModel

    func makeNSView(context: Context) -> NSView {
        let v = CatcherView()
        v.tree = tree
        return v
    }
    func updateNSView(_ v: NSView, context: Context) { (v as? CatcherView)?.tree = tree }

    final class CatcherView: NSView {
        weak var tree: TreeModel?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { [weak self] e in
                guard let self, let tree = self.tree, e.window === self.window, self.takes(e.locationInWindow) else { return e }
                let p = self.convert(e.locationInWindow, from: nil)
                // SwiftUI coordinates: origin top-left.
                let sp = CGPoint(x: p.x, y: self.isFlipped ? p.y : self.bounds.height - p.y)
                MainActor.assumeIsolated {
                    if e.type == .magnify {
                        tree.zoom(by: 1 + Double(e.magnification), at: sp)
                    } else if e.modifierFlags.contains(.command) {
                        let dy = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
                        tree.zoom(by: exp(Double(dy) * 0.01), at: sp)
                    } else {
                        let k = e.hasPreciseScrollingDeltas ? 1.0 : 12.0
                        var dx = e.scrollingDeltaX * k, dy = e.scrollingDeltaY * k
                        if e.modifierFlags.contains(.shift) && dx == 0 { dx = dy; dy = 0 }
                        tree.pan(dx: Double(dx), dy: Double(dy))
                    }
                }
                return nil
            }
        }

        /// A scroll or pinch at this window point is the tree's. [r37] Tree is kept in the window, hidden, behind the other
        /// screens: hidden, it takes nothing. (It swallowed every scroll and pinch over the other screens here.)
        func takes(_ p: NSPoint) -> Bool { !isHiddenOrVeiled && bounds.contains(convert(p, from: nil)) }

        override func removeFromSuperview() {
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            super.removeFromSuperview()
        }
    }
}
