import SummitUI
import SwiftUI

// Temporary stand-ins (replaced by the real views in their own files).
struct LightTimeline: View {
    var compact = false
    var body: some View { EmptyState("Coming next", symbol: "timeline.selection") }
}
struct LightShowsPanel: View {
    var narrow = false
    var body: some View { EmptyState("Coming next", symbol: "list.bullet") }
}
struct LightGenerateSheet: View {
    var ids: [String]
    var body: some View { EmptyState("Coming next") }
}
