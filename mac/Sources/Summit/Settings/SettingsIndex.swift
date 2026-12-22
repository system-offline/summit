import SummitUI
import SwiftUI

// [swshell] Settings' section index: every section by name on the left, the one being read lit, and a find field that also
// knows the rows inside them ("backup", "bitrate", "stems"…). Return goes to the first match.

struct SettingsEntry: Identifiable, Equatable {
    var section: String
    var row: String? = nil
    var title: String
    var also = ""
    var id: String { section + "/" + (row ?? "") }
}

@MainActor @Observable final class SettingsIndexModel {
    var query = ""
    private(set) var current = "database"
    @ObservationIgnored private var above: Set<String> = ["database"]

    static var sections: [SettingsEntry] {
        [SettingsEntry(section: "database", title: L("si.database", en: "Library database"), also: "import report rekordbox"),
         SettingsEntry(section: "tags", title: L("cmd.set.tags", en: "Tags"), also: "categories color rename merge mood genre groove"),
         SettingsEntry(section: "sound", title: L("ml.title", en: "Sound features"), also: "vibe search map similar fingerprints models"),
         SettingsEntry(section: "audio", title: AudioOutS.title, also: "device headphones speakers master phones channels output"),
         SettingsEntry(section: "library", title: L("si.library", en: "Music and devices"), also: "library folder rekordbox xml"),
         SettingsEntry(section: "phone", title: L("cmd.set.phone", en: "Phone sync"), also: "android streaming"),
         SettingsEntry(section: "wifi", title: L("cmd.set.wifi", en: "Pair a phone"), also: "android wi-fi wifi code qr"),
         SettingsEntry(section: "about", title: L("set.about"), also: "version release what's new")]
    }
    /// Rows worth finding by name.
    static var rows: [SettingsEntry] {
        [SettingsEntry(section: "database", row: "row.folder", title: L("si.folder", en: "Watched folder"), also: "rescan scan new files music"),
         SettingsEntry(section: "database", row: "row.analysis", title: L("si.analysis", en: "Track analysis"), also: "bpm key waveform pause resume"),
         SettingsEntry(section: "database", row: "row.grids", title: L("beatlab.title", en: "Beat grids"), also: "beats tempo tracker"),
         SettingsEntry(section: "database", row: "row.sections", title: L("secfuse.title2", en: "Song sections"), also: "verse chorus drop build lights stems model"),
         SettingsEntry(section: "database", row: "row.backups", title: L("core.backups", en: "Backups"), also: "copy save restore"),
         SettingsEntry(section: "library", row: "devices", title: L("set.devicesOnly", en: "Devices"), also: "garmin watch fiio jm21 card bitrate mp3 ffmpeg libmtp")]
    }
    var shown: [SettingsEntry] {
        let q = ShellCommands.split(ShellCommands.fold(query))
        guard !q.isEmpty else { return Self.sections }
        return (Self.sections + Self.rows).compactMap { e in ShellCommands.score(title: e.title, group: "", also: e.also, query: q).map { ($0, e) } }
            .sorted { $0.0 > $1.0 }.map(\.1)
    }
    func passed(_ id: String, _ on: Bool) {
        if on { above.insert(id) } else { above.remove(id) }
        let c = Self.order.last { above.contains($0) } ?? "database"
        if c != current { current = c }
    }
    private static let order = ["database", "tags", "sound", "audio", "library", "phone", "wifi", "about"]
}

struct SettingsIndexView: View {
    static let width: CGFloat = 168   // fits the free margin at 1512 pt with the default sidebar
    @Bindable var m: SettingsIndexModel
    let go: (SettingsEntry) -> Void
    @State private var hover: String?

    var body: some View {
        let list = m.shown
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").font(.system(size: 10)).foregroundStyle(Tokens.muted)
                TextField(L("si.find", en: "Find a setting"), text: $m.query).textFieldStyle(.plain).font(Typo.body(12)).foregroundStyle(Tokens.text)
                    .onSubmit { if let e = list.first { go(e) } }
                    .onExitCommand { m.query = "" }
            }
            .padding(.vertical, 6)
            .overlay(alignment: .bottom) { Hairline() }
            .padding(.bottom, Tokens.s2)
            ForEach(list) { e in
                let on = m.query.isEmpty && e.section == m.current
                Button { go(e) } label: {
                    Text(e.title).font(Typo.body(12.5, on ? .medium : .regular)).lineLimit(1)
                        .foregroundStyle(on ? Tokens.hi : hover == e.id ? Tokens.text : Tokens.muted)
                        .frame(maxWidth: .infinity, alignment: .leading).frame(height: 26)
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) { Rectangle().fill(on ? Tokens.sign : .clear).frame(width: 2) }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain).onHover { hover = $0 ? e.id : nil }
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            if list.isEmpty { Text(L("si.none", en: "Nothing here by that name.")).font(Typo.small).foregroundStyle(Tokens.muted) }
        }
        .frame(width: Self.width - Tokens.s4 - Tokens.s2)
        .padding(.leading, Tokens.s4).padding(.top, Tokens.s6)
        .frame(width: Self.width, alignment: .leading)
        .uiAnchor("settings.index")
    }
}
