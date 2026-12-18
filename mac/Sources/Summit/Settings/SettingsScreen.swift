import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings: Appearance (language), Summit service, Library & devices (sync config), Wi-Fi sync (pairing), About.
/// Route param = a section to scroll to: "look" | "service" | "library" | "devices" | "wifi" | "about".
struct SettingsScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router

    var body: some View {
        let m = SyncModel.shared(api: app.api, toasts: app.toasts)
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    section("look") { AppearanceSection() }
                    section("database") { CoreSection() }
                    section("sound") { MLSoundSection() }   // Native ML agent
                    section("service") { ServiceSection() }
                    section("library") { DevicesSection(m: m) }
                    section("phone") { PhoneSyncSection() }   // Native services agent
                    section("wifi") {
                        if app.api.isLocal && m.availability != .forbidden { LanPairingSection(m: m) }
                        else {
                            VStack(alignment: .leading) {
                                SyncHead(L("set.wifi"))
                                SyncNote(text: SyncText.localOnlyTitle + ".")
                            }
                        }
                    }
                    section("about", last: true) { AboutSection() }
                }
                .frame(maxWidth: 720, alignment: .leading)
                .padding(.horizontal, Tokens.s8).padding(.vertical, Tokens.s6)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onAppear { scroll(proxy, router.route.param) }
            .onChange(of: router.route.param) { _, p in scroll(proxy, p) }
        }
        .background(Tokens.bg)
        .task {
            m.start()
            // Pairing list / code refresh every 10 s while Settings is open.
            while !Task.isCancelled {
                if app.api.isLocal { await m.loadPhone() }
                try? await Task.sleep(for: .seconds(10))
            }
        }
    }

    func scroll(_ proxy: ScrollViewProxy, _ p: String?) {
        guard let p, ["look", "database", "service", "library", "devices", "phone", "wifi", "about"].contains(p) else { return }
        DispatchQueue.main.async { withAnimation(Tokens.smooth) { proxy.scrollTo(p, anchor: .top) } }
        // "devices" sits inside the form, which appears once the settings have loaded: scroll again then.
        if p == "devices" { DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { withAnimation(Tokens.smooth) { proxy.scrollTo(p, anchor: .top) } } }
    }

    @ViewBuilder func section<C: View>(_ id: String, last: Bool = false, @ViewBuilder _ c: () -> C) -> some View {
        c().id(id).padding(.bottom, Tokens.s6)
        if !last { Hairline().padding(.bottom, Tokens.s6) }
    }
}

// MARK: Appearance

private struct AppearanceSection: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("set.appearance"))
            SyncOption(L("set.lang"), subtitle: L("set.langSub")) {
                Segmented(selection: Binding(get: { Localizer.shared.lang }, set: { Localizer.shared.lang = $0 }),
                          options: Lang.allCases.map { ($0, $0.label) }, compact: true)
                    .fixedSize()
            }
        }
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
            SyncHead(L("set.libraryTitle", en: "Library", ja: "ライブラリ"))
            if !app.api.isLocal || m.availability == .forbidden {
                SyncNote(text: app.api.isLocal ? L("sy.desktopOnly") : SyncText.localOnlyTitle + ".")
            } else if form != nil {
                fields
            } else if let error {
                SyncNote(text: error, kind: .error)
            } else {
                SyncProgress(fraction: nil, height: 2)
            }
        }
        .task { await load() }
    }

    func load() async {
        guard app.api.isLocal else { return }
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
              hint: L("set.librootHint", en: "Summit only reads this folder (and the files in it): it never writes, moves or renames anything there.",
                      ja: "Summit はこのフォルダ（とその中のファイル）を読むだけで、書き込み・移動・名前の変更は一切しません。")) {
            HStack(spacing: Tokens.s2) {
                HStack(spacing: 6) {
                    Image(systemName: "lock").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    Text(SyncFmt.home(f.library_root)).font(Typo.mono(12)).foregroundStyle(Tokens.text).lineLimit(1).truncationMode(.middle)
                        .textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                FlatButton(L("set.choose", en: "Choose…", ja: "選択…"), compact: true) { chooseFolder() }
                IconButton("folder", help: L("set.reveal", en: "Show in Finder", ja: "Finder で表示")) {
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
        SyncHead(L("set.devicesOnly", en: "Devices", ja: "デバイス")).id("devices")
        Text(L("set.devicesSub2", en: "The Garmin watch and the FiiO JM21's microSD card, for Sync.", ja: "同期で使う Garmin ウォッチと FiiO JM21 の microSD カード。"))
            .font(Typo.small).foregroundStyle(Tokens.muted)
        Field(L("set.fiioVol", en: "FiiO JM21 microSD card", ja: "FiiO JM21 の microSD カード"),
              hint: L("set.fiioHint2", en: "Where the JM21's microSD card appears when it's in this Mac.", ja: "JM21 の microSD カードをこの Mac に挿したときの場所。")) {
            HStack(spacing: Tokens.s2) {
                TextInput(placeholder: "/Volumes/Untitled", text: bind(\.fiio_mount, ""))
                Menu {
                    if (f.volumes ?? []).isEmpty {
                        Text(L("set.noVolumes", en: "No card or USB drive is mounted", ja: "カードや USB ドライブがマウントされていません"))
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
                Field(L("set.android"), hint: L("set.androidHint", en: "The path the player uses for the card's Music folder inside playlists.", ja: "プレイリスト内でプレーヤーがカードの Music フォルダを指すパス。")) {
                    TextInput(placeholder: "/storage/external_sd/Music", text: bind(\.fiio_android_root, ""))
                }
            }
            .padding(.top, Tokens.s2)
        } label: {
            Text(L("set.advanced", en: "Advanced", ja: "詳細設定")).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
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
            Text(ok ? "✓" : "✗ \(fix)").font(Typo.mono(11)).foregroundStyle(ok ? Tokens.green : Tokens.danger).textSelection(.enabled)
        }
    }

    func chooseFolder() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true; p.canChooseFiles = false; p.allowsMultipleSelection = false
        p.prompt = L("set.useFolder", en: "Use this folder", ja: "このフォルダを使う")
        p.message = L("set.librootHint", en: "Summit only reads this folder (and the files in it): it never writes, moves or renames anything there.",
                      ja: "Summit はこのフォルダ（とその中のファイル）を読むだけで、書き込み・移動・名前の変更は一切しません。")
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
    @Environment(ServerMonitor.self) private var server
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("set.about"))
            SyncKV(key: L("set.app", en: "Summit for Mac", ja: "Summit for Mac"), value: appVersion).help(appVersionFull)
            SyncKV(key: L("set.server"), value: SettingsVersion.short(serverVersion)).help(serverVersion)
            SyncKV(key: L("set.library", en: "Library", ja: "ライブラリ"),
                  value: L("set.libSize", ["n": SyncFmt.num(library.tracks.count), "p": playlists.playlists.count]))
            SyncKV(key: "rekordbox", value: rekordbox)
            Text(L("set.shortcut")).font(Typo.small).foregroundStyle(Tokens.faint).padding(.top, Tokens.s3)
        }
    }

    var appVersion: String { (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "dev" }
    var appVersionFull: String {
        let i = Bundle.main.infoDictionary
        return (i?["CFBundleShortVersionString"] as? String).map { v in "\(v) (\(i?["CFBundleVersion"] as? String ?? "dev"))" } ?? "dev"
    }
    var serverVersion: String { if case .online(let v) = server.status { return v }; return "—" }
    var rekordbox: String {
        guard let rb = library.rekordbox else { return "—" }
        if (rb.imported ?? 0) > 0 {
            return L("rbStatus", ["n": SyncFmt.num(rb.matched), "p": rb.playlists ?? 0, "a": rb.exported.map { Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .omitted) } ?? "—"])
        }
        return L("rbNone", ["p": rb.path ?? ""])
    }
}

/// "0.1.22 (499af4f-dirty)" → "0.1.22": the build hash only in tooltips ("dirty" reads like an error; QA P3-36).
enum SettingsVersion {
    static func short(_ v: String) -> String {
        guard let r = v.range(of: " (") else { return v }
        return String(v[..<r.lowerBound])
    }
}
