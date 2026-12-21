import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Loudness: the library's levels from Summit's own analysis, outliers and playlists of them. (This route was the
/// rekordbox Tagging screen; rekordbox reading was dropped on 2026-12-18 and only loudness stayed.)
struct TaggingScreen: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let m = TaggingModel.shared(for: app.api)
        LoudnessView(m: m)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(Tokens.bg)
            // Read-only polling while the screen is open: every 1.5 s while analysis measures, else every 10 s.
            .screenTask {   // [fixedlayout] only while shown (kept alive)
                await m.loadLoudness()
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(m.loud?.job.running == true ? 1.5 : 10))
                    if Task.isCancelled { break }
                    await m.loadLoudness()
                }
            }
    }
}
