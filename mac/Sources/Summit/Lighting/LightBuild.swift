import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Build: a bar-quantised suspense ramp into a drop (accelerating chase, ramping strobe, wash to white, faster
// movement, then the hit). Live from the Build button; in shows as timeline segments; in generated shows by
// "build drama". Also here: the follow-source picker (Summit decks / Pro DJ Link) and timeline show edits.

/// A Build segment in a show: one cue (or the same span on several group tracks).
struct LightBuildSeg: Equatable {
    var refs: [(track: Int, index: Int)]
    var start: Double
    var end: Double
    var params: Lighting.BuildParams
    static func == (a: Self, b: Self) -> Bool { a.start == b.start && a.end == b.end && a.params == b.params }
    /// The drop hit at the end (show units).
    func hit(_ doc: LightShowDoc) -> Double {
        let beats = Double(params.hit_beats ?? 0)
        guard doc.timebase != "beats" else { return beats }
        let bpm = (doc.meta.bpm ?? 0) > 0 ? doc.meta.bpm! : 120
        return beats * 60_000 / bpm
    }
}

extension LightShowDoc {
    /// Build segments, merged across group tracks (the generator puts one span on several groups).
    var builds: [LightBuildSeg] {
        var out: [LightBuildSeg] = []
        for (t, lane) in (tracks ?? []).enumerated() {
            for (i, c) in lane.cues.enumerated() {
                guard let p = c.effect?.build else { continue }
                if let k = out.firstIndex(where: { $0.start == c.start && $0.end == c.end }) {
                    out[k].refs.append((t, i))
                } else {
                    out.append(LightBuildSeg(refs: [(t, i)], start: c.start, end: c.end, params: p))
                }
            }
        }
        return out.sorted { $0.start < $1.start }
    }
}

extension LightModel {
    // MARK: live build

    /// Poll (4×/s while on): build state, and the follow source's per-deck status once a second.
    func refreshLive(_ l: Lighting) {
        let f = l.liveFrame()
        if f.building != building { building = f.building }
        if !f.building, buildHeld { buildHeld = false }
        if Int(Date().timeIntervalSince1970 * 4) % 4 == 0 || sourceStatus == nil {
            let s = try? l.sourceStatus()
            if s.map(Self.statusKey) != sourceStatus.map(Self.statusKey) { sourceStatus = s }
        }
    }

    private static func statusKey(_ s: Lighting.SourceStatus) -> String {
        "\(s.source.rawValue)|\(s.link_running)|" + s.decks.map { "\($0.player ?? -1):\($0.track_id ?? ""):\($0.why)" }.joined(separator: ",")
    }

    /// Per display frame (countdowns): the engine's live frame, nil when off.
    func liveFrameNow() -> Lighting.LiveFrame? { liveLighting?.liveFrame() }

    /// Tap: build to the next 8-bar phrase line, then hit. While one runs, a tap drops it now.
    func tapBuild() {
        guard let l = liveLighting else { return }
        if building { dropBuild(); return }
        do { try l.startBuild(); building = true } catch { buildFailed(error) }
    }

    /// Hold: build for as long as the button is down (`dropBuild` on release).
    func holdBuild() {
        guard let l = liveLighting else { return }
        do { try l.startBuild(manual: true); building = true; buildHeld = true } catch { buildFailed(error) }
    }

    func dropBuild() {
        buildHeld = false
        try? liveLighting?.dropBuild()
    }

    private func buildFailed(_ e: Error) {
        app?.toasts.error(L("light.build.err", en: "The build didn't start: {e}", ja: "ビルドを開始できません：{e}", ["e": e.localizedDescription]))
    }

    // MARK: auto on

    /// A deck was loaded or started from the Lighting screen while lighting is off: turn it on so the stage, the
    /// timeline and builds follow what's playing. Output stays as chosen (never hardware picked here).
    func autoOn() {
        guard !isOn, !starting else { return }
        turnOn()
        if isOn {
            app?.toasts.show(L("light.autoOn", en: "Lighting on: following your decks", ja: "照明オン：デッキに連動しています"))
        }
    }

    // MARK: follow source

    func setSource(_ s: Lighting.Source) {
        source = s
        UserDefaults.standard.set(s.rawValue, forKey: "light.source")
        guard let l = liveLighting else { return }
        do { try l.setSource(s) } catch {
            app?.toasts.error(L("light.source.err", en: "Couldn't switch what the lights follow: {e}", ja: "照明の連動先を切り替えられません：{e}",
                                ["e": error.localizedDescription]))
        }
        sourceStatus = try? l.sourceStatus()
    }

    // MARK: show edits

    /// Apply timeline edits to a track's show and save it as a user edit (regenerating its section keeps user
    /// builds). Runs on the live engine when lighting is on (decks playing it update), else on the worker.
    /// Undo (⌘Z, or the toast) puts the show file back as it was.
    func editShow(_ id: String, _ ops: [Lighting.ShowOp], done: String? = nil) {
        guard !ops.isEmpty else { return }
        let url = Self.showsDir.appendingPathComponent("\(id).json")
        let before = try? Data(contentsOf: url)
        var usedWorker = false
        do {
            let l: Lighting
            if let live = liveLighting {
                l = live
            } else {
                let w = try acquireWorker()
                usedWorker = true
                if !w.lighting.isEnabled { try w.lighting.enable(venue: nil) }
                l = w.lighting
            }
            defer { if usedWorker { releaseWorker() } }
            _ = try l.openShow(trackId: id, reload: true)
            do {
                for op in ops { try l.applyEdit(trackId: id, op, returnShow: false) }
                try l.saveShowEdit(trackId: id)
                try? l.closeShowEditor(trackId: id)
            } catch {
                try? l.closeShowEditor(trackId: id, discard: true)
                throw error
            }
        } catch {
            app?.toasts.error(L("light.edit.err", en: "Couldn't change the show: {e}", ja: "ショーを変更できません：{e}", ["e": error.localizedDescription]))
            return
        }
        updateShow(id)
        let after = try? Data(contentsOf: url)
        registerShowUndo(id, before: before, after: after, name: done ?? L("light.edit.undo", en: "Light Show Edit", ja: "ライトショーの編集"))
        if let done { app?.toasts.show(done, undo: { [weak self] in self?.app?.undoManager.undo() }) }
    }

    private func registerShowUndo(_ id: String, before: Data?, after: Data?, name: String) {
        guard let um = app?.undoManager else { return }
        um.registerUndo(withTarget: self) { m in
            MainActor.assumeIsolated {
                m.writeShow(id, before)
                m.registerShowUndo(id, before: after, after: before, name: name)
            }
        }
        um.setActionName(name)
    }

    private func writeShow(_ id: String, _ d: Data?) {
        let url = Self.showsDir.appendingPathComponent("\(id).json")
        if let d { try? d.write(to: url, options: .atomic) } else { try? FileManager.default.removeItem(at: url) }
        updateShow(id)
    }

    /// Snapshots: add a build into the track's first drop (or bars 16–24) once the show index is loaded, and select it.
    func snapshotAddBuild(_ id: String) {
        Task { @MainActor in
            while !self.showsLoaded { try? await Task.sleep(for: .milliseconds(100)) }
            guard let s = Lighting.showJSON(trackId: id),
                  let doc = try? JSONDecoder().decode(LightShowDoc.self, from: Data(s.utf8)) else { return }
            if let b = doc.builds.first { self.pickedBuild = b.start; return }
            let drop = doc.sections?.first { $0.kind == "drop" }?.start ?? 24 * doc.bar
            self.addBuild(id, start: max(0, drop - 8 * doc.bar), end: drop, doc: doc)
        }
    }

    /// Insert a Build over [start, end) (show units) with the drop hit after `end`.
    func addBuild(_ id: String, start: Double, end: Double, doc: LightShowDoc? = nil) {
        guard end > start else { return }
        var p = Lighting.BuildParams()
        // Chase in the colours already playing there (else the build would start white: nothing to wash out from).
        if let cols = doc.map({ Self.coloursAt($0, start) }), !cols.isEmpty { p.colors = cols }
        p.strobe = min(1, 0.3 + 0.7 * params.build_drama)
        p.movement = min(1, 0.3 + 0.6 * params.build_drama)
        editShow(id, [.insertBuild(start: start, end: end, params: p)], done: L("light.build.added", en: "Build added", ja: "ビルドを追加しました"))
        pickedBuild = start
    }

    /// Up to two saturated colours the show plays at `u` (wedges first), for a new build's chase.
    static func coloursAt(_ doc: LightShowDoc, _ u: Double) -> [Lighting.Color] {
        let lanes = (doc.tracks ?? []).sorted { ($0.group == "wedges" ? 0 : 1) < ($1.group == "wedges" ? 0 : 1) }
        var out: [Lighting.Color] = []
        for lane in lanes {
            for c in lane.cues where c.start <= u && u < c.end && c.effect?.build == nil {
                for rgb in (c.effect?.colors ?? []) + [c.color].compactMap({ $0 }) {
                    let mx = max(rgb.r, rgb.g, rgb.b), mn = min(rgb.r, rgb.g, rgb.b)
                    guard mx > 60, mx - mn > 60 else { continue }   // skip black / white / greys
                    let col = Lighting.Color(r: Int(rgb.r), g: Int(rgb.g), b: Int(rgb.b))
                    if !out.contains(col) { out.append(col) }
                    if out.count == 2 { return out }
                }
            }
        }
        return out
    }

    /// Move (delta) and/or resize a segment.
    func moveBuild(_ id: String, _ seg: LightBuildSeg, start: Double, end: Double) {
        guard end > start, start != seg.start || end != seg.end else { return }
        let ops: [Lighting.ShowOp] = end - start == seg.end - seg.start
            ? [.moveCues(seg.refs, delta: start - seg.start)]
            : seg.refs.map { .resizeCue(track: $0.track, index: $0.index, start: start, end: end) }
        editShow(id, ops, done: nil)
        pickedBuild = start
    }

    func setBuildParams(_ id: String, _ seg: LightBuildSeg, _ p: Lighting.BuildParams) {
        guard p != seg.params, case .object(var o) = LightJSON.from(p) else { return }
        o["type"] = .string("build")
        editShow(id, [.setCues(seg.refs, patch: ["effect": .object(o)])])
    }

    func deleteBuild(_ id: String, _ seg: LightBuildSeg) {
        pickedBuild = nil
        editShow(id, [.deleteCues(seg.refs)], done: L("light.build.deleted", en: "Build deleted", ja: "ビルドを削除しました"))
    }
}

// MARK: - Build button

/// Tap = build to the next phrase line, then hit (tap again to drop early). Hold = build while held, release = hit.
/// While a build runs the button fills up and counts the beats down.
struct LightBuildButton: View {
    /// [fixlight] Narrow toolbars: the icon only (the label comes back while a build runs).
    var iconOnly = false
    /// [fixlight] The toolbar's sizing template: the idle face, no gestures, no live updates.
    var template = false
    private var m: LightModel { LightModel.shared }
    @State private var down = false
    @State private var heldTask: Task<Void, Never>?
    @State private var hover = false

    var body: some View {
        if template { face(nil) } else { live }
    }

    private var live: some View {
        Group {
            if m.building {
                TimelineView(.animation(minimumInterval: 1.0 / 30)) { _ in face(m.liveFrameNow()) }
            } else {
                face(nil)
            }
        }
        .opacity(m.buildAvailable ? 1 : 0.4)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .gesture(DragGesture(minimumDistance: 0)
            .onChanged { _ in
                guard m.buildAvailable, !down else { return }
                down = true
                heldTask = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    guard !Task.isCancelled, down, !m.building else { return }
                    m.holdBuild()
                }
            }
            .onEnded { _ in
                guard down else { return }
                down = false
                heldTask?.cancel(); heldTask = nil
                if m.buildHeld { m.dropBuild() } else { m.tapBuild() }
            })
        .allowsHitTesting(m.buildAvailable)
        .help(m.buildAvailable
              ? L("light.build.help", en: "Build-up into a drop. Click: builds to the next 8-bar phrase, then hits. Hold: builds while held, hits on release. Click again during a build to drop now.",
                  ja: "ドロップへのビルドアップ。クリック：次の8小節の区切りまで盛り上げてヒット。長押し：押している間盛り上げ、離すとヒット。ビルド中にもう一度クリックすると今すぐドロップ。")
              : L("light.build.helpOff", en: "Build-up into a drop. Turn Lighting on to use it.", ja: "ドロップへのビルドアップ。照明をオンにすると使えます。"))
        .accessibilityAddTraits(.isButton)
    }

    private func face(_ f: Lighting.LiveFrame?) -> some View {
        let progress = f?.buildProgress.map { Double($0) }
        let left = f?.buildBeatsLeft.map { $0.rounded(.up).trapFreeInt() }   // [crashaudit] inf from the engine
        let on = m.building
        return HStack(spacing: 5) {
            Image(systemName: "chart.line.uptrend.xyaxis")
            if !iconOnly || (on && !template) {
            Text(on ? (m.buildHeld || progress == nil ? L("light.build.held", en: "Building", ja: "ビルド中")
                                                     : L("light.build.left", en: "Drop in {n}", ja: "あと{n}拍", ["n": left ?? 0]))
                    : L("light.build", en: "Build", ja: "ビルド"))
                .monospacedDigit()
            }
        }
        .font(Typo.label(10)).textCase(.uppercase).tracking(1.0).lineLimit(1)
        .padding(.horizontal, 8).frame(height: 22)
        .foregroundStyle(on ? Tokens.hi : hover ? Tokens.hi : Tokens.tube)
        .background(alignment: .leading) {
            GeometryReader { g in
                Rectangle().fill(LightBuildLook.color.opacity(down ? 0.45 : 0.32))
                    .frame(width: on ? g.size.width * (progress ?? 1) : (down ? g.size.width : 0))
            }
            .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
        }
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius)
            .strokeBorder(on ? LightBuildLook.color : Tokens.tube.opacity(hover ? 0.6 : 0.32), lineWidth: 1))
        .fixedSize()
    }
}

enum LightBuildLook {
    static let color = Color(hex: 0xF2A33A)
}

/// Over the stage while a build runs: progress and the beats to the drop.
struct LightBuildCountdown: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        if m.building {
            TimelineView(.animation(minimumInterval: 1.0 / 30)) { _ in
                let f = m.liveFrameNow()
                let p = f?.buildProgress.map { Double($0) }
                VStack(spacing: 6) {
                    Text(p == nil ? L("light.build.stageHeld", en: "BUILDING · release to drop", ja: "ビルド中・離すとドロップ")
                                  : L("light.build.stage", en: "BUILD · drop in {n}", ja: "ビルド・ドロップまで {n} 拍",
                                      ["n": (f?.buildBeatsLeft ?? 0).rounded(.up).trapFreeInt()]))
                        .labelStyle(12, color: Tokens.hi, tracking: 2)
                        .monospacedDigit()
                        .shadow(color: .black, radius: 4)
                    ZStack(alignment: .leading) {
                        Rectangle().fill(Tokens.hi.opacity(0.15))
                        Rectangle().fill(LightBuildLook.color).frame(width: 220 * (p ?? 1))
                            .opacity(p == nil ? 0.5 + 0.5 * abs(sin(Date().timeIntervalSince1970 * 4)) : 1)
                    }
                    .frame(width: 220, height: 3)
                }
                .padding(.bottom, Tokens.s4)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            .allowsHitTesting(false)
        }
    }
}

// MARK: - follow source

/// What the decks' lights follow: Summit's decks or Pro DJ Link (CDJ-3000s on the network). Explicit choice.
struct LightSourceMenu: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        Menu {
            Picker(selection: Binding(get: { m.source }, set: { m.setSource($0) })) {
                Text(LightNames.source(.engine)).tag(Lighting.Source.engine)
                Text(LightNames.source(.prodjlink)).tag(Lighting.Source.prodjlink)
            } label: { EmptyView() }
            .pickerStyle(.inline)
        } label: {
            Text(L("light.follow", en: "Follow: {s}", ja: "連動：{s}", ["s": LightNames.source(m.source)]))
        }
        .menuStyle(.borderlessButton).menuIndicator(.visible).fixedSize()
        .font(Typo.small).foregroundStyle(Tokens.text)
        .help(L("light.follow.help", en: "Which decks the lights follow. Summit decks: this app's players. Pro DJ Link: CDJ-3000s on the network (shows load for tracks matched to your library; others get the autoloop).",
                ja: "照明が連動するデッキ。Summit のデッキ：このアプリのプレーヤー。Pro DJ Link：ネットワーク上の CDJ-3000（ライブラリと一致した曲はショー、その他は自動ループ）。"))
    }
}

/// Per deck: why it shows what it shows (from the follow source), e.g. "A: show · B: no match".
struct LightSourceStatusText: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        if m.isOn, let s = m.sourceStatus {
            let decks = s.decks.enumerated().filter { !$0.element.why.isEmpty }.map { i, d in
                "\(d.player.map { "CDJ \($0)" } ?? performDeckLetter(i)) \(LightNames.sourceWhy(d.why))"
            }
            let link = s.source == .prodjlink && !s.link_running
                ? L("light.src.noLink", en: "Pro DJ Link not running", ja: "Pro DJ Link 未接続") : nil
            Text(([link].compactMap { $0 } + decks).joined(separator: "  ·  "))
                .font(Typo.small).foregroundStyle(link != nil ? Tokens.danger : Tokens.muted).lineLimit(1)
        }
    }
}

extension LightNames {
    static func source(_ s: Lighting.Source) -> String {
        switch s {
        case .engine: L("light.src.engine", en: "Summit decks", ja: "Summit のデッキ")
        case .prodjlink: L("light.src.link", en: "Pro DJ Link", ja: "Pro DJ Link")
        }
    }
    static func sourceWhy(_ w: String) -> String {
        switch w {
        case "show": L("light.src.show", en: "show", ja: "ショー")
        case "no match": L("light.src.nomatch", en: "no library match", ja: "ライブラリに一致なし")
        case "no show for this track": L("light.src.noshow", en: "no show (autoloop)", ja: "ショーなし（自動ループ）")
        case "beats only": L("light.src.beats", en: "beats only", ja: "ビートのみ")
        case "no player": L("light.src.noplayer", en: "no player", ja: "プレーヤーなし")
        default: w
        }
    }
}

// MARK: - inspector

/// A Build segment's look. Changes save on release; each is undoable (⌘Z).
struct LightBuildInspector: View {
    var id: String
    var seg: LightBuildSeg
    var doc: LightShowDoc
    @State private var p = Lighting.BuildParams()
    private var m: LightModel { LightModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack {
                Text(L("light.build.title", en: "Build", ja: "ビルド")).labelStyle(11, color: LightBuildLook.color, tracking: 1.5)
                Text("\(time(doc.seconds(seg.start)))–\(time(doc.seconds(seg.end - seg.hit(doc))))")
                    .font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                if seg.params.user != true {
                    Text(L("light.build.generated", en: "generated", ja: "自動生成")).font(Typo.small).foregroundStyle(Tokens.faint)
                }
                Spacer()
            }
            slider(L("light.build.intensity", en: "Intensity", ja: "明るさ"), \.intensity)
            slider(L("light.build.strobe", en: "Strobe", ja: "ストロボ"), \.strobe)
            slider(L("light.build.movement", en: "Movement", ja: "動き"), \.movement)
            slider(L("light.build.desat", en: "Wash to white", ja: "白へのフェード"), \.desaturate)
            Toggle(L("light.build.tension", en: "Tension: room dims, only the chase pulses", ja: "テンション：全体を落とし、チェイスだけ脈打つ"),
                   isOn: Binding(get: { p.tension }, set: { p.tension = $0; commit() }))
            Toggle(L("light.build.fog", en: "Fog burst near the end (if fog is armed)", ja: "終盤にフォグ（フォグ有効時）"),
                   isOn: Binding(get: { p.fog }, set: { p.fog = $0; commit() }))
            HStack {
                Text(L("light.build.release", en: "At the drop", ja: "ドロップ時")).font(Typo.small).foregroundStyle(Tokens.muted)
                Picker("", selection: Binding(get: { p.release }, set: { p.release = $0; commit() })) {
                    ForEach(Lighting.BuildRelease.allCases, id: \.self) { Text(Self.releaseName($0)).tag($0) }
                }
                .labelsHidden().fixedSize()
            }
            Hairline(color: Tokens.lineSoft)
            HStack {
                Text(L("light.build.editHint", en: "Drag to move · drag the edges to resize", ja: "ドラッグで移動・端をドラッグで長さ変更"))
                    .font(Typo.small).foregroundStyle(Tokens.faint)
                Spacer()
                Button(L("light.build.delete", en: "Delete", ja: "削除")) { m.deleteBuild(id, seg) }
                    .buttonStyle(FlatButtonStyle(.danger, compact: true))
            }
        }
        .toggleStyle(.checkbox).controlSize(.small).font(Typo.small)
        .padding(Tokens.s3)
        .frame(width: 300)
        .onAppear { p = seg.params }
        .onChange(of: seg) { p = seg.params }
    }

    private func slider(_ label: String, _ k: WritableKeyPath<Lighting.BuildParams, Double>) -> some View {
        HStack(spacing: Tokens.s2) {
            Text(label).font(Typo.small).foregroundStyle(Tokens.muted).frame(width: 96, alignment: .leading)
            Slider(value: Binding(get: { p[keyPath: k] }, set: { p[keyPath: k] = $0 }), in: 0...1) { editing in
                if !editing { commit() }
            }
            .tint(LightBuildLook.color)
            Text("\(Int((p[keyPath: k] * 100).rounded()))").font(Typo.mono(10)).foregroundStyle(Tokens.faint).frame(width: 26, alignment: .trailing)
        }
    }

    private func commit() { m.setBuildParams(id, seg, p) }

    static func releaseName(_ r: Lighting.BuildRelease) -> String {
        switch r {
        case .hit: L("light.rel.hit", en: "Hit", ja: "ヒット")
        case .blackout_hit: L("light.rel.blackout", en: "Black beat, then hit", ja: "1拍暗転してヒット")
        case .hold_hit: L("light.rel.hold", en: "Hold, then hit", ja: "ホールドしてヒット")
        case .straight: L("light.rel.straight", en: "Straight into the drop", ja: "そのままドロップへ")
        }
    }

    private func time(_ s: Double) -> String { String(format: "%d:%02d", Int(max(0, s)) / 60, Int(max(0, s)) % 60) }
}

// MARK: - off overlay

/// Lighting off: the stage runs a demo, and says so unmistakably (scrim + message + Turn on).
struct LightOffOverlay: View {
    private var m: LightModel { LightModel.shared }
    var body: some View {
        ZStack {
            Color.black.opacity(0.55)
            VStack(spacing: Tokens.s3) {
                Image(systemName: "lightbulb.slash").font(.system(size: 26, weight: .light)).foregroundStyle(Tokens.muted)
                Text(L("light.offOverlay", en: "Lighting is off · this is a demo preview", ja: "照明はオフです・これはデモ表示です"))
                    .font(Typo.body(15, .medium)).foregroundStyle(Tokens.hi)
                Text(L("light.offOverlay.sub", en: "Turn it on to see your tracks' shows, builds and colours follow the decks. Playing a track here turns it on too.",
                       ja: "オンにすると、曲のショー・ビルド・色がデッキに合わせて表示されます。ここで曲を再生してもオンになります。"))
                    .font(Typo.small).foregroundStyle(Tokens.text).multilineTextAlignment(.center).frame(maxWidth: 420)
                Button { m.turnOn() } label: { Label(L("light.turnOn", en: "Turn Lighting On", ja: "照明をオンにする"), systemImage: "power") }
                    .buttonStyle(FlatButtonStyle(.primary))
                    .fixedSize()
                    .disabled(m.starting)
            }
            .padding(Tokens.s4)
        }
    }
}
