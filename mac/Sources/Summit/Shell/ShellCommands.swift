import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [swshell] ⌘K: every command of the app in one searchable list. The menu bar is the source (so a new menu item is in
// the list by itself, with its shortcut), plus the screens' settings sections, playlists and the live switches that
// have no menu item. Type, ↑ ↓, ↩; Esc or a click outside closes. Nothing is built until it opens.

struct ShellCommand: Identifiable {
    let id: String
    let title: String
    let group: String
    var keys = ""
    /// Other words that find it.
    var also = ""
    var enabled = true
    /// Left out of the unfiltered list (playlists: there can be hundreds).
    var onlyWhenTyped = false
    let run: @MainActor () -> Void
}

@MainActor enum ShellCommands {
    static var liveGroup: String { L("cmd.g.live", en: "Live") }

    /// Items macOS adds to the menus by itself: not Summit's, and "Close All" one Return away is no good mid-set.
    static let systemAdded: Set<String> = ["closeAll:", "startDictation:", "orderFrontCharacterPalette:"]

    // MARK: the list

    static func all(menu: NSMenu?, model: AppModel) -> [ShellCommand] {
        fromMenu(menu) + extras(model)
    }

    private static let editing: Set<Selector> = [#selector(NSText.cut(_:)), #selector(NSText.copy(_:)), #selector(NSText.paste(_:)), #selector(NSText.selectAll(_:))]

    /// Validation, as when the menu opens. The Edit menu's by hand: macOS's own "Start Dictation…" in it waits 5 ms on
    /// the main thread, and neither it nor the text commands are in the list.
    static func validate(_ m: NSMenu) {
        guard m.autoenablesItems, m.delegate == nil, m.items.contains(where: { $0.action.map(editing.contains) ?? false }) else { m.update(); return }
        for i in m.items {
            guard let a = i.action, !editing.contains(a), !systemAdded.contains(NSStringFromSelector(a)) else { continue }
            i.isEnabled = allowed(i, a)
        }
    }
    private static func allowed(_ i: NSMenuItem, _ a: Selector) -> Bool {
        guard let t = NSApp.target(forAction: a, to: i.target, from: i) as AnyObject? else { return false }
        if let v = t as? NSMenuItemValidation { return v.validateMenuItem(i) }
        if let v = t as? NSUserInterfaceValidations { return v.validateUserInterfaceItem(i) }
        return true
    }

    /// Every item of the menu bar, once: title, menu name, shortcut, enabled as the menu would show it.
    static func fromMenu(_ menu: NSMenu?) -> [ShellCommand] {
        var out: [ShellCommand] = [], seen: Set<String> = []
        func walk(_ m: NSMenu, _ path: String) {
            validate(m)
            for i in m.items where !i.isSeparatorItem && !i.isHidden {
                if let sub = i.submenu {
                    if sub !== NSApp?.servicesMenu { walk(sub, path.isEmpty ? i.title : path + " › " + i.title) }
                    continue
                }
                guard let action = i.action, !editing.contains(action), i.title != ShellPaletteS.menu, i.title != GigCheckPanel.menu, i.title != TonightPanel.menu, !systemAdded.contains(i.action.map(NSStringFromSelector) ?? ""),
                      action != #selector(NSWindow.makeKeyAndOrderFront(_:)) else { continue }
                let title = i.title.split(separator: "\t").first.map(String.init) ?? i.title
                let id = path + "/" + title
                guard seen.insert(id).inserted else { continue }
                var keys = shortcut(i)
                if keys.isEmpty, let tab = i.attributedTitle?.string.split(separator: "\t"), tab.count == 2 { keys = String(tab[1]) }
                out.append(ShellCommand(id: id, title: title, group: path, keys: keys, enabled: i.isEnabled) { [weak i] in
                    if let i, let a = i.action { NSApp.sendAction(a, to: i.target, from: i) }
                })
            }
        }
        if let menu { walk(menu, "") }
        return out
    }

    /// "⌥⌘T", "⌘→" (Apple's order: ⌃ ⌥ ⇧ ⌘).
    static func shortcut(_ i: NSMenuItem) -> String {
        guard let c = i.keyEquivalent.unicodeScalars.first else { return "" }
        let m = i.keyEquivalentModifierMask
        var s = ""
        if m.contains(.control) { s += "⌃" }
        if m.contains(.option) { s += "⌥" }
        if m.contains(.shift) { s += "⇧" }
        if m.contains(.command) { s += "⌘" }
        switch Int(c.value) {
        case NSUpArrowFunctionKey: return s + "↑"
        case NSDownArrowFunctionKey: return s + "↓"
        case NSLeftArrowFunctionKey: return s + "←"
        case NSRightArrowFunctionKey: return s + "→"
        default: return s + i.keyEquivalent.uppercased()
        }
    }

    private static func extras(_ model: AppModel) -> [ShellCommand] {
        let r = model.router, perf = PerformModel.shared, light = LightModel.shared, rec = RecModel.shared
        let live = liveGroup, set = L("nav.settings"), lib = L("nav.library")
        func c(_ id: String, _ t: String, _ g: String, keys: String = "", _ also: String = "", _ run: @escaping @MainActor () -> Void) -> ShellCommand {
            ShellCommand(id: id, title: t, group: g, keys: keys, also: also, run: run)
        }
        var out = [
            c("live.set", TonightPanel.menu, live, "prepare playlist stems shows analyze missing files ready") { TonightPanel.shared.open(model) },
            c("live.gig", GigCheckPanel.menu, live, keys: "⇧⌘G", "ready preflight sound controller power disk") { GigCheckPanel.shared.open(model) },
            c("live.audio", perf.audioOn ? L("cmd.audioOff", en: "Stop Perform's Audio") : L("cmd.audioOn", en: "Start Perform's Audio"), live, "sound engine decks") {
                perf.audioOn ? perf.stopAudio() : perf.startAudio()
            },
            c("live.lights", light.isOn ? L("cmd.lightsOff", en: "Turn Lighting Off") : L("cmd.lightsOn", en: "Turn Lighting On"), live, "dmx lights rig") { light.toggle() },
            c("live.mode", LiveMode.shared.isOn ? L("cmd.liveOff", en: "Turn Live Mode Off") : L("cmd.liveOn", en: "Turn Live Mode On"), live, "gig awake sleep pause background") { LiveMode.shared.toggle() },
            c("live.rec", rec.isRecording ? L("cmd.recStop", en: "Stop Recording") : L("cmd.recStart", en: "Record the Mix"), live, "set mixtape") { rec.toggle() },
            c("help.layer", HelpLayer.shared.isOn ? L("cmd.helpOff", en: "Hide Help Labels") : L("cmd.helpOn", en: "Show Help Labels"), "Help", keys: "⌃⌥⇧D", "what is this explain") { HelpLayer.shared.toggle() },
            c("lib.rescan", L("cmd.rescan", en: "Look for New Music Files"), lib, "rescan scan folder import") { model.core.rescan() },
            c("lib.backup", L("cmd.backup", en: "Back Up the Library Database"), lib, "copy save") { model.core.backupIfDue(force: true) },
        ]
        for (p, t, also) in [("database", L("core.title", en: "Library database"), "analysis backup folder scan"),
                             ("tags", L("cmd.set.tags", en: "Tags"), "categories colors colors rename merge"),
                             ("sound", L("ml.title", en: "Sound features"), "vibe search map fingerprints"),
                             ("audio", AudioOutS.title, "sound device headphones speakers controller phones master"),
                             ("library", L("cmd.set.folder", en: "Music folder"), "library location"),
                             ("devices", L("set.devicesOnly", en: "Devices"), "garmin fiio watch card"),
                             ("phone", L("cmd.set.phone", en: "Phone sync"), "android streaming"),
                             ("wifi", L("cmd.set.wifi", en: "Pair a phone"), "android wifi code qr"),
                             ("about", L("set.about"), "version release")] {
            out.append(c("set." + p, t, set, also) { r.go(.settings, p) })
        }
        for p in model.playlists.playlists where p.kind != "folder" {
            var x = c("pl.\(p.id)", p.name, L("tab.playlists")) { r.go(.playlists, String(p.id)) }
            x.onlyWhenTyped = true
            out.append(x)
        }
        return out
    }

    // MARK: filtering (pure)

    /// How well `query` finds this command (nil: it doesn't). Every word must be in the title, the menu name or the
    /// other words; the start of the title beats the start of a word beats the middle of one.
    nonisolated static func score(title: String, group: String, also: String, query: [String]) -> Int? {
        let t = fold(title), words = split(t), g = fold(group), a = fold(also)
        var s = 0
        for (k, q) in query.enumerated() {
            if k == 0 && t.hasPrefix(q) { s += 100 } else if words.contains(where: { $0.hasPrefix(q) }) { s += 60 }
            else if t.contains(q) { s += 30 } else if split(a).contains(where: { $0.hasPrefix(q) }) { s += 20 }
            else if split(g).contains(where: { $0.hasPrefix(q) }) { s += 10 } else { return nil }
        }
        return s * 100 - min(t.count, 99)   // of two equal matches the shorter title is the closer one
    }
    nonisolated static func fold(_ s: String) -> String { s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil).lowercased() }
    nonisolated static func split(_ s: String) -> [String] { s.split { !$0.isLetter && !$0.isNumber }.map(String.init) }

    /// The rows for `query`: best match first; without one, the last used, then the menus in order.
    static func filter(_ all: [ShellCommand], query: String, recent: [String]) -> [ShellCommand] {
        let q = split(fold(query))
        if q.isEmpty {
            let used = recent.compactMap { id in all.first { $0.id == id } }
            let ids = Set(used.map(\.id))
            let rest = all.filter { !ids.contains($0.id) && !$0.onlyWhenTyped && $0.enabled }
            // What a set needs first; the app's own menu (About, Hide, Quit) last.
            return used + rest.filter { $0.group == liveGroup } + rest.filter { $0.group != liveGroup && !$0.id.hasPrefix("Summit/") } + rest.filter { $0.id.hasPrefix("Summit/") }
        }
        return all.enumerated().compactMap { i, c in score(title: c.title, group: c.group, also: c.also, query: q).map { (i, $0, c) } }
            .sorted { $0.1 != $1.1 ? $0.1 > $1.1 : $0.0 < $1.0 }.prefix(60).map(\.2)
    }
}

@MainActor enum ShellPaletteS {
    static var menu: String { L("cmd.menu", en: "All Commands…") }
    static var prompt: String { L("cmd.prompt", en: "Type what you want to do") }
    static var hint: String { L("cmd.hint", en: "↑↓ move · ↩ run · Esc close · keys on the right work without this list") }
    static func search(_ q: String) -> String { L("cmd.search", en: "Search your music for “{q}”", ["q": q]) }
}

@MainActor @Observable final class ShellPaletteModel {
    @ObservationIgnored var all: [ShellCommand] = [] { didSet { refilter() } }
    @ObservationIgnored var recent: [String] = []
    @ObservationIgnored var searchMusic: (String) -> Void = { _ in }
    var query = "" { didSet { if query != oldValue { cursor = 0; refilter() } } }
    var cursor = 0
    private(set) var rows: [ShellCommand] = []
    /// Rows made so far (the build ahead makes a few at a time).
    @ObservationIgnored var limit = Int.max { didSet { if limit != oldValue { refilter() } } }
    /// How much of the view exists (the build ahead adds a part at a time): 0 frame, 1 icon, 2 field, 3 hint, 4 list.
    var stage = 4
    /// Counts openings (the view focuses its field on each).
    var opened = 0
    /// Empty query, no commands: ready to be filled.
    func reset() { all = []; if !query.isEmpty { query = "" }; cursor = 0 }

    private func refilter() {
        var r = ShellCommands.filter(all, query: query, recent: recent)
        let q = query.trimmingCharacters(in: .whitespaces)
        if !q.isEmpty {   // always a way on: the same words as a music search
            r.append(ShellCommand(id: "search", title: ShellPaletteS.search(q), group: L("nav.search"), keys: "") { [searchMusic] in searchMusic(q) })
        }
        rows = limit < r.count ? Array(r.prefix(limit)) : r
    }
    /// ↑ ↓ (wraps).
    func move(_ d: Int) { if !rows.isEmpty { cursor = (cursor + d + rows.count) % rows.count } }
}

/// A small panel over the window in use: closes on Esc, on a click outside, and when it has run something.
@MainActor final class ShellPanelHost: NSObject, NSWindowDelegate {
    private(set) var panel: PalettePanel?
    private var monitor: Any?
    private var key: (UInt16) -> Bool = { _ in false }
    private var closed: () -> Void = {}
    var isOpen: Bool { panel != nil }

    func open<V: View>(_ v: V, size: CGSize, over window: NSWindow?, onKey: @escaping (UInt16) -> Bool = { _ in false }, onClose: @escaping () -> Void = {}) {
        show(make(v, size: size), size: size, over: window, onKey: onKey, onClose: onClose)
    }

    /// The panel with its content, not shown.
    func make<V: View>(_ v: V, size: CGSize) -> PalettePanel {
        let p = Self.window(size: size)
        let host = NSHostingView(rootView: v)
        host.sizingOptions = []
        p.contentView = host
        return p
    }
    static func window(size: CGSize) -> PalettePanel {
        let p = PalettePanel(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        p.isFloatingPanel = true
        p.level = .floating
        p.collectionBehavior = [.fullScreenAuxiliary, .moveToActiveSpace]
        p.backgroundColor = .clear
        p.isOpaque = false
        p.hasShadow = true
        p.animationBehavior = .none
        p.appearance = NSAppearance(named: .darkAqua)
        p.isReleasedWhenClosed = false
        return p
    }

    func show(_ p: PalettePanel, size: CGSize, over window: NSWindow?, onKey: @escaping (UInt16) -> Bool, onClose: @escaping () -> Void) {
        close()
        key = onKey; closed = onClose
        p.delegate = self
        p.onCancel = { [weak self] in self?.close() }
        p.alphaValue = window?.alphaValue ?? 1   // UI tests host windows invisibly: so is the panel
        if let f = window?.frame { p.setFrameOrigin(NSPoint(x: (f.midX - size.width / 2).rounded(), y: (f.maxY - 120 - size.height).rounded())) } else { p.center() }
        panel = p
        p.makeKeyAndOrderFront(nil)
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, let p = self.panel, e.window === p,
                  e.modifierFlags.intersection([.command, .option, .control]).isEmpty else { return e }
            return self.handle(e.keyCode) ? nil : e
        }
    }
    /// A key in the panel (true = handled). Tests call it directly.
    func handle(_ code: UInt16) -> Bool {
        if code == 53 { close(); return true }
        return key(code)
    }
    func close() {
        guard let p = panel else { return }
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil; panel = nil; key = { _ in false }
        p.orderOut(nil)
        let c = closed; closed = {}
        c()
    }
    func windowDidResignKey(_ n: Notification) { if (n.object as? NSWindow) === panel, NSApp.isActive { close() } }
}

@MainActor final class ShellPalette {
    static let shared = ShellPalette()
    let host = ShellPanelHost()
    private(set) var model: ShellPaletteModel?
    static let recentKey = "cmd.recent"

    func toggle(_ app: AppModel) { host.isOpen ? host.close() : open(app) }

    /// Built once (in small idle steps after launch, or by the first ⌘K) and kept: opening only fills it. A new window
    /// and view each time took 10 ms, 41 ms the first time.
    private var spare: (panel: PalettePanel, m: ShellPaletteModel)?

    private var half: (panel: PalettePanel?, view: NSHostingView<ShellPaletteView>?, m: ShellPaletteModel)?

    /// The next part of the build: the window, the view, the view in the window.
    private func buildPart() {
        guard spare == nil else { return }
        if half == nil { half = (nil, nil, ShellPaletteModel()); half!.m.stage = 0; half!.panel = ShellPanelHost.window(size: ShellPaletteView.size); return }
        if half!.view == nil {
            let v = NSHostingView(rootView: ShellPaletteView(m: half!.m, run: { [weak self] in self?.run($0) }))
            v.sizingOptions = []
            half!.view = v
            return
        }
        half!.panel!.contentView = half!.view
        spare = (half!.panel!, half!.m)
        half = nil
    }
    private func ready() -> (panel: PalettePanel, m: ShellPaletteModel) {
        while spare == nil { buildPart() }
        return spare!
    }
    /// The build ahead, one named piece per `Prewarm` step (each under its 4 ms): the window, the view, its parts, the
    /// menus, the commands, a row at a time, the field's editor.
    func warmSteps(_ app: AppModel) -> [(String, @MainActor () -> Void)] {
        guard spare == nil else { return [] }
        func part(_ name: String, _ body: @escaping @MainActor (ShellPalette, ShellPaletteModel) -> Void) -> (String, @MainActor () -> Void) {
            ("command list " + name, { [weak self] in
                guard let self, !self.host.isOpen, let s = self.spare else { return }   // opened meanwhile: complete already
                body(self, s.m)
                s.panel.contentView?.layoutSubtreeIfNeeded()
            })
        }
        var out: [(String, @MainActor () -> Void)] = ["window", "view", "view in window"].map { n in
            ("command list " + n, { [weak self] in if let self, !self.host.isOpen { self.buildPart() } })
        }
        out += [part("first layout") { _, _ in }, part("icon") { _, m in m.stage = 1 }, part("field") { _, m in m.stage = 2 },
                part("hint") { _, m in m.stage = 3 }, part("list") { _, m in m.limit = 0; m.stage = 4 }]
        // Reading a menu the first time is what costs (7 ms for the whole bar at once).
        for i in NSApp.mainMenu?.items ?? [] {
            guard let sub = i.submenu else { continue }
            out.append(part("menu " + i.title) { _, _ in _ = ShellCommands.fromMenu(sub) })
        }
        out.append(part("commands") { [weak app] _, m in if let app { Self.fill(m, app) } })
        for n in 1...14 { out.append(part("row \(n)") { _, m in m.limit = n }) }
        out.append(part("field editor") { p, _ in p.warmField(focus: false) })
        out.append(part("field focus") { p, _ in p.warmField(focus: true) })
        return out
    }
    /// The field takes the focus once, unseen, so that the first opening finds its editor made.
    private func warmField(focus: Bool) {
        func find(_ v: NSView) -> NSTextField? { (v as? NSTextField).flatMap { $0.isEditable ? $0 : nil } ?? v.subviews.lazy.compactMap(find).first }
        guard let p = spare?.panel, let f = p.contentView.flatMap(find) else { return }
        guard focus else { _ = p.fieldEditor(true, for: f); return }
        p.makeFirstResponder(f)
        p.makeFirstResponder(nil)
    }
    /// Queues them, each queueing the next.
    func warm(_ app: AppModel) {
        // `app` weak: steps still queued must not keep a closed window's model.
        Prewarm.idle("command list parts") { [weak self, weak app] in
            if let self, let app { Self.queue(self.warmSteps(app)[...]) }
            return false
        }
    }
    private static func queue(_ steps: ArraySlice<(String, @MainActor () -> Void)>) {
        guard let (name, body) = steps.first else { return }
        Prewarm.idle(name) { body(); queue(steps.dropFirst()); return false }
    }

    func open(_ app: AppModel, over window: NSWindow? = nil) {
        let (p, m) = ready()
        Self.fill(m, app)
        m.stage = 4
        m.limit = .max
        m.opened += 1
        model = m
        host.show(p, size: ShellPaletteView.size, over: window ?? NSApp.keyWindow ?? app.window,
                  onKey: { [weak self, weak m] k in
                      guard let self, let m else { return false }
                      switch k {
                      case 125: m.move(1)
                      case 126: m.move(-1)
                      case 36, 76: if m.rows.indices.contains(m.cursor) { self.run(m.rows[m.cursor]) }
                      default: return false
                      }
                      return true
                  }, onClose: { [weak self] in self?.model = nil })
    }

    static func makeModel(_ app: AppModel) -> ShellPaletteModel {
        let m = ShellPaletteModel()
        fill(m, app)
        return m
    }
    private static func fill(_ m: ShellPaletteModel, _ app: AppModel) {
        m.reset()
        m.recent = LibPrefs.object(recentKey) as? [String] ?? []
        m.searchMusic = { (ShellWindows.shared?.activeRouter ?? app.router).search($0) }
        m.all = ShellCommands.all(menu: NSApp.mainMenu, model: app)
    }

    /// Closes first: the command then acts on the window that was in use, not on this panel.
    func run(_ c: ShellCommand) {
        guard c.enabled else { return }
        if c.id != "search" {
            let r = [c.id] + (LibPrefs.object(Self.recentKey) as? [String] ?? []).filter { $0 != c.id }
            LibPrefs.set(Array(r.prefix(5)), Self.recentKey)
        }
        host.close()
        ShellRunLoop.next { c.run() }
    }
}

struct ShellPaletteView: View {
    static let size = CGSize(width: 600, height: 480), rowH: CGFloat = 30, chrome: CGFloat = 48 + 28 + 2 + 2 * Tokens.s1
    /// As tall as its rows, up to `size`.
    static func height(rows: Int) -> CGFloat { min(size.height, chrome + CGFloat(max(1, rows)) * rowH) }
    @Bindable var m: ShellPaletteModel
    let run: (ShellCommand) -> Void
    @FocusState private var focus: Bool

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                if m.stage > 0 { Image(systemName: "command").font(.system(size: 13, weight: .medium)).foregroundStyle(Tokens.sign) }
                if m.stage > 1 { TextField(ShellPaletteS.prompt, text: $m.query).textFieldStyle(.plain).font(Typo.body(15)).foregroundStyle(Tokens.hi).focused($focus) } else { Spacer() }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 48)
            Hairline()
            if m.stage > 3 { ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 0) { ForEach(Array(m.rows.enumerated()), id: \.element.id) { i, c in row(c, i) } }.padding(.vertical, Tokens.s1)
                }
                .onChange(of: m.cursor) { _, i in if m.rows.indices.contains(i) { proxy.scrollTo(m.rows[i].id) } }
            } } else { Spacer() }
            Hairline()
            Text(m.stage > 2 ? ShellPaletteS.hint : "").font(Typo.small).foregroundStyle(Tokens.faint)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Tokens.s4).frame(height: 28)
        }
        .frame(width: Self.size.width, height: Self.height(rows: m.rows.count))
        .background(Tokens.menuBg).background(Tokens.bg)   // solid: nothing of the screen shows through the text
        .overlay(RoundedRectangle(cornerRadius: Tokens.radiusLarge).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radiusLarge))
        .onAppear { focus = true }
        .onChange(of: m.opened) { focus = true }
        .uiAnchor("cmd.palette")
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)   // the panel is see-through below it
    }

    private func row(_ c: ShellCommand, _ i: Int) -> some View {
        HStack(spacing: Tokens.s3) {
            Text(c.title).font(Typo.body(13)).foregroundStyle(c.enabled ? Tokens.text : Tokens.faint).lineLimit(1)
            Text(c.group).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
            Spacer(minLength: Tokens.s2)
            Text(c.keys).font(Typo.mono(12)).foregroundStyle(Tokens.muted)
        }
        .padding(.horizontal, Tokens.s4).frame(height: Self.rowH)
        .background(i == m.cursor ? Tokens.selection : .clear)
        .contentShape(Rectangle())
        .onTapGesture { m.cursor = i; run(c) }
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isButton)
    }
}
