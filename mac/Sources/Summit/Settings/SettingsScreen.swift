import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings: Library database, Tags, Sound features, Library & devices (sync config), Phone sync,
/// Wi-Fi pairing, About. Route param = a section to scroll to: "database" | "tags" | "sound" | "library" | "devices" |
/// "phone" | "wifi" | "about".
struct SettingsScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router
    @State private var index = SettingsIndexModel()

    private func index(_ proxy: ScrollViewProxy) -> some View {
        SettingsIndexView(m: index) { e in
            DispatchQueue.main.async { withAnimation(Tokens.smooth) { proxy.scrollTo(e.section, anchor: .top) } }
            // A row inside a section exists only once its section is on screen (lazy).
            if let row = e.row { DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { withAnimation(Tokens.smooth) { proxy.scrollTo(row, anchor: .top) } } }
        }
    }

    var body: some View {
        let m = SyncModel.shared(api: app.api, toasts: app.toasts)
        GeometryReader { g in
            // The index sits in the free margin left of the centred column (full screen); a narrower window has none:
            // beside the column it pushed the column off centre.
            let room = g.size.width >= 960 + 2 * SettingsIndexView.width
            ScrollViewReader { proxy in
                ScrollView {
                    // [aksearch] Lazy: a show (unhide) lays out only the sections on screen, not all eight.
                    LazyVStack(alignment: .leading, spacing: 0) {
                        Color.clear.frame(maxWidth: .infinity).frame(height: 1).uiAnchor("settings.column")   // the column's width (tests)
                        section("database") { CoreSection() }
                        section("tags") { TagsSettingsSection() }   // [tagui] rename / recolor / move / merge / delete
                        section("sound") { MLSoundSection() }   // Native ML agent
                        section("audio") { AudioOutputSection() }   // [audioout] output device, layout, normal player
                        section("perform") { PerformFocusSection() }   // [mixfocus] what Perform shows while mixing
                        section("waveforms") { WaveDisplaySection() }   // [waveread] dim idle decks, waveform colours
                        section("library") { DevicesSection(m: m) }
                        section("phone") { PhoneSyncSection() }   // Native services agent
                        section("wifi") { LanPairingSection(m: m) }
                        section("about", last: true) { AboutSection() }
                    }
                    // [fixlib] A centred column up to 960 pt (QA: a 720 pt strip on the left left most of a full screen
                    // empty); wider than that, lines get too long to read.
                    .frame(maxWidth: 960, alignment: .leading)
                    .padding(.horizontal, Tokens.s8).padding(.vertical, Tokens.s6)
                    .frame(maxWidth: .infinity, alignment: .center)
                }
                .coordinateSpace(name: "settings")
                .onScreenShown { scroll(proxy, router.route.param) }   // [fixedlayout] kept alive: every revisit
                .onChange(of: router.route.param) { _, p in scroll(proxy, p) }
                .overlay(alignment: .topLeading) { if room { index(proxy) } }
            }
        }
        .background(Tokens.bg)
        .screenTask {   // [fixedlayout] only while shown (kept alive)
            m.start()
            // Pairing list / code refresh every 10 s while Settings is open.
            while !Task.isCancelled {
                await m.loadPhone()
                try? await Task.sleep(for: .seconds(10))
            }
        }
    }

    func scroll(_ proxy: ScrollViewProxy, _ p: String?) {
        guard let p, ["database", "tags", "sound", "audio", "perform", "waveforms", "library", "devices", "phone", "wifi", "about"].contains(p) else { return }
        if p == "devices" { DispatchQueue.main.async { proxy.scrollTo("library", anchor: .top) } }   // lazy: realise its section first
        DispatchQueue.main.async { withAnimation(Tokens.smooth) { proxy.scrollTo(p, anchor: .top) } }
        // "devices" sits inside the form, which appears once the settings have loaded: scroll again then.
        if p == "devices" { DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { withAnimation(Tokens.smooth) { proxy.scrollTo(p, anchor: .top) } } }
    }

    @ViewBuilder func section<C: View>(_ id: String, last: Bool = false, @ViewBuilder _ c: () -> C) -> some View {
        c().id(id).padding(.bottom, Tokens.s6)
            // Which section is being read: says so only when its top crosses the reading line (not on every frame).
            .background(GeometryReader { g in
                let on = g.frame(in: .named("settings")).minY < 120
                Color.clear.onChange(of: on, initial: true) { _, on in index.passed(id, on) }
            })
        if !last { Hairline().padding(.bottom, Tokens.s6) }
    }
}

// MARK: Library & devices

private struct DevicesSection: View {
    let m: SyncModel
    @Environment(AppModel.self) private var app
    @State private var form: SyncConfig?
    @State private var error: String?
    @State private var saved = false
    @State private var saving = false
    @State private var advanced = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(L("set.libraryTitle", en: "Library"))
            if !app.api.isLocal || m.availability == .forbidden {
                SyncNote(text: app.api.isLocal ? L("sy.desktopOnly") : SyncText.localOnlyTitle + ".")
            } else if form != nil {
                fields
            } else if let error = error ?? dbClosedMessage {
                // [fixlib] The library folder is known locally whatever happened to the device settings: show it,
                // then what went wrong and a way to try again (QA: only "Can't reach summit.invalid.", no retry).
                if let root = app.core.paths?.libraryRoot {
                    Field(L("set.libroot")) {
                        HStack(spacing: 6) {
                            Image(systemName: "lock").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                            SelectableLabel(text: SyncFmt.home(root), truncation: .byTruncatingMiddle)
                        }
                    }
                }
                HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                    SyncNote(text: L("set.loadFailed", en: "The device settings didn't load: {e}", ["e": error]), kind: .error)
                    FlatButton(L("set.retry", en: "Try again"), icon: "arrow.clockwise", compact: true) { Task { await load() } }
                        .fixedSize()
                        .uiAnchor("settings.devices.retry")
                }
            } else {
                SyncProgress(fraction: nil, height: 2)
            }
        }
        // Load when the library database is open (Settings can be the first screen at launch, before it is), and
        // again whenever it re-opens.
        .task(id: app.core.phase) { await load() }
    }

    /// The library database isn't open (and isn't opening): the device settings can't load. Derived, not stored, so
    /// the section shows it from its first frame.
    var dbClosedMessage: String? {
        switch app.core.phase {
        case .ready, .opening, .importing: return nil
        case .off, .failed: return SummitError.notReady.message
        }
    }

    func load() async {
        guard app.api.isLocal else { return }
        // Only once the database is open (.task(id:) runs again when it opens); until then dbClosedMessage / spinner.
        guard app.core.phase == .ready else { return }
        do { form = try await app.api.syncSettings(); error = nil } catch {
            if case .http(403, _)? = error as? SummitError { m.availability = .forbidden }
            self.error = error.summitMessage
        }
    }

    func bind<T>(_ kp: WritableKeyPath<SyncConfig, T>, _ def: T) -> Binding<T> {
        Binding(get: { form?[keyPath: kp] ?? def }, set: { form?[keyPath: kp] = $0 })
    }

    @ViewBuilder var fields: some View {
        let f = form!
        // Library: where the music is read from, and rekordbox's export.
        // Music library folder: read-only for Summit; device sync copies from here.
        Field(L("set.libroot"),
              hint: L("set.librootHint", en: "Summit only reads this folder (and the files in it): it never writes, moves or renames anything there.")) {
            HStack(spacing: Tokens.s2) {
                HStack(spacing: 6) {
                    Image(systemName: "lock").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    SelectableLabel(text: SyncFmt.home(f.library_root), truncation: .byTruncatingMiddle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                FlatButton(L("set.choose", en: "Choose…"), compact: true) { chooseFolder() }
                IconButton("folder", help: L("set.reveal", en: "Show in Finder")) {
                    let p = (f.library_root as NSString).expandingTildeInPath
                    NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: p)
                }
            }
        }
        Field(L("set.xml"), hint: L("set.using", ["p": SyncFmt.home(f.xml_resolved) .isEmpty ? "—" : SyncFmt.home(f.xml_resolved)])) {
            TextInput(placeholder: L("set.xmlPh"), text: bind(\.xml_path, nil).withDefault(""))
        }
        // Devices: their own section (QA P2-23), the expert-only path prefix under Advanced.
        Hairline().padding(.vertical, Tokens.s3)
        SyncHead(L("set.devicesOnly", en: "Devices")).id("devices")
        Text(L("set.devicesSub2", en: "The Garmin watch and the FiiO JM21's microSD card, for Sync."))
            .font(Typo.small).foregroundStyle(Tokens.muted)
        Field(L("set.fiioVol", en: "FiiO JM21 microSD card"),
              hint: L("set.fiioHint2", en: "Where the JM21's microSD card appears when it's in this Mac.")) {
            HStack(spacing: Tokens.s2) {
                TextInput(placeholder: "/Volumes/Untitled", text: bind(\.fiio_mount, ""))
                Menu {
                    if (f.volumes ?? []).isEmpty {
                        Text(L("set.noVolumes", en: "No card or USB drive is mounted"))
                    }
                    ForEach(f.volumes ?? [], id: \.path) { v in
                        Button("\(v.name) — \(v.fs ?? "")") { form?.fiio_mount = v.path }
                    }
                } label: { Text(L("set.pickVolume")) }
                .menuStyle(.borderlessButton).fixedSize()
            }
        }
        HStack(alignment: .top, spacing: Tokens.s6) {
            Field(L("set.bitrate")) {
                Picker("", selection: bind(\.garmin_bitrate, "320k")) {
                    ForEach(["320k", "256k", "192k", "128k"], id: \.self) { Text($0).tag($0) }
                }
                .labelsHidden().fixedSize()
            }
            Field(L("set.plline"), hint: L("set.pllineSub")) {
                Picker("", selection: bind(\.garmin_playlist_line, "garmin")) {
                    Text("0:/MUSIC/A0001.MP3 (Garmin Express)").tag("garmin")
                    Text("Music\\A0001.mp3").tag("Music\\{file}")
                    Text("Music/A0001.mp3").tag("Music/{file}")
                    Text("A0001.mp3").tag("{file}")
                }
                .labelsHidden().fixedSize()
            }
        }
        DisclosureGroup(isExpanded: $advanced) {
            VStack(alignment: .leading, spacing: Tokens.s3) {
                Field(L("set.android"), hint: L("set.androidHint", en: "The path the player uses for the card's Music folder inside playlists.")) {
                    TextInput(placeholder: "/storage/external_sd/Music", text: bind(\.fiio_android_root, ""))
                }
            }
            .padding(.top, Tokens.s2)
        } label: {
            Text(L("set.advanced", en: "Advanced")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
        }
        .tint(Tokens.muted)
        VStack(alignment: .leading, spacing: 3) {
            dep("libmtp", L("set.mtp"), ok: f.libmtp == true, fix: "brew install libmtp")
            dep("ffmpeg", L("set.ffmpeg"), ok: f.ffmpeg == true, fix: "brew install ffmpeg")
        }
        HStack(spacing: Tokens.s3) {
            FlatButton(L("save"), kind: .primary) { save() }.disabled(saving)
            if saved { Text(L("set.saved")).font(Typo.small).foregroundStyle(Tokens.green).transition(.opacity) }
        }
    }

    func dep(_ name: String, _ what: String, ok: Bool, fix: String) -> some View {
        HStack(spacing: 6) {
            Text("\(name) (\(what)):").font(Typo.small).foregroundStyle(Tokens.muted)
            SelectableLabel(text: ok ? "✓" : "✗ \(fix)", font: Typo.nsMono(11), color: NSColor(ok ? Tokens.green : Tokens.danger))
        }
    }

    func chooseFolder() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true; p.canChooseFiles = false; p.allowsMultipleSelection = false
        p.prompt = L("set.useFolder", en: "Use this folder")
        p.message = L("set.librootHint", en: "Summit only reads this folder (and the files in it): it never writes, moves or renames anything there.")
        if let r = form?.library_root { p.directoryURL = URL(fileURLWithPath: (r as NSString).expandingTildeInPath) }
        if p.runModal() == .OK, let u = p.url { form?.library_root = SyncFmt.home(u.path) }
    }

    func save() {
        guard let f = form else { return }
        saving = true
        let xml = (f.xml_path ?? "").trimmingCharacters(in: .whitespaces)
        let body: [String: JSONValue] = [
            "xml_path": xml.isEmpty ? .null : .string(xml),
            "library_root": .string(f.library_root.trimmingCharacters(in: .whitespaces)),
            "fiio_mount": .string(f.fiio_mount.trimmingCharacters(in: .whitespaces)),
            "fiio_android_root": .string(f.fiio_android_root.trimmingCharacters(in: .whitespaces)),
            "garmin_bitrate": .string(f.garmin_bitrate),
            "garmin_playlist_line": .string(f.garmin_playlist_line),
        ]
        Task {
            defer { saving = false }
            do {
                try await app.api.saveSyncSettings(body)
                withAnimation { saved = true }
                await load()
                // Sync re-reads config, playlists and devices.
                await m.loadConfig(); await m.loadLibrary(force: true); await m.loadDevices()
                try? await Task.sleep(for: .seconds(2.5))
                withAnimation { saved = false }
            } catch { app.toasts.error(error.summitMessage) }
        }
    }
}

private struct Field<C: View>: View {
    let title: String
    var hint: String? = nil
    let content: C
    init(_ title: String, hint: String? = nil, @ViewBuilder content: () -> C) { self.title = title; self.hint = hint; self.content = content() }
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
            content
            if let hint, !hint.isEmpty { Text(hint).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Flat text field: hairline underline, no box.
private struct TextInput: View {
    let placeholder: String
    @Binding var text: String
    @FocusState private var focus: Bool
    var body: some View {
        TextField(placeholder, text: $text)
            .textFieldStyle(.plain).font(Typo.mono(12)).foregroundStyle(Tokens.text)
            .padding(.vertical, 5)
            .focused($focus)
            .overlay(alignment: .bottom) { Rectangle().fill(focus ? Tokens.sign : Tokens.line).frame(height: 1) }
    }
}

private extension Binding where Value == String? {
    func withDefault(_ d: String) -> Binding<String> {
        Binding<String>(get: { wrappedValue ?? d }, set: { wrappedValue = $0 })
    }
}

// MARK: About

private struct AboutSection: View {
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("set.about"))
            SyncKV(key: L("set.app", en: "Summit for Mac"), value: appVersion).help(appVersionFull)
            // [changelog] the running release + a link to What's New
            HStack(alignment: .firstTextBaseline) {
                Text(L("set.release", en: "Release")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
                Spacer(minLength: Tokens.s4)
                Button { CLGWindow.shared.open() } label: {
                    Text(runningRelease.map { "Release \($0) · " + CLGStrings.menu } ?? CLGStrings.menu)
                        .font(Typo.body(12.5)).foregroundStyle(Tokens.sign)
                }
                .buttonStyle(.plain).tip(CLGStrings.menu)
            }
            .padding(.vertical, 5)
            .overlay(alignment: .top) { Hairline(color: Tokens.lineSoft) }
            SyncKV(key: L("set.library", en: "Library"),
                  value: L("set.libSize", ["n": SyncFmt.num(library.tracks.count), "p": playlists.playlists.count]))
            Text(L("set.shortcut")).font(Typo.small).foregroundStyle(Tokens.faint).padding(.top, Tokens.s3)
        }
    }

    var runningRelease: Int? { Self.running }   // [changelog]
    /// [aksearch] Parsed once (the changelog parse ran on every body: ~2 ms per Settings show).
    @MainActor private static let running: Int? = CLGSource.load().flatMap { CLGBuild.current.running(in: $0.releases)?.number }
    var appVersion: String { (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "dev" }
    var appVersionFull: String {
        let i = Bundle.main.infoDictionary
        return (i?["CFBundleShortVersionString"] as? String).map { v in "\(v) (\(i?["CFBundleVersion"] as? String ?? "dev"))" } ?? "dev"
    }
}

/// [swshell] Test probe: polls made by the Settings sections (`on` only while a test reads it).
@MainActor enum SettingsPolls {
    static var on = false
    static var counts: [String: Int] = [:]
    static func hit(_ what: String) { if on { counts[what, default: 0] += 1 } }
}

/// "0.1.22 (499af4f-dirty)" → "0.1.22": the build hash only in tooltips ("dirty" reads like an error; QA P3-36).
enum SettingsVersion {
    static func short(_ v: String) -> String {
        guard let r = v.range(of: " (") else { return v }
        return String(v[..<r.lowerBound])
    }
}
