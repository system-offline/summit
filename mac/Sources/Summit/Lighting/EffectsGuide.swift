import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [guide] The effects guide (Help › Effects Guide…, the Generate sheet's "What each effect does", the Ideas chips'
// right-click, the timeline's why line): what each effect looks like on the rig, what in the music triggers it,
// which setting turns it on or off, how often it shows up in your shows. One data file,
// perform/lighting/guide/effects.json (copied into the app's Resources/EffectsGuide by bundle.sh), also makes
// perform/LIGHTING_EFFECTS_GUIDE.md; perform/lighting/tests/effects_guide.rs keeps it complete.

enum EGStrings {
    @MainActor static var menu: String { L("eg.menu", en: "Effects Guide…") }
    @MainActor static var title: String { L("eg.title", en: "Effects Guide") }
    @MainActor static var link: String { L("eg.link", en: "What each effect does") }
    @MainActor static var linkHelp: String { L("eg.link.h", en: "Open the Effects Guide: what each effect looks like, what triggers it and which setting controls it") }
    @MainActor static var about: String { L("eg.about", en: "Right-click: what this effect does") }
    @MainActor static var clickAbout: String { L("eg.clickAbout", en: "Click: what this effect does (Effects Guide)") }
    @MainActor static var open1: String { L("eg.open1", en: "What Does This Do?") }
    @MainActor static var search: String { L("eg.search", en: "Filter: effect, setting or word") }
    @MainActor static func count(_ n: Int) -> String { L("eg.count", en: "{n} effects and settings", ["n": n]) }
    @MainActor static var help: String {
        L("eg.help", en: "Each strip shows 16 moments of the rig, left to right then the second row: the 5 bars (16 segments) above the 10 wedges · type to filter · Esc clears, then closes")
    }
    @MainActor static var looks: String { L("eg.looks", en: "On the rig") }
    @MainActor static var triggers: String { L("eg.triggers", en: "What triggers it") }
    @MainActor static var controls: String { L("eg.controls", en: "How you control it") }
    @MainActor static var interactions: String { L("eg.inter", en: "Interactions") }
    @MainActor static var shows: String { L("eg.shows", en: "In your shows") }
    @MainActor static var optIn: String { L("eg.optin", en: "Opt-in: Auto never picks it; add it with + in the Ideas row") }
    @MainActor static var all: String { L("eg.all", en: "All") }
    @MainActor static var noMatch: String { L("eg.noMatch", en: "Nothing matches") }
    @MainActor static var missing: String { L("eg.missing", en: "The effects guide isn't in this build (perform/lighting/guide/effects.json).") }
    @MainActor static func seen(_ n: Int, _ of: Int) -> String {
        L("eg.seen", en: "In {n} of {of} generated shows ({p} %).", ["n": n, "of": of, "p": of > 0 ? Int((100 * Double(n) / Double(of)).rounded()) : 0])
    }
}

struct EGGuide: Decodable, Sendable {
    struct Section: Decodable, Sendable, Identifiable, Equatable { var id: String; var title: String; var intro: String = "" }
    struct Code: Decodable, Sendable, Equatable { var kind: String; var key: String }
    struct Entry: Decodable, Sendable, Identifiable, Equatable {
        var id: String
        var section: String
        var name: String
        var code: Code
        var summary: String
        var looks: String = ""
        var triggers: [String] = []
        var controls: [String] = []
        var interactions: [String] = []
        var opt_in: Bool = false
        var tally: [String] = []

        enum K: String, CodingKey { case id, section, name, code, summary, looks, triggers, controls, interactions, opt_in, tally }
        init(from d: Decoder) throws {
            let c = try d.container(keyedBy: K.self)
            id = try c.decode(String.self, forKey: .id); section = try c.decode(String.self, forKey: .section)
            name = try c.decode(String.self, forKey: .name); code = try c.decode(Code.self, forKey: .code)
            summary = try c.decode(String.self, forKey: .summary)
            looks = try c.decodeIfPresent(String.self, forKey: .looks) ?? ""
            triggers = try c.decodeIfPresent([String].self, forKey: .triggers) ?? []
            controls = try c.decodeIfPresent([String].self, forKey: .controls) ?? []
            interactions = try c.decodeIfPresent([String].self, forKey: .interactions) ?? []
            opt_in = try c.decodeIfPresent(Bool.self, forKey: .opt_in) ?? false
            tally = try c.decodeIfPresent([String].self, forKey: .tally) ?? []
        }

        func matches(_ q: String) -> Bool {
            let q = q.trimmingCharacters(in: .whitespaces).lowercased()
            if q.isEmpty { return true }
            let hay = ([name, summary, looks, code.key] + triggers + controls + interactions).joined(separator: " ").lowercased()
            return q.split(separator: " ").allSatisfy { hay.contains($0) }
        }
    }
    struct Tally: Decodable, Sendable { var date: String = ""; var shows: Int = 0; var counts: [String: Int] = [:] }

    var sections: [Section]
    var entries: [Entry]
    var tally = Tally()
    /// The folder the data came from (strips/ sits next to effects.json).
    var dir: URL?

    enum K: String, CodingKey { case sections, entries }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: K.self)
        sections = try c.decode([Section].self, forKey: .sections)
        entries = try c.decode([Entry].self, forKey: .entries)
    }

    /// The entry documenting a code id ("motif_family" / "chase", "idea" / "freeze", …).
    func entry(kind: String, key: String) -> Entry? { entries.first { $0.code.kind == kind && $0.code.key == key } }

    /// The entry for a show block lane id: "motion_comet" → the Comet move, else the idea of that id.
    func entry(block: String) -> Entry? {
        if block.hasPrefix("motion_") { return entry(kind: "motion_move", key: String(block.dropFirst(7))) }
        return entry(kind: "idea", key: block) ?? entry(kind: "block", key: block)
    }

    /// The entry for a motif id ("chase/linear", "pulse/centre_out"): its family.
    func entry(motif: String) -> Entry? {
        entry(kind: "motif_family", key: String(motif.split(separator: "/").first ?? ""))
    }

    func strip(_ e: Entry) -> URL? {
        guard let u = dir?.appendingPathComponent("strips/\(e.id).png"), FileManager.default.fileExists(atPath: u.path) else { return nil }
        return u
    }
}

/// Where the guide comes from: the app bundle's Resources/EffectsGuide, or (swift run / snap.sh) the repo's.
enum EGSource {
    static var repoDir: URL {
        // Sources/Summit/Lighting/EffectsGuide.swift → repo root
        var u = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { u.deleteLastPathComponent() }
        return u.appendingPathComponent("perform/lighting/guide")
    }

    static func candidates(bundle: Bundle = .main) -> [URL] {
        var out: [URL] = []
        if let r = bundle.resourceURL { out.append(r.appendingPathComponent("EffectsGuide")) }
        out.append(repoDir)
        return out
    }

    @MainActor static var shared: EGGuide? = load()

    static func load(bundle: Bundle = .main) -> EGGuide? {
        for d in candidates(bundle: bundle) {
            guard let data = try? Data(contentsOf: d.appendingPathComponent("effects.json")),
                  var g = try? JSONDecoder().decode(EGGuide.self, from: data) else { continue }
            g.dir = d
            if let t = try? Data(contentsOf: d.appendingPathComponent("tally.json")),
               let tally = try? JSONDecoder().decode(EGGuide.Tally.self, from: t) { g.tally = tally }
            return g
        }
        return nil
    }
}

@MainActor @Observable
final class EGViewModel {
    let guide: EGGuide?
    var query = ""
    /// nil = every section.
    var section: String?
    /// The entry to scroll to (and mark) when opened from a link.
    var focus: String?

    init(focus: String? = nil) {
        guide = EGSource.shared
        self.focus = focus
    }

    var visible: [(EGGuide.Section, [EGGuide.Entry])] {
        guard let g = guide else { return [] }
        return g.sections.filter { section == nil || $0.id == section }.compactMap { s in
            let es = g.entries.filter { $0.section == s.id && $0.matches(query) }
            return es.isEmpty ? nil : (s, es)
        }
    }
}

@MainActor
final class EGWindow: NSObject, NSWindowDelegate {
    static let shared = EGWindow()
    private var window: NSWindow?
    private var model: EGViewModel?
    private var monitor: Any?

    /// Open the guide (at an entry, if given: its id).
    func open(entry: String? = nil) {
        if let w = window, let m = model {
            if let entry { m.query = ""; m.section = nil; m.focus = entry }
            w.makeKeyAndOrderFront(nil); return
        }
        let m = EGViewModel(focus: entry)
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1060, height: 760),
                         styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView], backing: .buffered, defer: false)
        w.title = EGStrings.title
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.backgroundColor = NSTokens.bg
        w.appearance = NSAppearance(named: .darkAqua)
        w.minSize = NSSize(width: 720, height: 460)
        w.isReleasedWhenClosed = false
        w.tabbingMode = .disallowed
        let host = NSHostingView(rootView: EGView(model: m))
        host.sizingOptions = []
        w.contentView = host
        w.center()
        w.setFrameAutosaveName("summit.effectsguide")
        // never larger than the screen it opens on (1512×945 full screen)
        if let vf = (w.screen ?? NSScreen.main)?.visibleFrame, w.frame.height > vf.height || w.frame.width > vf.width {
            w.setFrame(NSRect(x: vf.minX, y: vf.minY, width: min(w.frame.width, vf.width), height: min(w.frame.height, vf.height)), display: false)
            w.center()
        }
        w.delegate = self
        window = w; model = m
        // Esc: clears the filter first, then closes (also while typing in the filter field).
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, let w = self.window, e.window === w, e.keyCode == 53,
                  e.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty else { return e }
            if let m = self.model, !m.query.isEmpty || m.section != nil { m.query = ""; m.section = nil } else { w.performClose(nil) }
            return nil
        }
        w.makeKeyAndOrderFront(nil)
    }

    /// Open at the entry documenting a code id; the whole guide when there is none.
    func open(kind: String, key: String) { open(entry: EGSource.shared?.entry(kind: kind, key: key)?.id) }

    func windowWillClose(_ n: Notification) {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        let w = window
        window = nil; model = nil
        DispatchQueue.main.async { w?.contentView = nil }
    }
}

/// A small flat "?" link that opens the guide (at an entry).
struct EGLink: View {
    var entry: String?
    var label: String?
    init(_ entry: String? = nil, label: String? = nil) { self.entry = entry; self.label = label }
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Button { EGWindow.shared.open(entry: entry) } label: {
            if let label {
                HStack(spacing: 3) {
                    Image(systemName: "questionmark.circle").font(.system(size: 10))
                    Text(label).font(Typo.small)
                }
                .foregroundStyle(Tokens.tube)
            } else {
                Image(systemName: "questionmark.circle").font(.system(size: 10.5)).foregroundStyle(Tokens.faint)
            }
        }
        .buttonStyle(.plain)
        .fixedSize()
        .help(EGStrings.linkHelp)
        .accessibilityLabel(EGStrings.link)
    }
}

struct EGView: View {
    @Bindable var model: EGViewModel
    @State private var searchFocus = SearchFocus()   // [aksearch] NativeSearchField

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            header
            Hairline()
            if model.guide == nil {
                Text(EGStrings.missing).font(Typo.small).foregroundStyle(Tokens.muted).padding(Tokens.s8)
                Spacer(minLength: 0)
            } else {
                HStack(alignment: .top, spacing: 0) {
                    sidebar.frame(width: 210)
                    Rectangle().fill(Tokens.line).frame(width: 0.5)
                    content
                }
            }
        }
        .background(Tokens.bg)
        .onAppear { if model.focus == nil { DispatchQueue.main.async { searchFocus.focus() } } }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(alignment: .center, spacing: Tokens.s4) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(EGStrings.title).titleStyle(17)
                    if let g = model.guide {
                        Text(EGStrings.count(g.entries.count)).font(Typo.small).foregroundStyle(Tokens.muted)
                    }
                }
                Spacer(minLength: Tokens.s4)
                NativeSearchField(EGStrings.search, text: $model.query, focus: searchFocus).frame(maxWidth: 300)
            }
            HelpHint(EGStrings.help)
        }
        .padding(.horizontal, Tokens.s8)
        .padding(.top, 30).padding(.bottom, Tokens.s4)
    }

    private var sidebar: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                sideButton(nil, EGStrings.all)
                ForEach(model.guide?.sections ?? []) { s in sideButton(s.id, s.title) }
            }
            .padding(.vertical, Tokens.s4).padding(.horizontal, Tokens.s3)
        }
    }

    private func sideButton(_ id: String?, _ title: String) -> some View {
        let on = model.section == id
        return Button { model.section = id } label: {
            Text(title).font(Typo.body(12, on ? .semibold : .regular)).foregroundStyle(on ? Tokens.hi : Tokens.muted)
                .lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 4).padding(.horizontal, 6)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.tube).frame(width: 2) } }
    }

    private var content: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    let v = model.visible
                    if v.isEmpty {
                        Text(EGStrings.noMatch).font(Typo.small).foregroundStyle(Tokens.muted).padding(Tokens.s8)
                    }
                    ForEach(v, id: \.0.id) { s, es in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(s.title).titleStyle(15)
                            if !s.intro.isEmpty {
                                Text(s.intro).font(Typo.body(12)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        .padding(.horizontal, Tokens.s8).padding(.top, Tokens.s6).padding(.bottom, Tokens.s3)
                        ForEach(es) { e in
                            Hairline()
                            EGEntryView(entry: e, guide: model.guide!, marked: model.focus == e.id).id(e.id)
                        }
                    }
                }
                .padding(.bottom, Tokens.s8)
            }
            .onAppear { scroll(proxy) }
            .onChange(of: model.focus) { _, _ in scroll(proxy) }
        }
    }

    private func scroll(_ proxy: ScrollViewProxy) {
        guard let f = model.focus else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { proxy.scrollTo(f, anchor: .top) }
    }
}

struct EGEntryView: View {
    let entry: EGGuide.Entry
    let guide: EGGuide
    var marked = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                Text(entry.name).font(Typo.body(14, .semibold)).foregroundStyle(marked ? Tokens.tube : Tokens.hi)
                if entry.opt_in {
                    Text(L("eg.optin.w", en: "opt-in")).font(Typo.label(9)).foregroundStyle(Tokens.muted)
                        .help(EGStrings.optIn)
                }
                Spacer(minLength: 0)
                if let n = guide.tally.counts[entry.id], !entry.tally.isEmpty, guide.tally.shows > 0 {
                    Text(EGStrings.seen(n, guide.tally.shows)).font(Typo.small).foregroundStyle(Tokens.faint)
                        .help(L("eg.seen.h", en: "Generated shows saved on {d} (SoundSwitch imports not counted)", ["d": guide.tally.date]))
                }
            }
            Text(entry.summary).font(Typo.body(12)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
            if let u = guide.strip(entry), let img = NSImage(contentsOf: u) {
                Image(nsImage: img).resizable().interpolation(.none).aspectRatio(contentMode: .fit)
                    .frame(maxWidth: min(img.size.width, 720), alignment: .leading)
                    .padding(.vertical, 2)
                    .accessibilityLabel(entry.name)
            }
            if !entry.looks.isEmpty { para(EGStrings.looks, entry.looks) }
            list(EGStrings.triggers, entry.triggers)
            list(EGStrings.controls, entry.controls)
            list(EGStrings.interactions, entry.interactions)
        }
        .padding(.horizontal, Tokens.s8).padding(.vertical, Tokens.s4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) { if marked { Rectangle().fill(Tokens.tube).frame(width: 2) } }
    }

    private func para(_ h: String, _ t: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(h).labelStyle(9.5)
            Text(t).font(Typo.body(12)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private func list(_ h: String, _ items: [String]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                Text(h).labelStyle(9.5)
                ForEach(Array(items.enumerated()), id: \.offset) { _, x in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text("·").font(Typo.body(12)).foregroundStyle(Tokens.faint)
                        Text(x).font(Typo.body(12)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }
}
