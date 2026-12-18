import SummitKit
import SummitUI
import SwiftUI

/// Sync › Phone: streaming copies, what the phone keeps offline, the connection (keep awake, Tailscale), Wi-Fi pairing.
struct PhonePanel: View {
    let m: SyncModel
    @Environment(AppModel.self) private var app
    @State private var showLog = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s6) {
            VStack(alignment: .leading, spacing: 4) {
                Text(SyncText.deviceName("phone")).titleStyle(18)
                Text(L("sync.phoneIntro", en: "The Summit app on Android plays from this Mac: over Tailscale anywhere, or over Wi-Fi at home. Pair it once with the code below.",
                       ja: "Android の Summit アプリはこの Mac から再生します。外では Tailscale、家では Wi-Fi 経由。下のコードで一度ペアリングしてください。"))
                    .font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            streaming
            Hairline()
            connection
            Hairline()
            if app.api.isLocal {
                LanPairingSection(m: m)
            } else {
                SyncHead(L("set.wifi"))
                SyncNote(text: SyncText.localOnlyMessage(app.api.hostLabel))
            }
        }
        .task {
            // Streaming job progress: refresh every 2 s while this panel is open (5 s when idle).
            while !Task.isCancelled {
                await m.loadPhone()
                try? await Task.sleep(for: .seconds(m.stream?.job.running == true ? 2 : 5))
            }
        }
    }

    // MARK: streaming copies

    @ViewBuilder var streaming: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            SyncHead(L("part.stream")) { statusBadge }
            Text(L("part.stream.sub")).font(Typo.small).foregroundStyle(Tokens.muted)
            if let s = m.stream {
                coverageRow(L("st.low"), s.coverage["low"])
                coverageRow(L("st.high"), s.coverage["high"])
                let todo = s.coverage.values.reduce(0) { $0 + max($1.total - $1.ready, 0) }
                HStack(spacing: Tokens.s2) {
                    if s.job.running {
                        FlatButton(L("stop"), icon: "stop.fill", compact: true) { m.streamCopies(false) }
                    } else {
                        FlatButton(L("st.run", ["n": SyncFmt.num(todo)]), icon: "play.fill", compact: true) { m.streamCopies(true) }
                            .disabled(todo == 0)
                    }
                    Text(L("st.hint")).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                }
                .padding(.top, 4)
                if s.job.running {
                    SyncProgress(fraction: s.job.fraction)
                    Text("\(s.job.stage ?? "")\(s.job.total.map { " \(SyncFmt.num(s.job.done)) / \(SyncFmt.num($0))" } ?? "")")
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
                if case let log = s.job.log, !log.isEmpty {
                    DisclosureGroup(isExpanded: $showLog) { SyncLog(lines: log, height: 110) } label: {
                        Text(L("sy.log")).font(Typo.small).foregroundStyle(Tokens.muted)
                    }
                    .tint(Tokens.muted)
                }
                if let o = s.offline {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(L("st.offline2")).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                        Text(L("st.offlineN", ["n": SyncFmt.num(o.tracks), "g": String(format: "%.1f", Double(o.bytes) / 1_073_741_824),
                                               "b": String(format: "%.0f", Double(o.budget_mb) / 1024)]))
                            .font(Typo.mono(12)).foregroundStyle(Tokens.text)
                        Text(L("st.offlineHint", ["d": o.oldest_added.map { Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .omitted) } ?? "—"]))
                            .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.top, Tokens.s2)
                }
            } else if let e = m.streamError {
                SyncNote(text: e, kind: .error)
            } else {
                SyncProgress(fraction: nil, height: 2)
            }
        }
    }

    @ViewBuilder var statusBadge: some View {
        if let s = m.stream {
            let todo = s.coverage.values.reduce(0) { $0 + max($1.total - $1.ready, 0) }
            let relayed = (s.tailscale?["peers"]?.array ?? []).contains { $0["online"]?.bool == true && $0["direct"]?.bool == false }
            let (t, c): (String, Color) = s.job.running ? ("…", Tokens.tube) : relayed ? ("!", Color(syncHex: 0xFFC46B)) : todo > 0 ? (SyncFmt.num(todo), Tokens.muted) : ("✓", Tokens.green)
            Text(t).font(Typo.mono(12)).foregroundStyle(c)
                .help(todo > 0 ? L("sync.copiesToMake", en: "{n} copies still to make", ja: "残り {n} 件の変換", ["n": SyncFmt.num(todo)]) : "")
        }
    }

    func coverageRow(_ title: String, _ c: StreamInfo.Coverage?) -> some View {
        let r = c?.ready ?? 0, t = c?.total ?? 0
        return VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title).font(Typo.body(12.5)).foregroundStyle(Tokens.text)
                Spacer()
                Text("\(SyncFmt.num(r)) / \(SyncFmt.num(t)) · \(t > 0 ? Int((Double(r) / Double(t) * 100).rounded(.down)) : 0)%")
                    .font(Typo.mono(11.5)).foregroundStyle(Tokens.muted)
            }
            SyncProgress(fraction: t > 0 ? Double(r) / Double(t) : 0, running: false, color: Tokens.cyan, height: 2)
        }
    }

    // MARK: connection

    @ViewBuilder var connection: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("st.path"))
            if let a = m.stream?.awake {
                SyncOption(a.keep_awake ? (a.active ? L("st.awakeOn") : L("st.awakeFail")) : L("st.awakeOff"), subtitle: L("st.awakeHint")) {
                    Segmented(selection: Binding(get: { a.keep_awake }, set: { m.setKeepAwake($0) }),
                              options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
                }
            }
            tailscale.padding(.top, Tokens.s2)
        }
    }

    @ViewBuilder var tailscale: some View {
        if let ts = m.stream?.tailscale {
            let peers = ts["peers"]?.array ?? []
            VStack(alignment: .leading, spacing: 4) {
                Text("Tailscale").font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                if ts["installed"]?.bool == false { SyncNote(text: L("st.noTs")) }
                else if let e = ts["error"]?.string { SyncNote(text: e, kind: .error) }
                else if peers.isEmpty { SyncNote(text: L("st.noPhone")) }
                ForEach(Array(peers.enumerated()), id: \.offset) { _, p in
                    let online = p["online"]?.bool == true, direct = p["direct"]?.bool == true
                    HStack(spacing: 6) {
                        SyncLED(on: online)
                        Text(p["name"]?.string ?? "?").font(Typo.body(12.5)).foregroundStyle(Tokens.text)
                        Text(p["os"]?.string ?? "").font(Typo.small).foregroundStyle(Tokens.faint)
                        Spacer()
                        Text(!online ? L("st.offline") : direct ? L("st.direct") : L("st.relay", ["r": p["relay"]?.string ?? "?"]))
                            .font(Typo.small).foregroundStyle(!online ? Tokens.faint : direct ? Tokens.green : Color(syncHex: 0xFFC46B))
                    }
                    .padding(.vertical, 3)
                }
                if peers.contains(where: { $0["online"]?.bool == true && $0["direct"]?.bool == false }) {
                    SyncNote(text: L("st.relayHint"), kind: .warn)
                }
            }
        }
    }
}

/// Wi-Fi sync (LAN pairing) for the phone and the JM21: on/off, the 6-digit code, paired devices, the app update offered.
/// Shown in Sync › Phone and Settings › Wi-Fi sync.
struct LanPairingSection: View {
    let m: SyncModel
    @State private var forgetting: LanInfo.Device?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("set.wifi"))
            Text(L("set.wifiSub")).font(Typo.small).foregroundStyle(Tokens.muted).padding(.bottom, 6)
            if let w = m.lan {
                SyncOption(L("set.wifiOn"),
                          subtitle: w.enabled ? L("set.wifiWhere", ["n": w.name ?? "", "a": ((w.addresses ?? []).isEmpty ? "?" : (w.addresses ?? []).joined(separator: ", ")) + ":\(w.port)"])
                            : L("sync.wifiOffSub", en: "Off: the phone and the JM21 can't reach this Mac over Wi-Fi.", ja: "オフ: スマホと JM21 は Wi-Fi でこの Mac に接続できません。")) {
                    Segmented(selection: Binding(get: { w.enabled }, set: { m.setLan(enabled: $0) }),
                              options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
                }
                SyncOption(L("set.wifiCode"), subtitle: L("set.wifiCodeSub")) {
                    HStack(spacing: Tokens.s3) {
                        Text(w.enabled ? spaced(w.code) : "—")
                            .font(.system(size: 24, weight: .semibold, design: .monospaced)).foregroundStyle(Tokens.hi)
                            .shadow(color: Tokens.sign.opacity(0.7), radius: 6)
                            .textSelection(.enabled)
                        FlatButton(L("set.wifiNew"), compact: true) { m.setLan(newCode: true) }
                            .disabled(!w.enabled)
                            .tip(L("sync.newCodeTip", en: "Make a new code. Devices already paired stay paired.", ja: "新しいコードを作ります。ペアリング済みのデバイスはそのままです。"))
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    Text(L("sync.paired", en: "Paired devices", ja: "ペアリング済みのデバイス")).labelStyle(10, color: Tokens.faint)
                        .padding(.top, Tokens.s3).padding(.bottom, 4)
                    if w.devices.isEmpty {
                        SyncNote(text: L("set.wifiNone") + ". " + L("sync.pairHow", en: "On the phone or JM21: Summit › Settings › Wi-Fi sync › Pair, then type the code above.", ja: "スマホまたは JM21 で: Summit › 設定 › Wi-Fi 同期 › ペアリング を開き、上のコードを入力してください。"))
                    }
                    ForEach(Array(w.devices.enumerated()), id: \.offset) { _, d in
                        HStack(spacing: Tokens.s3) {
                            SyncLED(on: (d.seen ?? 0) > Date().timeIntervalSince1970 - 600)
                            Text(d.name).font(Typo.body(12.5)).foregroundStyle(Tokens.text)
                            Spacer()
                            Text(L("set.wifiSeen", ["t": SyncFmt.date(d.seen)])).font(Typo.small).foregroundStyle(Tokens.muted)
                            FlatButton(L("set.wifiForget"), kind: .ghost, compact: true) { forgetting = d }
                        }
                        .padding(.vertical, 5)
                        .overlay(alignment: .top) { Hairline(color: Tokens.lineSoft) }
                    }
                }
                Group {
                    if let a = w.apk, (a.versionCode ?? 0) > 0 {
                        SyncNote(text: L("set.wifiApk", ["v": SettingsVersion.short(a.versionName ?? "?"), "t": SyncFmt.date(a.built)]))
                            .help(a.versionName ?? "")
                    } else {
                        SyncNote(text: L("sync.noApk", en: "No Android build on this Mac, so devices aren't offered an update.", ja: "この Mac に Android ビルドがないため、デバイスへの更新配信はありません。"))
                    }
                }
                .padding(.top, Tokens.s3)
            } else if let e = m.lanError {
                SyncNote(text: e, kind: .error)
            } else {
                SyncProgress(fraction: nil, height: 2)
            }
        }
        .confirmationDialog(L("sync.forgetQ", en: "Forget {x}?", ja: "{x} を解除しますか？", ["x": forgetting?.name ?? ""]),
                            isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } })) {
            Button(L("set.wifiForget"), role: .destructive) { if let d = forgetting { m.forget(d) }; forgetting = nil }
            Button(L("cancel"), role: .cancel) { forgetting = nil }
        } message: {
            Text(L("sync.forgetMsg", en: "It stops syncing until it pairs again with the code.", ja: "コードで再度ペアリングするまで同期しなくなります。"))
        }
    }

    func spaced(_ code: String) -> String { code.count == 6 ? "\(code.prefix(3)) \(code.suffix(3))" : code }
}
