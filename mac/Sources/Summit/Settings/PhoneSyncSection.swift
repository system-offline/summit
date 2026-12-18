import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › Phone sync (built in): Summit serves the phone itself. On/off for the Wi-Fi listener
/// (port 8767, advertised over Bonjour), whether it's running and where, why it isn't, and the optional localhost
/// port that `tailscale serve` forwards to. Pairing (code, devices) is the Wi-Fi sync section below.
struct PhoneSyncSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("ps.title", en: "Phone sync (built in)", ja: "スマホ同期 (内蔵)")) {
                if let s = app.core.services?.status { SyncLED(on: s.running) }
            }
            Text(L("ps.sub", en: "Summit serves your phone and the JM21 itself: library, playlists, likes, audio and art, over Wi-Fi.",
                   ja: "Summit 自身がスマホと JM21 にライブラリ・プレイリスト・お気に入り・音声・アートワークを Wi-Fi で配信します。"))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)
            if let ns = app.core.services {
                content(ns)
            } else {
                SyncNote(text: L("ps.noCore", en: "Needs Summit's library database (Settings › Library database).", ja: "Summit のライブラリ データベースが必要です (設定 › ライブラリ データベース)。"))
            }
        }
        .task {
            while !Task.isCancelled {
                await app.core.services?.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    @ViewBuilder func content(_ ns: NativeServices) -> some View {
        let s = ns.status
        SyncOption(L("ps.on", en: "Serve the phone from this app", ja: "このアプリからスマホに配信"), subtitle: where_(s)) {
            Segmented(selection: Binding(get: { ns.settings.phone }, set: { v in Task { await ns.setPhone(v) } }),
                      options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
        }
        ForEach(Array((s?.errors ?? []).enumerated()), id: \.offset) { _, e in
            SyncNote(text: explain(e), kind: .error).padding(.bottom, 4)
        }
        SyncOption(L("ps.ts", en: "Tailscale (away from home)", ja: "Tailscale (外出先から)"),
                   subtitle: L("ps.tsSub", en: "Also answer on 127.0.0.1:8766, where `tailscale serve --bg 8766` forwards the phone.",
                               ja: "127.0.0.1:8766 でも応答します (`tailscale serve --bg 8766` の転送先)。")) {
            Segmented(selection: Binding(get: { ns.settings.tailscale }, set: { v in Task { await ns.setTailscale(v) } }),
                      options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
                .disabled(!ns.settings.phone)
        }
        if let e = ns.lastError { SyncNote(text: e, kind: .error).padding(.top, 4) }
    }

    func where_(_ s: NSPhoneStatus?) -> String {
        guard let s else { return "" }
        guard s.running else { return L("ps.offSub", en: "Off: the phone and the JM21 can't reach this Mac.", ja: "オフ: スマホと JM21 はこの Mac に接続できません。") }
        let addrs = (s.addresses ?? []).isEmpty ? "?" : (s.addresses ?? []).joined(separator: ", ")
        var t = L("ps.where", en: "On as “{n}” at {a}:{p}", ja: "「{n}」として {a}:{p} で稼働中", ["n": s.name ?? "", "a": addrs, "p": "\(s.port ?? 8767)"])
        if s.bonjour == true { t += " · " + L("ps.bonjour", en: "found automatically on the Wi-Fi", ja: "Wi-Fi で自動検出") }
        if let lp = s.local_port { t += " · Tailscale 127.0.0.1:\(lp)" }
        return t
    }

    /// The listener's own error, plus what to do about the usual one (another program holds the port).
    func explain(_ e: String) -> String {
        let l = e.lowercased()
        if l.contains("in use") {
            return e + " — " + L("ps.inUse", en: "another program is using that port (an old Summit helper or a second copy of Summit?). Quit it and turn this off and on again.",
                                 ja: "別のプログラムがそのポートを使っています (古い Summit ヘルパーや 2 つ目の Summit?)。終了してから、オフ→オンにしてください。")
        }
        return e
    }
}
