import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Lighting: master switch, output, live controls and status on top; the 3D stage with the selected track's show
/// timeline ("why" view) on the left; the Shows panel (every track's show state, import, generate) on the right.
struct LightScreen: View {
    @Environment(AppModel.self) private var app
    @State private var demo: VizDemoSource = {
        let d = VizDemoSource()
        if LightModel.isSnapshot { d.frozenTime = 12 }   // deterministic snapshots (and t - t0 stays ≥ 0)
        return d
    }()
    private var m: LightModel { LightModel.shared }

    var body: some View {
        GeometryReader { geo in
            let narrow = geo.size.width < 1000
            VStack(spacing: 0) {
                LightControlBar(narrow: narrow)
                Hairline()
                if let e = m.lastError {
                    HStack(spacing: Tokens.s2) {
                        Image(systemName: "exclamationmark.triangle").foregroundStyle(Tokens.danger)
                        Text(e).font(Typo.small).foregroundStyle(Tokens.text).lineLimit(2)
                        Spacer()
                    }
                    .padding(.horizontal, Tokens.s4).padding(.vertical, 6)
                    Hairline()
                }
                HStack(spacing: 0) {
                    VStack(spacing: 0) {
                        stage
                            .frame(maxHeight: .infinity)
                        Hairline()
                        LightTimeline(compact: geo.size.height < 560)
                            .frame(height: geo.size.height < 560 ? 132 : 196)
                        Hairline()
                        LightStatusLine(narrow: narrow)
                    }
                    .frame(maxWidth: .infinity)
                    Hairline(.vertical)
                    LightShowsPanel(narrow: narrow)
                        .frame(width: narrow ? 290 : 380)
                }
            }
        }
        .background(Tokens.bg)
        .sheet(isPresented: Binding(get: { m.sheetIDs != nil }, set: { if !$0 { m.sheetIDs = nil } })) {
            LightGenerateSheet(ids: m.sheetIDs ?? [])
                .environment(app)
        }
        .onAppear {
            m.attach(app)
            m.screenAppeared()
            if LightModel.isSnapshot { snapshotSetup() }
        }
        .onDisappear { m.screenDisappeared() }
    }

    /// Snapshot / test hooks from `--param`, comma-separated: `on`, `sel:<id>`, `gen:<id>`, `import`, `sheet:<id>`.
    private func snapshotSetup() {
        guard let p = app.router.route.param else { return }
        for part in p.split(separator: ",").map(String.init) {
            if part == "on" { m.turnOn() }
            else if part == "import" { m.importSoundSwitch() }
            else if part.hasPrefix("sel:") { m.selectedID = String(part.dropFirst(4)) }
            else if part.hasPrefix("gen:") { m.generate([String(part.dropFirst(4))]) }
            else if part.hasPrefix("sheet:") { m.sheetIDs = [String(part.dropFirst(6))] }
            else if part.hasPrefix("deck:") {
                let id = String(part.dropFirst(5))
                PerformModel.shared.attach(api: app.api, library: app.library, playlists: app.playlists, player: app.player,
                                           toasts: app.toasts, undo: app.undoManager)
                PerformModel.shared.load(id, deck: 0)
            }
        }
    }

    @ViewBuilder private var stage: some View {
        ZStack(alignment: .topLeading) {
            VizStageScreen(source: m.liveSource ?? demo, offscreen: LightModel.isSnapshot,
                           snapshotTime: LightModel.isSnapshot ? 12 : nil, showStats: m.isOn)
                .id(m.isOn)   // a new canvas when switching demo ↔ live
            if !m.isOn {
                HStack(spacing: 6) {
                    Text(L("light.preview", en: "Preview", ja: "プレビュー")).labelStyle(9.5, color: Tokens.ink, tracking: 1.5)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Tokens.tube)
                    Text(L("light.preview.msg", en: "Demo animation. Turn Lighting on to see your real show.",
                           ja: "デモ表示です。照明をオンにすると実際のショーが表示されます。"))
                        .font(Typo.small).foregroundStyle(Tokens.text)
                        .shadow(color: .black, radius: 3)
                }
                .padding(.top, 38 + Tokens.s2).padding(.leading, Tokens.s3)
                .allowsHitTesting(false)
            }
        }
    }
}

// MARK: - control bar

/// On/off, output, blackout, master dimmer, follow mode, autoloop.
struct LightControlBar: View {
    var narrow: Bool
    private var m: LightModel { LightModel.shared }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Toggle(isOn: Binding(get: { m.isOn || m.starting }, set: { $0 ? m.turnOn() : m.turnOff() })) {
                    Text(L("nav.lighting", en: "Lighting", ja: "照明")).labelStyle(11, color: m.isOn ? Tokens.hi : Tokens.muted)
                }
                .toggleStyle(.switch).tint(Tokens.sign).controlSize(.small)
                .fixedSize()
                .help(L("light.power.help", en: "Turn lighting on or off. Off = nothing runs (no thread, no output). On starts Perform's engine: lights follow its decks.",
                        ja: "照明のオン／オフ。オフの間は何も動きません。オンにするとパフォームのエンジンが起動し、照明がデッキに連動します。"))
                Text(m.isOn ? L("light.on", en: "On · following the Perform decks", ja: "オン・パフォームのデッキに連動")
                            : L("light.off", en: "Off · costs nothing", ja: "オフ・負荷なし"))
                    .font(Typo.small).foregroundStyle(m.isOn ? Tokens.green : Tokens.faint).lineLimit(1)
                    .layoutPriority(-1)
                Spacer(minLength: Tokens.s2)
                LightOutputMenu()
            }
            .frame(height: 40)
            Hairline(color: Tokens.lineSoft)
            HStack(spacing: Tokens.s3) {
                Button { m.setBlackout(!m.blackout) } label: {
                    Label(L("light.blackout", en: "Blackout", ja: "ブラックアウト"), systemImage: "moon.fill")
                }
                .buttonStyle(FlatButtonStyle(m.blackout ? .danger : .outline, active: m.blackout, compact: true))
                .fixedSize()
                .help(L("light.blackout.help", en: "All lights dark until you press it again", ja: "もう一度押すまで全灯を消します"))
                HStack(spacing: Tokens.s2) {
                    Text(L("light.master", en: "Master", ja: "マスター")).labelStyle(10).fixedSize()
                    Slider(value: Binding(get: { m.master }, set: { m.setMaster($0) }), in: 0...1)
                        .controlSize(.small).tint(Tokens.sign)
                        .frame(minWidth: 70, maxWidth: 160)
                    Text("\(Int((m.master * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                        .frame(width: 34, alignment: .trailing)
                }
                .help(L("light.master.help", en: "Master dimmer for every fixture", ja: "全フィクスチャのマスター調光"))
                Hairline(.vertical).frame(height: 16)
                Text(L("light.follow", en: "Follow", ja: "連動")).labelStyle(10).fixedSize()
                Segmented(selection: Binding(get: { m.followMaster }, set: { m.setFollowMaster($0) }),
                          options: [(false, L("light.follow.mix", en: "Crossfader", ja: "クロスフェーダー")),
                                    (true, L("light.follow.master", en: "Master deck", ja: "マスターデッキ"))],
                          compact: true)
                    .fixedSize()
                    .help(L("light.follow.help", en: "Crossfader: both decks' shows blend like the audio. Master deck: only the louder deck drives the lights.",
                            ja: "クロスフェーダー：両デッキのショーを音と同じように混ぜます。マスターデッキ：大きい方のデッキだけが照明を動かします。"))
                if !narrow {
                    Hairline(.vertical).frame(height: 16)
                    autoloopMenu
                }
                Spacer(minLength: 0)
            }
            .frame(height: 36)
        }
        .padding(.horizontal, Tokens.s4)
    }

    private var autoloopMenu: some View {
        Menu {
            Button { m.setAutoloop(nil) } label: { Text(L("light.autoloop.off", en: "Dark", ja: "消灯") + (m.autoloop == nil ? "  ✓" : "")) }
            Divider()
            ForEach(m.autoloops, id: \.self) { a in
                Button { m.setAutoloop(a) } label: { Text(LightNames.autoloop(a) + (m.autoloop == a ? "  ✓" : "")) }
            }
        } label: {
            Text(L("light.autoloop", en: "Without a show: {a}", ja: "ショーなしの曲：{a}",
                   ["a": m.autoloop.map(LightNames.autoloop) ?? L("light.autoloop.off", en: "Dark", ja: "消灯")]))
                .font(Typo.small)
        }
        .menuStyle(.borderlessButton).fixedSize()
        .help(L("light.autoloop.help", en: "What tracks without a light show get: a beat-locked autoloop, or dark",
                ja: "ライトショーのない曲：ビートに合わせた自動ループ、または消灯"))
    }
}

/// Output picker. Real hardware appears only as an explicit choice, with its detection status; nothing is opened
/// until the user picks it (and Lighting is on).
struct LightOutputMenu: View {
    private var m: LightModel { LightModel.shared }

    var body: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.output", en: "Output", ja: "出力")).labelStyle(10).fixedSize()
            Menu {
                Button { m.setOutput(.none) } label: { item(L("light.out.none", en: "None (preview only)", ja: "なし（プレビューのみ）"), m.output == .none) }
                Button { m.setOutput(.artNet("127.0.0.1")) } label: {
                    item(L("light.out.artnet", en: "Art-Net → this Mac (LightViz)", ja: "Art-Net → この Mac（LightViz）"), m.output == .artNet("127.0.0.1"))
                }
                Divider()
                Section(L("light.out.controlOne", en: "SoundSwitch Control One", ja: "SoundSwitch Control One")) {
                    if m.controlOnes.isEmpty {
                        Text(L("light.out.c1.none", en: "Not connected: plug it in via USB and quit SoundSwitch", ja: "未接続：USB で接続し、SoundSwitch を終了してください"))
                    }
                    ForEach(m.controlOnes, id: \.location_id) { d in
                        Button { m.setOutput(.controlOne(d.serial)) } label: {
                            item("\(d.model)\(d.serial.map { " · \($0)" } ?? "")", m.output == .controlOne(d.serial))
                        }
                    }
                }
                Section(L("light.out.enttec", en: "Enttec DMX USB Pro", ja: "Enttec DMX USB Pro")) {
                    if m.serialPorts.isEmpty {
                        Text(L("light.out.enttec.none", en: "No USB-DMX adapter found", ja: "USB-DMX アダプタが見つかりません"))
                    }
                    ForEach(m.serialPorts, id: \.self) { p in
                        Button { m.setOutput(.enttec(p)) } label: { item(p, m.output == .enttec(p)) }
                    }
                }
            } label: {
                Text(outputTitle).font(Typo.body(12, .medium))
            }
            .menuStyle(.borderlessButton).fixedSize()
            .help(outputHelp)
            Circle().fill(dotColor).frame(width: 7, height: 7).shadow(color: dotColor, radius: 3).help(outputHelp)
            controlOneState
        }
        .onAppear { m.refreshDevices() }
    }

    private func item(_ t: String, _ on: Bool) -> Text { Text(t + (on ? "  ✓" : "")) }

    private var outputTitle: String { LightNames.output(m.output) }

    private var dotColor: Color {
        if m.output == .none { return Tokens.faint }
        if !m.isOn { return Tokens.faint }
        if m.outputError != nil { return Tokens.danger }
        return m.outputOK ? Tokens.green : Tokens.tube
    }

    private var outputHelp: String {
        if let e = m.outputError { return e }
        if m.output == .none { return L("light.out.help.none", en: "No DMX is sent. Pick an output to drive real lights or LightViz.", ja: "DMX は送信されません。実機や LightViz を動かすには出力を選んでください。") }
        if !m.isOn { return L("light.out.help.off", en: "Opens when Lighting is turned on.", ja: "照明をオンにすると開きます。") }
        return m.outputOK ? L("light.out.help.ok", en: "Sending DMX", ja: "DMX 送信中") : L("light.out.help.wait", en: "Connecting…", ja: "接続中…")
    }

    /// Control One detection, always visible (never auto-selected).
    @ViewBuilder private var controlOneState: some View {
        let found = !m.controlOnes.isEmpty
        let inUse: Bool = { if case .controlOne = m.output { return true }; return false }()
        HStack(spacing: 4) {
            Image(systemName: "cable.connector").font(.system(size: 10)).foregroundStyle(found ? Tokens.green : Tokens.faint)
            Text(found ? (inUse ? L("light.c1.inuse", en: "Control One in use", ja: "Control One 使用中")
                                : L("light.c1.found", en: "Control One found · not used", ja: "Control One 検出・未使用"))
                       : L("light.c1.missing", en: "No Control One", ja: "Control One なし"))
                .font(Typo.small).foregroundStyle(found ? Tokens.muted : Tokens.faint).lineLimit(1)
        }
        .fixedSize()
        .help(found ? L("light.c1.help.found", en: "Detected on USB. Summit only sends to it if you choose it in Output.",
                        ja: "USB で検出しました。出力で選んだ時だけ送信します。")
                    : L("light.c1.help.missing", en: "Plug the Control One in by USB (and quit SoundSwitch) to use it.",
                        ja: "Control One を USB で接続（SoundSwitch は終了）すると使えます。"))
    }
}

// MARK: - status line

/// Venue info, render rate, output health.
struct LightStatusLine: View {
    var narrow: Bool
    private var m: LightModel { LightModel.shared }

    var body: some View {
        HStack(spacing: Tokens.s3) {
            Image(systemName: "rectangle.3.group").font(.system(size: 10)).foregroundStyle(Tokens.faint)
            Text(venueText).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.middle)
                .help(m.venueSource ?? "")
            Spacer(minLength: Tokens.s2)
            if m.isOn {
                Text(String(format: "%.0f fps", m.fps)).font(Typo.mono(10.5))
                    .foregroundStyle(m.fps >= 40 ? Tokens.green : Tokens.tube)
                    .help(L("light.fps.help", en: "Lighting render rate (target 44 per second)", ja: "照明の描画レート（目標 毎秒 44）"))
                if !narrow {
                    Text(String(format: "%.0f µs", m.renderMicros)).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                        .help(L("light.us.help", en: "Render + send time per frame", ja: "1 フレームの描画＋送信時間"))
                }
                outputHealth
            } else {
                Text(L("light.status.off", en: "Not running", ja: "停止中")).font(Typo.small).foregroundStyle(Tokens.faint)
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 28)
    }

    @ViewBuilder private var outputHealth: some View {
        if m.output == .none {
            Text(L("light.health.none", en: "No output", ja: "出力なし")).font(Typo.small).foregroundStyle(Tokens.faint)
        } else if let e = m.outputError {
            Label(e, systemImage: "exclamationmark.triangle.fill").font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1)
                .help(e)
        } else {
            Label(m.outputOK ? L("light.health.ok", en: "{o} OK", ja: "{o} 正常", ["o": m.outputName ?? LightNames.output(m.output)])
                             : L("light.health.wait", en: "{o} connecting…", ja: "{o} 接続中…", ["o": LightNames.output(m.output)]),
                  systemImage: m.outputOK ? "checkmark.circle.fill" : "clock")
                .font(Typo.small).foregroundStyle(m.outputOK ? Tokens.green : Tokens.tube).lineLimit(1)
        }
    }

    private var venueText: String {
        guard let v = m.venue else {
            return L("light.venue.none", en: "Venue MAIN is imported from SoundSwitch when Lighting first turns on",
                     ja: "会場 MAIN は照明を初めてオンにした時に SoundSwitch から読み込まれます")
        }
        let counts = Dictionary(grouping: v.fixtures, by: \.kind).map { (LightNames.kind($0.key, $0.value.count), $0.value.count) }
            .sorted { $0.1 > $1.1 }.map(\.0).joined(separator: ", ")
        let unis = Set(v.fixtures.map(\.universe)).sorted().map { String($0 + 1) }.joined(separator: ", ")
        return L("light.venue", en: "Venue {name} · {counts} · DMX {u}", ja: "会場 {name}・{counts}・DMX {u}",
                 ["name": v.name, "counts": counts, "u": unis])
    }
}

// MARK: - names

@MainActor
enum LightNames {
    static func style(_ s: String) -> String {
        switch s {
        case "club": L("light.style.club", en: "Club", ja: "クラブ")
        case "chill": L("light.style.chill", en: "Chill", ja: "チル")
        case "party": L("light.style.party", en: "Party", ja: "パーティー")
        case "big_room": L("light.style.bigroom", en: "Big room", ja: "ビッグルーム")
        default: s.capitalized
        }
    }

    static func autoloop(_ a: String) -> String {
        switch a {
        case "dynamic": L("light.al.dynamic", en: "Dynamic", ja: "ダイナミック")
        case "upbeat": L("light.al.upbeat", en: "Upbeat", ja: "アップビート")
        case "smooth": L("light.al.smooth", en: "Smooth", ja: "スムーズ")
        case "random": L("light.al.random", en: "Random", ja: "ランダム")
        default: a.capitalized
        }
    }

    static func palette(_ p: String) -> String {
        switch p {
        case "auto": L("light.pal.auto", en: "Auto", ja: "自動")
        case "warm": L("light.pal.warm", en: "Warm", ja: "暖色")
        case "cool": L("light.pal.cool", en: "Cool", ja: "寒色")
        case "neon": L("light.pal.neon", en: "Neon", ja: "ネオン")
        case "pastel": L("light.pal.pastel", en: "Pastel", ja: "パステル")
        case "rainbow": L("light.pal.rainbow", en: "Rainbow", ja: "レインボー")
        default: p.capitalized
        }
    }

    static func output(_ o: LightOutputChoice) -> String {
        switch o {
        case .none: L("light.out.none.short", en: "None", ja: "なし")
        case .artNet(let t): LightModel.isLocalTarget(t) ? L("light.out.artnet.short", en: "Art-Net · this Mac", ja: "Art-Net・この Mac") : "Art-Net · \(t)"
        case .enttec(let p): "Enttec · " + (p as NSString).lastPathComponent
        case .controlOne: "Control One"
        }
    }

    static func kind(_ k: String, _ n: Int) -> String {
        switch k {
        case "wedge": L("light.kind.wedge", en: "{n} wedges", ja: "ウェッジ {n}", ["n": n])
        case "bar": L("light.kind.bar", en: "{n} bars", ja: "バー {n}", ["n": n])
        case "par": L("light.kind.par", en: "{n} pars", ja: "パー {n}", ["n": n])
        case "mover": L("light.kind.mover", en: "{n} moving heads", ja: "ムービング {n}", ["n": n])
        default: "\(n) \(k)"
        }
    }

    static func state(_ s: LightShowState?, available: Bool) -> String {
        switch s {
        case .soundswitch: L("light.st.ss", en: "SoundSwitch script", ja: "SoundSwitch スクリプト")
        case .generated(let st): L("light.st.gen", en: "Generated · {s}", ja: "生成・{s}", ["s": style(st)])
        case .other(let g): g.isEmpty ? L("light.st.other", en: "Show", ja: "ショー") : g
        case nil: available ? L("light.st.avail", en: "Script in SoundSwitch", ja: "SoundSwitch にあり") : L("light.st.none", en: "No show", ja: "ショーなし")
        }
    }

    static func sectionKind(_ k: String) -> String {
        switch k {
        case "intro": L("light.sec.intro", en: "Intro", ja: "イントロ")
        case "verse": L("light.sec.verse", en: "Groove", ja: "グルーヴ")
        case "chorus": L("light.sec.chorus", en: "Chorus", ja: "サビ")
        case "build": L("light.sec.build", en: "Build", ja: "ビルド")
        case "drop": L("light.sec.drop", en: "Drop", ja: "ドロップ")
        case "break": L("light.sec.break", en: "Break", ja: "ブレイク")
        case "bridge": L("light.sec.bridge", en: "Bridge", ja: "ブリッジ")
        case "outro": L("light.sec.outro", en: "Outro", ja: "アウトロ")
        default: k.capitalized
        }
    }

    static func sectionColor(_ k: String) -> Color {
        switch k {
        case "intro": Color(hex: 0x3A5BD9)
        case "verse": Tokens.cyan
        case "chorus": Color(hex: 0xE0409A)
        case "build": Color(hex: 0xF2A33A)
        case "drop": Color(hex: 0xFF3B5C)
        case "break": Tokens.violet
        case "bridge": Color(hex: 0x7AD1C0)
        case "outro": Color(hex: 0x4A5A7A)
        default: Tokens.muted
        }
    }
}
