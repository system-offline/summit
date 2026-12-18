import SummitUI
import SwiftUI

/// The one marker for things mirrored from rekordbox (folders and playlists that Summit copies from rekordbox and
/// overwrites on the next mirror). Use it everywhere a mirrored item is listed (Playlists, Perform, Sync) so the
/// user's own "BRR Oct" and rekordbox's copy never look the same.
struct MirrorMark: View {
    var size: CGFloat = 9
    var body: some View {
        Image(systemName: "r.square")
            .font(.system(size: size, weight: .medium))
            .foregroundStyle(Tokens.tube.opacity(0.8))
            .tip(Strings.mirrorTip)
            .accessibilityLabel(Strings.mirrorTip)
    }
}

/// Icon for a mirrored rekordbox folder (vs "folder" for the user's own).
enum MirrorIcon {
    static let folder = "folder.badge.gearshape"
}

extension Strings {
    @MainActor static var mirrorTip: String {
        L("shell.mirrorTip", en: "Mirrored from rekordbox: changes here are replaced by the next mirror",
          ja: "rekordbox からのミラー：ここでの変更は次のミラーで置き換わります")
    }
    @MainActor static var mirrorFolderName: String { L("shell.mirrorFolder", en: "rekordbox (mirror)", ja: "rekordbox（ミラー）") }
}
