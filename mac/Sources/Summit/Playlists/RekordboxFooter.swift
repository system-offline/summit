import SummitKit
import SummitUI
import SwiftUI

/// Sidebar footer: export to rekordbox / CDJ (the native Export sheet, perform/export). Summit never reads or writes
/// rekordbox's own database; the old import / mirror controls went with the Python helper (2026-12-18).
struct RekordboxFooter: View {
    let select: (String) -> Void

    var body: some View {
        HStack {
            ExpOpenButton()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
    }
}
