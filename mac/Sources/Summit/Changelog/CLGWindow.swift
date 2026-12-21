import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [changelog] The What's New window (Help › What's New in Summit…, Settings › About, the update toast).

enum CLGStrings {
    @MainActor static var menu: String { L("clg.menu", en: "What's New in Summit…") }
    @MainActor static var title: String { L("clg.title", en: "What's New") }
    @MainActor static func count(_ n: Int) -> String { L("clg.count", en: "{n} releases · newest first", ["n": n]) }
    @MainActor static var search: String { L("clg.search", en: "Filter the notes") }
    @MainActor static var running: String { L("clg.running", en: "You're running this") }
    @MainActor static var help: String {
        L("clg.help", en: "Type to filter the notes by any word · Esc clears the filter, then closes · the release you're running is marked")
    }
    @MainActor static var noMatch: String { L("clg.noMatch", en: "No notes match") }
    @MainActor static var noMatchMsg: String { L("clg.noMatchMsg", en: "Try another word, or clear the filter.") }
    @MainActor static var clear: String { L("clg.clear", en: "Clear Filter") }
    @MainActor static var missing: String { L("clg.missing", en: "No release notes in this build") }
    @MainActor static var missingMsg: String {
        L("clg.missingMsg", en: "CHANGELOG.md wasn't found in the app or the source folder.")
    }
    @MainActor static func updated(_ n: Int) -> String { L("clg.updated", en: "Updated to Release {n}", ["n": n]) }
    @MainActor static var see: String { L("clg.see", en: "See what's new") }
}

@MainActor @Observable
final class CLGViewModel {
    var releases: [CLGRelease]
    var found: Bool
    var running: CLGRelease?
    var query = ""

    init(build: CLGBuild = .current) {
        let f = CLGSource.load()
        releases = f?.releases ?? []
        found = f != nil
        running = build.running(in: releases)
    }

    var visible: [(CLGRelease, [CLGBullet])] {
        releases.compactMap { r in
            let b = r.filtered(query)
            return b.isEmpty ? nil : (r, b)
        }
    }
}

@MainActor
final class CLGWindow: NSObject, NSWindowDelegate {
    static let shared = CLGWindow()
    private var window: NSWindow?
    private var model: CLGViewModel?
    private var monitor: Any?

    func open() {
        if let w = window { w.makeKeyAndOrderFront(nil); return }
        let m = CLGViewModel()
        CLGSeen(defaults: .standard).markSeen(m.running?.number)
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
                         styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView], backing: .buffered, defer: false)
        w.title = CLGStrings.title
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.backgroundColor = NSTokens.bg
        w.appearance = NSAppearance(named: .darkAqua)
        w.minSize = NSSize(width: 560, height: 420)
        w.isReleasedWhenClosed = false
        w.tabbingMode = .disallowed
        let host = NSHostingView(rootView: CLGView(model: m))
        host.sizingOptions = []
        w.contentView = host
        w.center()
        w.setFrameAutosaveName("summit.changelog")
        w.delegate = self
        window = w; model = m
        // Esc: clears the filter first, then closes (also while typing in the filter field).
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, let w = self.window, e.window === w, e.keyCode == 53,
                  e.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty else { return e }
            if let m = self.model, !m.query.isEmpty { m.query = "" } else { w.performClose(nil) }
            return nil
        }
        w.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ n: Notification) {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        let w = window
        window = nil; model = nil
        DispatchQueue.main.async { w?.contentView = nil }
    }

    /// First launch on a newer release: "Updated to Release N · See what's new" (once per release).
    static func announceIfUpdated(_ toasts: ToastCenter, build: CLGBuild = .current, defaults: UserDefaults = .standard) {
        guard let releases = CLGSource.load()?.releases, let r = build.running(in: releases) else { return }
        let seen = CLGSeen(defaults: defaults)
        guard seen.claim(r.number) else { return }
        toast(toasts, release: r.number)
    }

    static func toast(_ toasts: ToastCenter, release n: Int) {
        toasts.show(CLGStrings.updated(n), action: CLGStrings.see, seconds: 14) { CLGWindow.shared.open() }
    }
}

struct CLGView: View {
    @Bindable var model: CLGViewModel
    @State private var searchFocus = SearchFocus()   // [aksearch] NativeSearchField
    @State private var width: CGFloat = 900
    private var help: HelpLayer { HelpLayer.shared }

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            content
        }
        .background(Tokens.bg)
        .onAppear { DispatchQueue.main.async { searchFocus.focus() } }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(alignment: .center, spacing: Tokens.s4) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(CLGStrings.title).titleStyle(17)
                    if model.found {
                        Text(CLGStrings.count(model.releases.count)).font(Typo.small).foregroundStyle(Tokens.muted)
                    }
                }
                Spacer(minLength: Tokens.s4)
                NativeSearchField(CLGStrings.search, text: $model.query, focus: searchFocus)
                    .frame(maxWidth: 280)
            }
            HelpHint(CLGStrings.help)
        }
        .padding(.horizontal, Tokens.s8)
        .padding(.top, 38)   // below the traffic lights (full-size content view)
        .padding(.bottom, Tokens.s4)
        .frame(maxWidth: 980)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private var content: some View {
        if !model.found || model.releases.isEmpty {
            EmptyState(CLGStrings.missing, symbol: "doc.text", message: CLGStrings.missingMsg)
        } else {
            let rows = model.visible
            if rows.isEmpty {
                EmptyState(CLGStrings.noMatch, symbol: "magnifyingglass", message: CLGStrings.noMatchMsg,
                           actionTitle: CLGStrings.clear) { model.query = "" }
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.element.0.id) { i, row in
                            if i > 0 { Hairline(color: Tokens.lineSoft) }
                            CLGReleaseRow(release: row.0, bullets: row.1, running: row.0.number == model.running?.number,
                                          query: model.query, wide: width >= 820)
                        }
                    }
                    .padding(.horizontal, Tokens.s8)
                    .padding(.bottom, Tokens.s8)
                    .frame(maxWidth: 980)
                    .frame(maxWidth: .infinity)
                }
                .scrollIndicators(.automatic)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            }
        }
    }
}

struct CLGReleaseRow: View {
    let release: CLGRelease
    let bullets: [CLGBullet]
    let running: Bool
    let query: String
    /// Two columns (meta | notes) when the window is wide enough; stacked otherwise.
    var wide = true

    var body: some View {
        Group {
            if wide {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.s6) {
                    meta.frame(width: 150, alignment: .leading)
                    notes.frame(maxWidth: .infinity, alignment: .leading)
                }
            } else {
                VStack(alignment: .leading, spacing: Tokens.s3) { meta; notes }
            }
        }
        .padding(.vertical, Tokens.s6)
    }

    private var meta: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(verbatim: "Release \(release.number)").font(Typo.label(14)).textCase(.uppercase).tracking(1.6)
                .foregroundStyle(running ? Tokens.hi : Tokens.tube)
            HStack(spacing: 6) {
                if !release.date.isEmpty { Text(release.date).font(Typo.mono(11)).foregroundStyle(Tokens.muted) }
                if !release.commit.isEmpty { Text(release.commit).font(.system(size: 10.5, design: .monospaced)).foregroundStyle(Tokens.faint) }
            }
            if running {
                HStack(spacing: 5) {
                    Circle().fill(Tokens.green).frame(width: 5, height: 5).shadow(color: Tokens.green.opacity(0.8), radius: 3)
                    Text(CLGStrings.running).labelStyle(9.5, color: Tokens.green, tracking: 1.0)
                }
                .padding(.top, 2)
            }
        }
    }

    private var notes: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(bullets) { b in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Rectangle().fill(Tokens.sign).frame(width: 4, height: 4).offset(y: -3)
                    Text(CLGRender.attributed(b.markdown, query: query))
                        .font(Typo.body(13)).foregroundStyle(Tokens.text).lineSpacing(3)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
        }
    }
}

/// Inline Markdown → styled text: bold leads bright semibold, `code` monospaced cyan, filter matches highlighted.
enum CLGRender {
    static func attributed(_ md: String, query: String) -> AttributedString {
        var a = (try? AttributedString(markdown: md, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(md)
        for run in a.runs {
            let intent = run.inlinePresentationIntent ?? []
            if intent.contains(.code) {
                a[run.range].font = .system(size: 12, design: .monospaced)
                a[run.range].foregroundColor = Tokens.cyan
                a[run.range].backgroundColor = Tokens.tint(0.06)
            } else if intent.contains(.stronglyEmphasized) {
                a[run.range].font = Typo.body(13, .semibold)
                a[run.range].foregroundColor = Tokens.hi
            } else if intent.contains(.emphasized) {
                a[run.range].font = Typo.body(13).italic()
            }
            a[run.range].inlinePresentationIntent = nil
        }
        for w in query.split(whereSeparator: \.isWhitespace) {
            var from = a.startIndex
            while from < a.endIndex, let r = a[from...].range(of: String(w), options: [.caseInsensitive, .diacriticInsensitive]) {
                a[r].backgroundColor = Tokens.sign.opacity(0.38)
                a[r].foregroundColor = Tokens.hi
                from = r.upperBound
            }
        }
        return a
    }
}
