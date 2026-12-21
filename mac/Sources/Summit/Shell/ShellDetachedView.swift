import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// [akshell] A detached window's content in AppKit: the slim bar (a small hosting view: name, full screen, back to
/// the main window; hidden in full screen), a hairline, and the screen in the same AppKit screen host as the main
/// window (`ShellMainView`: kept screens by isHidden, registered AppKit screens with no SwiftUI ancestor). The
/// visualizer window hosts its stage directly. Toasts and the track sheet follow the active window, as before.
@MainActor final class ShellDetachedView: NSView {
    private let entry: ShellWindowEntry
    private let model: AppModel
    private let bar: KeptHostingView
    private let line = NSView()
    private let main = ShellMainView()
    private var visual: KeptHostingView?
    private let toastHost: ToastHostingView
    private let sheetHost: KeptHostingView
    private var loops: [ShellObservation] = []
    private var barShown = true
    override var isFlipped: Bool { true }

    init(entry: ShellWindowEntry, model: AppModel) {
        self.entry = entry
        self.model = model
        let env = ShellEnvironment(model: model, router: entry.router)
        bar = KeptHostingView(rootView: AnyView(ShellDetachedBar(entry: entry).modifier(env)))
        toastHost = ToastHostingView(rootView: AnyView(EmptyView()))
        sheetHost = KeptHostingView(rootView: AnyView(ShellDetachedSheet(entry: entry, model: model)))
        super.init(frame: NSRect(x: 0, y: 0, width: 900, height: 600))
        wantsLayer = true
        layer?.backgroundColor = NSTokens.bg.cgColor
        toastHost.rootView = AnyView(ShellDetachedToasts(entry: entry, model: model, frameSink: { [weak toastHost] r in toastHost?.toastFrame = r }))
        for h in [bar, toastHost, sheetHost] as [NSHostingView<AnyView>] { h.sizingOptions = []; h.safeAreaRegions = [] }
        line.wantsLayer = true
        line.layer?.backgroundColor = NSTokens.line.cgColor
        addSubview(sheetHost)
        sheetHost.frame = .zero
        switch entry.kind {
        case .screen:
            main.model = model
            main.router = entry.router
            main.detached = true
            addSubview(main)
            let r = entry.router
            loops.append(ShellObservation(read: { [model] in _ = r.screen; _ = model.library.state.isLoaded }, apply: { [weak self] in self?.main.update() }))
        case .visualizer:
            let v = KeptHostingView(rootView: AnyView(ShellVisualizer().modifier(env)))
            v.sizingOptions = []; v.safeAreaRegions = []
            visual = v
            addSubview(v)
        }
        [bar, line, toastHost].forEach(addSubview)
        loops.append(ShellObservation(read: { _ = entry.isFullScreen }, apply: { [weak self] in
            guard let self else { return }
            self.barShown = !entry.isFullScreen
            self.bar.isHidden = !self.barShown
            self.line.isHidden = !self.barShown
            self.needsLayout = true
        }))
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        let W = bounds.width, H = bounds.height
        let px = 1 / (window?.backingScaleFactor ?? 2)
        var y: CGFloat = 0
        if barShown {
            bar.frame = CGRect(x: 0, y: 0, width: W, height: 38)
            line.frame = CGRect(x: 0, y: 38, width: W, height: px)
            y = 38 + px
        }
        let content = CGRect(x: 0, y: y, width: W, height: max(0, H - y))
        if main.superview != nil, main.frame != content { main.frame = content; main.update() }
        if let visual, visual.frame != content { visual.frame = content }
        toastHost.frame = bounds
    }
}

private struct ShellDetachedToasts: View {
    let entry: ShellWindowEntry
    let model: AppModel
    let frameSink: (CGRect) -> Void
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Group { if ShellWindows.shared?.activeID == entry.id { ToastOverlay(center: model.toasts, onToastFrame: frameSink) } }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct ShellDetachedSheet: View {
    let entry: ShellWindowEntry
    let model: AppModel
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Color.clear.frame(width: 0, height: 0)
            .sheet(isPresented: Binding(get: { model.trackInfoIndex != nil && ShellWindows.shared?.activeID == entry.id },
                                        set: { if !$0 { model.trackInfoIndex = nil } })) {
                if let i = model.trackInfoIndex { TrackInfoSheet(index: i).environment(model).environment(\.artCache, model.art) }
            }
    }
}
