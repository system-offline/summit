import SummitKit
import SummitUI
import SwiftUI

/// For features that only work on the Mac that runs the Summit service (device sync, LAN admin, Perform, starting
/// the service): show this instead when `model.isLocalServer` is false (SUMMIT_SERVER points elsewhere) or the server
/// answered 403. PARITY decision 4.
struct LocalOnlyState: View {
    var feature: String
    @Environment(AppModel.self) private var model
    var body: some View {
        EmptyState(L("local.title", en: "Only on the Mac that runs Summit", ja: "Summit を動かしている Mac でのみ"),
                   symbol: "desktopcomputer",
                   message: L("local.msg", en: "{f} works on the Mac where the Summit service runs. This app is connected to {s}.",
                              ja: "{f} は Summit サービスが動いている Mac でのみ使えます。このアプリの接続先: {s}",
                              ["f": feature, "s": model.server.serverLabel]))
    }
}
