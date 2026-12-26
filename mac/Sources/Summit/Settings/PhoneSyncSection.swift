import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › FiiO over Wi-Fi: Summit serves the JM21 itself. On/off for the Wi-Fi listener (port 8767, advertised
/// over Bonjour), whether it's running and where, and why it isn't. Pairing (code, devices) is the Wi-Fi sync section below.
struct PhoneSyncSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("ps.title", en: "FiiO over Wi-Fi")) {
                if let s = app.core.services?.status { SyncLED(on: s.running) }
            }
            Text(L("ps.sub", en: "Summit serves the JM21 itself over Wi-Fi: library, playlists, likes, audio and art."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)
            if let ns = app.core.services {
                content(ns)
            } else {
                SyncNote(text: L("ps.noCore", en: "Needs Summit's library database (Settings › Library database)."))
            }
        }
        .screenTask {   // [swshell] only while Settings is shown: it is kept alive, a plain .task went on behind every screen
            while !Task.isCancelled {
                SettingsPolls.hit("phoneSync")
                await app.core.services?.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    @ViewBuilder func content(_ ns: NativeServices) -> some View {
        let s = ns.status
        SyncOption(L("ps.on", en: "Serve the JM21 from this Mac"), subtitle: where_(s)) {
            Segmented(selection: Binding(get: { ns.settings.phone }, set: { v in Task { await ns.setPhone(v) } }),
                      options: [(false, L("set.off")), (true, L("set.on"))], compact: true).fixedSize()
        }
        ForEach(Array((s?.errors ?? []).enumerated()), id: \.offset) { _, e in
            SyncNote(text: explain(e), kind: .error).padding(.bottom, 4)
        }
        if let e = ns.lastError { SyncNote(text: e, kind: .error).padding(.top, 4) }
    }

    func where_(_ s: NSPhoneStatus?) -> String {
        guard let s else { return "" }
        guard s.running else { return L("ps.offSub", en: "Off: the JM21 can't reach this Mac.") }
        let addrs = (s.addresses ?? []).isEmpty ? "?" : (s.addresses ?? []).joined(separator: ", ")
        var t = L("ps.where", en: "On as “{n}” at {a}:{p}", ["n": s.name ?? "", "a": addrs, "p": "\(s.port ?? 8767)"])
        if s.bonjour == true { t += " · " + L("ps.bonjour", en: "found automatically on the Wi-Fi") }
        return t
    }

    /// The listener's own error, plus what to do about the usual one (another program holds the port).
    func explain(_ e: String) -> String {
        let l = e.lowercased()
        if l.contains("in use") {
            return e + " — " + L("ps.inUse", en: "another program is using that port (an old Summit helper or a second copy of Summit?). Quit it and turn this off and on again.")
        }
        return e
    }
}
