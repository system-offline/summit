import SummitKit
import SummitUI
import SwiftUI

/// Sync: the devices on the left (Garmin, FiiO card, FiiO over Wi-Fi), the open device on the right: what's on it, what to put
/// on it, preview → sync, and the running job with its log. Route param: a device id ("garmin" | "fiio" | "phone"),
/// or "preselect:<summit playlist id>" (also "send:…") to tick a playlist for the device on screen (Playlists › Send to device…).
struct SyncScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router
    @Environment(PlaylistStore.self) private var playlists

    var body: some View {
        let m = SyncModel.shared(api: app.api, toasts: app.toasts)
        SyncBody(m: m)
            .onScreenShown {   // [fixedlayout] kept alive: shown / hidden
                m.appeared()
                handle(router.route.param, m)
                if SyncBody.shot == "plan" {  // snapshot fixtures (test server with fake devices only)
                    Task { try? await Task.sleep(for: .seconds(1)); m.preview() }
                }
            }
            .onScreenHidden { m.onScreen = false }
            .onChange(of: router.route.param) { _, p in handle(p, m) }
            .onChange(of: m.selected) { _, d in if router.route.param != d { router.replaceParam(d) } }
            .onChange(of: playlists.playlists) { _, _ in
                // Summit playlists changed: re-read what's offered, quietly.
                Task { try? await Task.sleep(for: .milliseconds(800)); await m.loadLibrary() }
            }
    }

    private func handle(_ p: String?, _ m: SyncModel) {
        guard let p else { return }
        if p.hasPrefix("send:") || p.hasPrefix("preselect:") {
            let pid = String(p.split(separator: ":", maxSplits: 1).last ?? "")
            Task { await m.preselect(summitID: pid); router.replaceParam(m.selected) }
        } else if ["garmin", "fiio", "phone"].contains(p), p != m.selected {
            m.openDevice(p)
        }
    }
}

struct SyncBody: View {
    @Bindable var m: SyncModel
    @Environment(Router.self) private var router

    var body: some View {
        VStack(spacing: 0) {
            header
            Hairline()
            GeometryReader { g in
                if g.size.width >= 1060 {
                    HStack(spacing: 0) {
                        DeviceList(m: m, vertical: true).frame(width: 250)
                        Hairline(.vertical)
                        DeviceDetail(m: m, wide: true)
                    }
                } else {
                    VStack(spacing: 0) {
                        DeviceList(m: m, vertical: false)
                        Hairline()
                        DeviceDetail(m: m, wide: false)
                    }
                }
            }
        }
        .background(Tokens.bg)
        .sheet(item: Binding(get: { m.onScreen ? m.plan : nil }, set: { p in if m.onScreen { m.plan = p } })) { p in PlanSheet(m: m, sheet: p) }
        .overlay { if let shot = Self.shot { shotOverlay(shot) } }
    }

    /// Snapshot-only (SUMMIT_SYNC_SHOT=plan|wipe): sheets are separate windows the offscreen snapshot can't capture,
    /// so their content is drawn over the screen instead, with fixture data.
    static let shot = ProcessInfo.processInfo.environment["SUMMIT_SYNC_SHOT"]
    @ViewBuilder func shotOverlay(_ s: String) -> some View {
        ZStack {
            Color.black.opacity(0.5)
            Group {
                if s == "wipe", let d = m.device { WipeSheet(m: m, d: d, open: .constant(true)) }
                else if let p = m.plan { PlanSheet(m: m, sheet: p) }
            }
            .overlay(Rectangle().strokeBorder(Tokens.line))
        }
    }

    var header: some View {
        HStack(spacing: Tokens.s3) {
            libLine
            Spacer(minLength: 0)
            ExpOpenButton()  // Export agent: CDJ/XDJ USB + rekordbox XML (mac/Sources/Summit/Export)
            if m.availability == .available || m.availability == .unknown {
                FlatButton(m.libLoading ? L("sy.loading") : L("sy.reload"), icon: "arrow.clockwise", kind: .ghost, compact: true) {
                    Task { await m.loadLibrary(force: true) }
                }
                .disabled(m.libLoading)
                .tip(L("sync.reloadTip", en: "Read the music folder, the rekordbox export and the Music app again"))
                FlatButton(L("nav.settings"), icon: "gearshape", kind: .ghost, compact: true) { router.go(.settings, "devices") }
                    .tip(L("sync.settingsTip", en: "Card volume, Garmin format and the library folder"))
            }
        }
        .padding(.horizontal, Tokens.s4).frame(height: 40)
    }

    @ViewBuilder var libLine: some View {
        if let l = m.library {
            let nS = l.playlists.filter { $0.source == "summit" }.count
            let rb = l.rekordbox
            let rbText = rb?.error != nil || rb?.path == nil ? L("sy.rbMissing")
                : L("sy.rbLine", ["p": SyncFmt.home(rb?.path), "a": SyncFmt.ago(rb?.mtime), "n": rb?.playlists ?? 0])
            let itText = l.itunes?.error ?? L("sy.itLine", ["n": l.itunes?.playlists ?? 0])
            // One short line; where the playlists come from (and any read error) is in the tooltip (QA P2-19).
            let details = ([L("sy.summitLine", ["n": nS]), rbText, itText] + [rb?.error, l.itunes?.error].compactMap { $0 })
                .joined(separator: "\n")
            let problem = rb?.error != nil || l.itunes?.error != nil
            HStack(spacing: 6) {
                Text(SyncText.syncable(l.tracks)).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                Image(systemName: problem ? "exclamationmark.triangle" : "info.circle").font(.system(size: 10))
                    .foregroundStyle(problem ? Color(syncHex: 0xFFC46B) : Tokens.faint)
                // [fixlib] A warning says what it is about on screen, not only on hover (QA: an unexplained triangle).
                if problem {
                    Text(rb?.error != nil || rb?.path == nil ? rbText : (l.itunes?.error ?? ""))
                        .font(Typo.small).foregroundStyle(Color(syncHex: 0xFFC46B)).lineLimit(1).truncationMode(.middle)
                }
            }
            .contentShape(Rectangle())
            .help(details)
        } else if let e = m.libError {
            Text(e).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1).help(e)
        } else if m.availability == .available || m.availability == .unknown {
            Text(L("sy.loading")).font(Typo.small).foregroundStyle(Tokens.faint)
        }
    }
}

// MARK: device list

private struct DeviceList: View {
    let m: SyncModel
    let vertical: Bool

    var body: some View {
        let tiles = Group {
            ForEach(Array(deviceIDs.enumerated()), id: \.element) { i, id in
                if i > 0 { Hairline(vertical ? .horizontal : .vertical, color: Tokens.lineSoft) }
                DeviceTile(m: m, id: id, vertical: vertical)
            }
        }
        if vertical {
            VStack(spacing: 0) { tiles; Spacer(minLength: 0) }
        } else {
            HStack(spacing: 0) { tiles }.fixedSize(horizontal: false, vertical: true)
        }
    }

    var deviceIDs: [String] {
        let ids = m.devices.map(\.id)
        return (ids.isEmpty ? ["garmin", "fiio"] : ids) + ["phone"]
    }
}

private struct DeviceTile: View {
    let m: SyncModel
    let id: String
    let vertical: Bool
    @State private var hover = false

    var body: some View {
        let d = m.devices.first { $0.id == id }
        let on = m.selected == id
        let connected = id == "phone" ? m.phoneActive : d?.connected ?? false
        let busy = d?.busy ?? false
        Button { m.openDevice(id) } label: {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 10) {
                    Image(systemName: symbol).font(.system(size: 17, weight: .light)).frame(width: 22)
                        .foregroundStyle(on ? Tokens.tube : Tokens.muted)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(SyncText.deviceName(id)).font(Typo.body(13.5, .semibold)).foregroundStyle(Tokens.text).lineLimit(1)
                        HStack(spacing: 5) {
                            SyncLED(on: connected, busy: busy)
                            Text(stateText(connected: connected, busy: busy)).font(Typo.small).foregroundStyle(connected ? Tokens.text : Tokens.muted)
                        }
                    }
                }
                if vertical { Text(SyncText.kind(id)).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1) }
                if vertical, let line = detailLine(d), !line.isEmpty {
                    Text(line).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                }
                if let w = d?.warning { SyncNote(text: w, kind: .warn) }
                if vertical, let d, d.capacity != nil { SyncStorage(free: d.free, capacity: d.capacity).padding(.top, 2) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Tokens.s4).padding(.vertical, vertical ? Tokens.s3 : Tokens.s2)
            .background(on ? Tokens.sign.opacity(0.12) : hover ? Tokens.tint(0.03) : .clear)
            .overlay(alignment: vertical ? .leading : .bottom) {
                if on {
                    Rectangle().fill(Tokens.sign).frame(width: vertical ? 2 : nil, height: vertical ? nil : 2).shadow(color: Tokens.sign, radius: 4)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .accessibilityLabel(SyncText.deviceName(id))
        .help(vertical ? "" : [SyncText.kind(id), detailLine(d) ?? ""].filter { !$0.isEmpty }.joined(separator: "\n"))
    }

    var symbol: String {
        switch id { case "garmin": return "applewatch"; case "fiio": return "sdcard"; default: return "wifi" }
    }

    func stateText(connected: Bool, busy: Bool) -> String {
        if busy { return L("sy.busy") }
        if id != "phone", m.availability == .remote || m.availability == .forbidden {
            return L("sync.remoteState", en: "On the Summit Mac")
        }
        if id == "phone" {
            return connected ? L("sync.phoneOnline", en: "Reachable")
                : L("sync.phoneIdle", en: "Not seen lately")
        }
        return L(connected ? "sy.online" : "sy.offline")
    }

    func detailLine(_ d: SyncDeviceStatus?) -> String? {
        if id == "phone" {
            if let n = m.lan?.devices.count { return L("sync.pairedN", en: "{n} paired over Wi-Fi", ["n": n]) }
            return nil
        }
        // Not connected: the tile just says so; what to do is said once, in the device header (QA P2-19).
        guard let d, d.connected else { return nil }
        return d.mode == "mtp" ? d.name : d.detail
    }
}

// MARK: the open device

private struct DeviceDetail: View {
    let m: SyncModel
    let wide: Bool
    @Environment(AppModel.self) private var app

    var body: some View {
        if m.selected == "phone" {
            ScrollView { PhonePanel(m: m).padding(Tokens.s6).frame(maxWidth: 760, alignment: .leading).frame(maxWidth: .infinity, alignment: .leading) }
        } else if m.availability == .remote || m.availability == .forbidden {
            EmptyState(SyncText.localOnlyTitle, symbol: "desktopcomputer",
                       message: m.availability == .remote ? SyncText.localOnlyMessage(app.api.hostLabel) : L("sy.desktopOnly"))
        } else if let d = m.device {
            if wide {
                VStack(alignment: .leading, spacing: 0) {
                    DeviceHead(m: m, d: d).padding(.horizontal, Tokens.s6).padding(.top, Tokens.s4).padding(.bottom, Tokens.s3)
                    Hairline()
                    HStack(alignment: .top, spacing: 0) {
                        ScrollView { OnDevicePanel(m: m, d: d).padding(Tokens.s4) }
                            .frame(minWidth: 260, maxWidth: 380)
                        Hairline(.vertical)
                        PickPanel(m: m, d: d, compact: false).padding(Tokens.s4)
                    }
                    if m.jobBoxVisible, let j = m.job, j.kind != "contents" {
                        Hairline()
                        JobBox(m: m, job: j).padding(Tokens.s4)
                    }
                }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: Tokens.s4) {
                        DeviceHead(m: m, d: d)
                        if m.jobBoxVisible, let j = m.job, j.kind != "contents" { JobBox(m: m, job: j); Hairline() }
                        OnDevicePanel(m: m, d: d)
                        Hairline()
                        PickPanel(m: m, d: d, compact: true)
                    }
                    .padding(Tokens.s4)
                }
            }
        } else if m.availability == .unknown {
            SyncProgress(fraction: nil).frame(width: 160).frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            EmptyState(L("sy.pickDevice"), symbol: "cable.connector", message: L("sync.pickDeviceMsg", en: "Pick a device on the left to see what's on it and what to sync."))
        }
    }
}

private struct DeviceHead: View {
    let m: SyncModel
    let d: SyncDeviceStatus
    var body: some View {
        HStack(alignment: .center, spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 4) {
                Text(SyncText.deviceName(d.id)).titleStyle(18)
                HStack(spacing: 6) {
                    SyncLED(on: d.connected, busy: d.busy ?? false)
                    Text(d.connected ? (d.detail ?? L("sy.online")) : SyncText.notConnectedHelp(d.id, mount: d.mount))
                        .font(Typo.body(12)).foregroundStyle(d.connected ? Tokens.text : Tokens.muted)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
            if d.id == "fiio", d.connected {
                FlatButton(L("sy.eject"), icon: "eject", compact: true) { m.eject() }
                    .disabled(m.jobRunning)
                    .tip(L("sync.ejectTip", en: "Eject the card so it's safe to pull out"))
            }
        }
    }
}

// MARK: On device

private struct OnDevicePanel: View {
    let m: SyncModel
    let d: SyncDeviceStatus
    @State private var wipeOpen = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            SyncHead(L("sy.onDevice")) {
                FlatButton(L("sy.refresh"), icon: "arrow.clockwise", kind: .ghost, compact: true) { m.readContents() }
                    .disabled(!d.connected || m.jobRunning)
                // Destructive and rare: kept out of the way in a ⋯ menu, off while the device isn't here (QA P1-7).
                Menu {
                    Button(role: .destructive) { wipeOpen = true } label: { Label(L("sy.purgeDots"), systemImage: "trash") }
                        .disabled(!d.connected || m.jobRunning)
                } label: {
                    Image(systemName: "ellipsis").font(.system(size: 13, weight: .semibold)).foregroundStyle(Tokens.muted)
                        .frame(width: 24, height: 22).contentShape(Rectangle())
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .disabled(!d.connected)
                .help(d.connected ? SyncText.moreTip + " · " + SyncText.wipe(d) : SyncText.wipeDisabledTip)
            }
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .sheet(isPresented: $wipeOpen) { WipeSheet(m: m, d: d, open: $wipeOpen) }
    }

    @ViewBuilder var content: some View {
        if !d.connected {
            if d.id == "fiio" { WifiCardView(m: m) } else { SyncNote(text: L("sy.connectToSee")) }
        } else if let err = m.contentsError[d.id] {
            SyncNote(text: err, kind: .error)
        } else if let c = m.contents[d.id] {
            if let msg = m.contentsMessage[d.id] {
                HStack { Text(msg).font(Typo.small).foregroundStyle(Tokens.muted); Spacer() }
                SyncProgress(fraction: nil, height: 2)
            }
            contentsView(c)
        } else if m.contentsMessage[d.id] == nil, let j = m.job, j.running, j.kind != "contents" {
            SyncNote(text: L("sync.afterJob", en: "What's on it shows here once the current job finishes."))
        } else {
            Text(m.contentsMessage[d.id] ?? L("sy.reading")).font(Typo.small).foregroundStyle(Tokens.muted)
            SyncProgress(fraction: nil, height: 2)
        }
    }

    @ViewBuilder func contentsView(_ c: SyncContents) -> some View {
        if let model = c.model { Text(model).font(Typo.body(12)).foregroundStyle(Tokens.muted) }
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s6) {
            stat(SyncFmt.num(c.tracks), "\(L("tracks")) · \(SyncFmt.bytes(c.track_bytes))")
            stat("\(c.playlists?.count ?? 0)", L("tab.playlists"))
        }
        SyncStorage(free: c.free ?? d.free, capacity: c.capacity ?? d.capacity)
        if let u = c.unmanaged, u > 0 { SyncNote(text: L("sy.unmanaged", ["n": SyncFmt.num(u)])) }
        VStack(spacing: 0) {
            let pls = c.playlists ?? []
            if pls.isEmpty { Text(L("sy.noPlaylists")).font(Typo.small).foregroundStyle(Tokens.faint).frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 5) }
            ForEach(pls, id: \.name) { p in
                HStack {
                    Text(p.name).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1)
                    Spacer()
                    if let n = p.tracks { Text(L("nTracks", ["n": n])).font(Typo.mono(11)).foregroundStyle(Tokens.muted) }
                }
                .padding(.vertical, 5)
                .overlay(alignment: .top) { Hairline(color: Tokens.lineSoft) }
            }
        }
    }

    func stat(_ big: String, _ small: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(big).font(Typo.display(20)).foregroundStyle(Tokens.hi)
            Text(small).font(Typo.small).foregroundStyle(Tokens.muted)
        }
    }
}

/// FiiO card not in this Mac: it's probably in the player, which syncs itself over Wi-Fi.
private struct WifiCardView: View {
    let m: SyncModel
    @Environment(Router.self) private var router
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            SyncNote(text: L("sy.wifiCard"))
            if let r = m.wifi?.last {
                let did: String = r.status != "ok" ? (r.note?.isEmpty == false ? r.note! : r.status ?? "")
                    : (r.added ?? 0) == 0 && (r.deleted ?? 0) == 0 ? L("sy.wifiSame", ["t": SyncFmt.num(r.tracks)])
                    : L("sy.wifiDid", ["n": SyncFmt.num(r.added), "b": SyncFmt.bytes(r.added_bytes ?? 0), "d": SyncFmt.num(r.deleted), "p": SyncFmt.num(r.playlists), "t": SyncFmt.num(r.tracks)])
                SyncNote(text: L("sy.wifiLast", ["d": r.device ?? "", "a": SyncFmt.ago(r.at)]) + " " + did, kind: r.status == "ok" ? .ok : .error)
                SyncStorage(free: r.free, capacity: r.capacity)
            } else if m.wifi != nil {
                SyncNote(text: L("sy.wifiNever"))
            } else {
                Text(L("sy.reading")).font(Typo.small).foregroundStyle(Tokens.faint)
            }
            if let p = m.wifi?.paired, p.isEmpty {
                SyncNote(text: L("sy.wifiPair"), kind: .warn)
                FlatButton(L("sync.openPairing", en: "Show the pairing code"), compact: true) { m.openDevice("phone") }
            }
        }
    }
}

// MARK: What to sync

private struct PickPanel: View {
    @Bindable var m: SyncModel
    @Environment(PlaylistStore.self) private var playlists
    let d: SyncDeviceStatus
    let compact: Bool

    var body: some View {
        let card = d.id == "fiio"
        VStack(alignment: .leading, spacing: Tokens.s2) {
            SyncHead(L(card ? "sy.cardTitle" : "sy.pickTitle"))
            if let l = m.library {
                if card { cardHead(l) }
                pickBar
                picker(l).frame(minHeight: 160, maxHeight: compact ? 360 : .infinity)
                Hairline()
                HStack(spacing: Tokens.s3) {
                    Text(m.selectionSummary).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    Spacer(minLength: 0)
                    if let why = m.previewBlocker, !m.canPreview, d.connected {  // "not connected" is said in the header
                        Text(why).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2).multilineTextAlignment(.trailing)
                            .frame(maxWidth: 320, alignment: .trailing)
                    }
                    FlatButton(L("sy.preview"), kind: .primary) { m.preview() }
                        .disabled(!m.canPreview)
                        .help(m.canPreview ? "" : m.previewBlocker ?? "")
                        .screenShortcut(.return, modifiers: .command)   // [fixedlayout] not while hidden
                        .tip(L("sync.previewTip", en: "See exactly what will be copied and removed. Nothing changes until you press Sync now."), key: "⌘↩")
                }
                .padding(.top, 2)
            } else if let e = m.libError {
                SyncNote(text: e, kind: .error)
                FlatButton(L("sync.retry", en: "Try again"), compact: true) { Task { await m.loadLibrary(force: true) } }
            } else {
                Text(L("sy.loading")).font(Typo.small).foregroundStyle(Tokens.muted)
                SyncProgress(fraction: nil, height: 2)
                Spacer(minLength: 0)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: compact ? nil : .infinity, alignment: .topLeading)
    }

    @ViewBuilder func cardHead(_ l: SyncLibrary) -> some View {
        Segmented(selection: Binding(get: { m.scope }, set: { m.setScope($0) }),
                  options: [("library", SyncText.scopeLibrary), ("playlists", SyncText.scopePlaylists)], compact: true)
            .fixedSize()
        Text(m.scope == "library" ? L("sy.cardLib", ["n": SyncFmt.num(l.mirror), "b": SyncFmt.bytes(l.mirror_bytes)]) : L("sy.cardPl"))
            .font(Typo.body(12)).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
        let skipped = [l.streaming.flatMap { $0 > 0 ? L("sy.skStreaming", ["n": SyncFmt.num($0)]) : nil },
                       l.missing.flatMap { $0 > 0 ? L("sy.skMissing", ["n": SyncFmt.num($0)]) : nil },
                       l.outside.flatMap { $0 > 0 ? L("sy.skOutside", ["n": SyncFmt.num($0)]) : nil }].compactMap { $0 }
        VStack(alignment: .leading, spacing: 3) {
            if let h = l.hold { SyncNote(text: h, kind: .warn) }
            SyncNote(text: "· " + Self.plain(L("sy.cardNote")))
            if !skipped.isEmpty { SyncNote(text: "· " + L("sy.skipped", ["x": skipped.joined(separator: ", ")])) }
        }
        Text(L("sy.cardPick")).labelStyle(10, color: Tokens.muted).padding(.top, Tokens.s2)
    }

    /// The web strings carry <code>/<b> markup.
    static func plain(_ s: String) -> String {
        s.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
    }

    var pickBar: some View {
        let shown = m.filteredPlaylists
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.s2) { sourceSeg; filterField.frame(minWidth: 140); selButtons(shown) }
            VStack(alignment: .leading, spacing: Tokens.s2) {
                sourceSeg
                HStack(spacing: Tokens.s2) { filterField; selButtons(shown) }
            }
        }
    }

    var sourceSeg: some View {
        Segmented(selection: $m.sourceFilter,
                  options: ["all", "selected", "summit", "rekordbox", "itunes"].map {
                      ($0, $0 == "selected" ? "\(SyncText.source($0)) (\(m.picks.count))" : SyncText.source($0))
                  }, compact: true)
            .fixedSize()
    }
    var filterField: some View { NativeSearchField(L("sy.filterPh"), text: $m.textFilter) }

    @ViewBuilder func selButtons(_ shown: [SyncPlaylist]) -> some View {
        FlatButton(L(m.isFiltered ? "sy.selShown" : "sy.selAll"), kind: .ghost, compact: true) {
            m.pick(shown.filter { $0.syncable > 0 }.map(\.name), true)
        }
        FlatButton(L("sy.selNone"), kind: .ghost, compact: true) {
            if m.isFiltered { m.pick(shown.map(\.name), false) } else { m.clearPicks() }
        }
        .disabled(m.picks.isEmpty)
    }

    func picker(_ l: SyncLibrary) -> some View {
        let rows = m.filteredPlaylists
        let onWatch: Set<String> = d.id == "garmin" ? Set((m.contents["garmin"]?.playlists ?? []).compactMap(\.library_name)) : []
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: []) {
                // Summit's own, Summit's copies of rekordbox playlists (the mirror, marked), rekordbox, the Music app.
                ForEach(["summit", "mirror", "rekordbox", "itunes"], id: \.self) { src in
                    let g = rows.filter { src == "mirror" ? isMirror($0) : $0.source == src && !isMirror($0) }
                    if !g.isEmpty {
                        groupHead(src)
                        ForEach(g) { p in
                            PickRow(m: m, p: p, onDevice: onWatch.contains(p.name), mirror: src == "mirror", label: label(p, mirror: src == "mirror"))
                        }
                    } else if src == "itunes", m.sourceFilter == "all" || m.sourceFilter == "itunes",
                              m.textFilter.isEmpty, l.itunes?.error == nil {
                        groupHead(src)
                        SyncNote(text: L("sy.itNone")).padding(.horizontal, 6).padding(.bottom, 6)
                    }
                }
                if rows.isEmpty {
                    Text(L("noMatches")).font(Typo.body(12)).foregroundStyle(Tokens.faint).padding(Tokens.s4)
                }
            }
        }
    }

    func groupHead(_ src: String) -> some View {
        HStack(spacing: 5) {
            if src == "mirror" { Image(systemName: MirrorIcon.folder).font(.system(size: 10)).foregroundStyle(Tokens.faint) }
            Text(src == "mirror" ? SyncText.mirrorGroup : SyncText.source(src)).labelStyle(10, color: Tokens.faint, tracking: 1.6)
        }
        .padding(.top, Tokens.s3).padding(.bottom, 4).padding(.horizontal, 6)
        .help(src == "mirror" ? Strings.mirrorTip : "")
    }

    /// A Summit playlist that is the rekordbox mirror's copy.
    func isMirror(_ p: SyncPlaylist) -> Bool {
        guard p.source == "summit", let id = p.summitID.flatMap(Int.init) else { return false }
        return playlists.playlist(id)?.isRekordboxMirror ?? false
    }

    /// Row text: "Liked" translated; mirrored playlists without the mirror's own top folder ("rekordbox › …").
    func label(_ p: SyncPlaylist, mirror: Bool) -> String {
        if p.source == "summit", p.summitID == "liked" { return SyncText.liked }
        if mirror, let id = p.summitID.flatMap(Int.init), let pl = playlists.playlist(id) {
            return (playlists.path(of: pl.folder).dropFirst() + [pl.name]).joined(separator: " › ")
        }
        return p.display
    }
}

private struct PickRow: View {
    let m: SyncModel
    let p: SyncPlaylist
    let onDevice: Bool
    var mirror = false
    var label: String
    @State private var hover = false
    var body: some View {
        let on = m.isPicked(p.name)
        let enabled = p.syncable > 0
        Button { if enabled { m.setPicked(p.name, !on) } } label: {
            HStack(spacing: Tokens.s2) {
                SyncCheck(on: on, enabled: enabled)
                Text(label).font(Typo.body(12.5)).foregroundStyle(enabled ? Tokens.text : Tokens.faint).lineLimit(1).truncationMode(.middle)
                if mirror { MirrorMark() }
                if onDevice {
                    Text(L("sy.onWatch")).font(Typo.label(9)).textCase(.uppercase).tracking(1).foregroundStyle(Tokens.green)
                }
                Spacer(minLength: Tokens.s2)
                Text("\(p.syncable)\(p.syncable != p.count ? " / \(p.count)" : "") · \(SyncFmt.bytes(p.bytes))")
                    .font(Typo.mono(11)).foregroundStyle(Tokens.muted)
            }
            .padding(.horizontal, 6).frame(height: 26)
            .background(hover && enabled ? Tokens.tint(0.04) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help(enabled ? p.name + (onDevice ? " · " + L("sy.onWatch") : "")
              : L("sync.nothingSyncable", en: "Nothing in this playlist can go to a device (streaming tracks or files outside the music folder)."))
    }
}

// MARK: Job box

struct JobBox: View {
    let m: SyncModel
    let job: SyncJob
    @State private var showLog = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: Tokens.s2) {
                Text(job.title).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.text)
                Spacer()
                if job.running {
                    FlatButton(L("cancel"), kind: .outline, compact: true) { m.cancelJob() }
                        .tip(L("sync.cancelTip", en: "Stop after the current file. What's already copied stays."))
                } else {
                    FlatButton(L("dismiss"), kind: .ghost, compact: true) { m.jobBoxVisible = false }
                }
            }
            SyncProgress(fraction: job.fraction ?? (job.running ? nil : 1), running: job.running,
                         color: job.status == "error" ? Tokens.danger : Tokens.sign)
            if job.running {
                Text("\(job.message ?? "")\(job.total > 0 ? " (\(SyncFmt.num(job.done)) / \(SyncFmt.num(job.total)))" : "")")
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.middle)
            }
            switch job.status {
            case "error": SyncNote(text: job.error ?? "", kind: .error)
            case "cancelled": SyncNote(text: L("sy.cancelled"))
            case "done" where job.kind != "plan": SyncNote(text: m.resultText(job), kind: .ok)
            default: EmptyView()
            }
            DisclosureGroup(isExpanded: $showLog) {
                SyncLog(lines: job.log ?? []).padding(.top, 4)
            } label: {
                Text(L("sy.log") + " (\(job.log?.count ?? 0))").font(Typo.small).foregroundStyle(Tokens.muted)
            }
            .tint(Tokens.muted)
        }
        .onAppear { if job.status == "error" { showLog = true } }
    }
}

// MARK: sheets

private struct PlanSheet: View {
    let m: SyncModel
    let sheet: PlanSheetModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let s = sheet.plan
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(L("sy.planTitle", ["d": SyncText.deviceName(sheet.device)])).titleStyle(15)
            if sheet.device == "fiio", s.drive_path != nil {
                Text(SyncText.drive(s.drive_path, capacity: s.capacity, free: s.free)).font(Typo.mono(12)).foregroundStyle(Tokens.hi)
                    .lineLimit(1).truncationMode(.middle)
            }
            if s.drive_known == false { SyncNote(text: SyncText.newDrive, kind: .warn) }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows(s), id: \.0) { SyncKV(key: $0.0, value: $0.1) }
                    sample(L("sy.p.addList"), s.add_sample, s.add)
                    sample(L("sy.p.delList"), s.delete_sample, s.delete)
                    sample(L("sync.p.yoursList", en: "Not from Summit, left alone"), s.yours_sample, s.yours)
                }
            }
            .frame(maxHeight: 420)
            if s.fits == false { SyncNote(text: L("sy.noSpace"), kind: .error) }
            else if s.delete_first == true, (s.delete ?? 0) > 0 {
                SyncNote(text: L("sync.deleteFirst", en: "Not enough room for both: what is removed goes before the new songs are copied."), kind: .warn)
            }
            if (s.add ?? 0) == 0 && (s.delete ?? 0) == 0 && (s.rename ?? 0) == 0 { SyncNote(text: L("sy.upToDate")) }
            HStack {
                Spacer()
                FlatButton(L("cancel"), kind: .ghost) { m.plan = nil }.keyboardShortcut(.cancelAction)
                FlatButton(L("sy.syncNow"), kind: .primary) { m.syncNow() }
                    .disabled(s.fits == false)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(Tokens.s6)
        .frame(width: 520)
        .background(Tokens.menuBg)
    }

    func rows(_ s: SyncPlan) -> [(String, String)] {
        var r: [(String, String)] = []
        let n = { (v: Int?) in SyncFmt.num(v) }
        if sheet.device == "garmin" {
            r.append((L("tab.playlists"), n(s.playlists_selected)))
            r.append((L("sy.p.tracks"), n(s.tracks_selected)))
            r.append((L("sy.p.already"), n(s.unchanged)))
            r.append((L("sy.p.send"), "\(n(s.add)) · ~\(SyncFmt.bytes(s.add_bytes))"))
            if let t = s.transcode, t > 0 { r.append((L("sy.p.transcode"), n(t))) }
            r.append((L("sy.p.remove"), n(s.delete)))
            if let v = s.replace, v > 0 { r.append((L("sy.p.replace"), n(v))) }
            if let v = s.kept_orphans, v > 0 { r.append((L("sy.p.kept"), n(v))) }
            if let v = s.playlists_delete, v > 0 { r.append((L("sy.p.plRemove"), n(v))) }
            if let v = s.unmanaged, v > 0 { r.append((L("sy.p.unmanaged"), n(v))) }
        } else {
            if let t = s.tracks { r.append((L("sy.p.cardTracks"), n(t))) }
            r.append((L("sy.p.unchanged"), n(s.unchanged)))
            r.append((L("sy.p.copy"), "\(n(s.add)) · \(SyncFmt.bytes(s.add_bytes))"))
            r.append((L("sy.p.delete"), "\(n(s.delete)) · \(SyncFmt.bytes(s.delete_bytes))"))
            if let v = s.rename, v > 0 { r.append((L("sy.p.rename"), n(v))) }
            if let v = s.kept_orphans, v > 0 { r.append((L("sy.p.kept"), n(v))) }
            if let v = s.yours, v > 0 { r.append((L("sync.p.yours", en: "Not from Summit (stays)"), n(v))) }
            r.append((L("sy.p.plWrite"), n(s.playlists_write)))
            if let v = s.playlists_delete, v > 0 { r.append((L("sy.p.plStale"), n(v))) }
            if let v = s.sidecars, v > 0 { r.append((L("sy.p.junk"), "\(n(v)) · \(SyncFmt.bytes(s.sidecar_bytes))")) }
        }
        r.append((L("sy.p.free"), SyncFmt.bytes(s.free)))
        let net = s.net ?? 0
        r.append((L("sy.p.net"), (net >= 0 ? "+" : "−") + SyncFmt.bytes(abs(net))))
        return r
    }

    @ViewBuilder func sample(_ title: String, _ list: [String]?, _ total: Int?) -> some View {
        if let list, !list.isEmpty {
            DisclosureGroup {
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(list, id: \.self) { Text($0).font(.system(size: 11, design: .monospaced)).foregroundStyle(Tokens.text).lineLimit(1) }
                    if let t = total, t > list.count { Text(L("andMore", ["n": SyncFmt.num(t - list.count)])).font(Typo.small).foregroundStyle(Tokens.muted) }
                }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            } label: { Text(title).font(Typo.body(12.5)).foregroundStyle(Tokens.muted) }
            .padding(.top, Tokens.s2)
            .tint(Tokens.muted)
        }
    }
}

/// Typed confirmation: erasing a device can't be undone.
private struct WipeSheet: View {
    let m: SyncModel
    /// As it was when the window opened: a drive swapped meanwhile is refused.
    @State private var d: SyncDeviceStatus
    @Binding var open: Bool
    @State private var typed = ""
    @FocusState private var focus: Bool

    init(m: SyncModel, d: SyncDeviceStatus, open: Binding<Bool>) {
        self.m = m; _d = State(initialValue: d); _open = open
    }
    /// Nothing on this drive is Summit's.
    private var never: Bool { d.id == "fiio" && d.known != true }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(d.id == "garmin" && d.mode != "volume" ? L("sy.purgeQ") : L("sync.wipeQ", en: "Delete Summit's music?")).titleStyle(15)
            if d.id == "fiio" || d.mode == "volume" {
                Text(SyncText.drive(d.mount, capacity: d.capacity, free: d.free)).font(Typo.mono(12)).foregroundStyle(Tokens.hi)
                    .lineLimit(1).truncationMode(.middle)
            }
            if never { SyncNote(text: SyncText.neverSynced, kind: .warn) } else {
            Text(SyncText.wipe(d)).font(Typo.body(12.5)).foregroundStyle(Tokens.text)
                .fixedSize(horizontal: false, vertical: true)
            Text(PickPanel.plain(L("sy.typeDelete"))).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
            TextField("DELETE", text: $typed)
                .textFieldStyle(.plain).font(Typo.mono(13)).padding(6)
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.danger.opacity(0.5)))
                .focused($focus)
            }
            HStack {
                Spacer()
                FlatButton(L("cancel"), kind: .ghost) { open = false }.keyboardShortcut(.cancelAction)
                if !never { FlatButton(d.id == "garmin" && d.mode != "volume" ? L("sy.purge") : L("sync.wipeGo", en: "Delete"), kind: .danger) { open = false; m.wipe(drive: d.drive) }
                    .disabled(typed != "DELETE") }
            }
        }
        .padding(Tokens.s6)
        .frame(width: 440)
        .background(Tokens.menuBg)
        .onAppear { focus = true }
    }
}
