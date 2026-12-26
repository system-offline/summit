import SummitKit
import SummitUI
import SwiftUI

/// Sync › FiiO over Wi-Fi: keep the Mac awake for it, and pairing.
struct PhonePanel: View {
    let m: SyncModel
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s6) {
            VStack(alignment: .leading, spacing: 4) {
                Text(SyncText.deviceName("phone")).titleStyle(18)
                Text(L("sync.fiioWifiIntro", en: "The Summit app on the JM21 copies your library from this Mac over Wi-Fi. Pair it once with the code below."))
                    .font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            connection
            Hairline()
            if app.api.isLocal {
                LanPairingSection(m: m)
            } else {
                SyncHead(L("set.wifi"))
                SyncNote(text: SyncText.localOnlyMessage(app.api.hostLabel))
            }
        }
        .screenTask {   // [swshell] Sync is kept alive: not while another screen shows
            while !Task.isCancelled {
                await m.loadPhone()
                try? await Task.sleep(for: .seconds(5))
            }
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
        }
    }

}

/// Wi-Fi sync (LAN pairing) for the JM21: on/off, the 6-digit code, paired devices, the app update offered.
/// Shown in Sync › FiiO over Wi-Fi and Settings › Wi-Fi sync.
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
                            : L("sync.wifiOffSub", en: "Off: the JM21 can't reach this Mac over Wi-Fi.")) {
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
                            .tip(L("sync.newCodeTip", en: "Make a new code. Devices already paired stay paired."))
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    Text(L("sync.paired", en: "Paired devices")).labelStyle(10, color: Tokens.faint)
                        .padding(.top, Tokens.s3).padding(.bottom, 4)
                    if w.devices.isEmpty {
                        SyncNote(text: L("set.wifiNone") + ". " + L("sync.pairHow", en: "On the JM21: Summit › Settings › Wi-Fi sync › Pair, then type the code above."))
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
                        SyncNote(text: L("sync.noApk", en: "No Android build on this Mac, so devices aren't offered an update."))
                    }
                }
                .padding(.top, Tokens.s3)
            } else if let e = m.lanError {
                SyncNote(text: e, kind: .error)
            } else {
                SyncProgress(fraction: nil, height: 2)
            }
        }
        .confirmationDialog(L("sync.forgetQ", en: "Forget {x}?", ["x": forgetting?.name ?? ""]),
                            isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } })) {
            Button(L("set.wifiForget"), role: .destructive) { if let d = forgetting { m.forget(d) }; forgetting = nil }
            Button(L("cancel"), role: .cancel) { forgetting = nil }
        } message: {
            Text(L("sync.forgetMsg", en: "It stops syncing until it pairs again with the code."))
        }
    }

    func spaced(_ code: String) -> String { code.count == 6 ? "\(code.prefix(3)) \(code.suffix(3))" : code }
}
