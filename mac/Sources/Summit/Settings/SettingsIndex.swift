import AppKit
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
         SettingsEntry(section: "audio", title: AudioOutS.title, also: "device headphones speakers master phones channels output diagnostics stress test headroom crossfader curve reverse hamster thru fader"),
         SettingsEntry(section: "perform", title: FocusS.section, also: "controls controller hide eq knobs faders mix focus waveforms sidebar display"),
         SettingsEntry(section: "waveforms", title: L("wavelook.title", en: "Waveforms"), also: "perform dim decks colours colors 3-band blue display"),
         SettingsEntry(section: "library", title: L("si.library", en: "Music and devices"), also: "library folder rekordbox xml"),
         SettingsEntry(section: "phone", title: L("cmd.set.phone", en: "FiiO over Wi-Fi"), also: "jm21 phone sync wi-fi wifi"),
         SettingsEntry(section: "wifi", title: L("cmd.set.wifi", en: "Pair the FiiO"), also: "jm21 phone wi-fi wifi code"),
         SettingsEntry(section: "about", title: L("set.about"), also: "version release what's new")]
    }
    /// Rows worth finding by name.
    static var rows: [SettingsEntry] {
        [SettingsEntry(section: "database", row: "row.folder", title: L("si.folder", en: "Watched folder"), also: "rescan scan new files music"),
         SettingsEntry(section: "database", row: "row.analysis", title: L("si.analysis", en: "Track analysis"), also: "bpm key waveform pause resume"),
         SettingsEntry(section: "database", row: "row.grids", title: L("beatlab.title", en: "Beat grids"), also: "beats tempo tracker"),
         SettingsEntry(section: "database", row: "row.sections", title: L("secfuse.title2", en: "Song sections"), also: "verse chorus drop build lights stems model"),
         SettingsEntry(section: "database", row: "row.backups", title: L("core.backups", en: "Backups"), also: "copy save restore"),
         SettingsEntry(section: "perform", row: "row.syncMatches", title: AudioOutS.syncMatches, also: "sync tempo beat phase bpm match master quantize"),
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
    private static let order = ["database", "tags", "sound", "audio", "perform", "waveforms", "library", "phone", "wifi", "about"]
}

/// [r31] AppKit in a box of fixed size: as SwiftUI, a click into the field took 23 ms and each key 5-10 ms (the whole
/// Settings page laid out again). Here a key only changes the index's own rows.
struct SettingsIndexView: View {
    static let width: CGFloat = 168   // fits the free margin at 1512 pt with the default sidebar
    let m: SettingsIndexModel
    let go: (SettingsEntry) -> Void

    var body: some View {
        SettingsIndexBox(m: m, go: go)
            .frame(width: Self.width - Tokens.s4 - Tokens.s2, height: SettingsIndexPane.height)
            .padding(.leading, Tokens.s4).padding(.top, Tokens.s6)
            .frame(width: Self.width, alignment: .leading)
            .uiAnchor("settings.index")
    }
}

private struct SettingsIndexBox: NSViewRepresentable {
    let m: SettingsIndexModel
    let go: (SettingsEntry) -> Void
    func makeNSView(context: Context) -> SettingsIndexPane { SettingsIndexPane(m, go) }
    func updateNSView(_ v: SettingsIndexPane, context: Context) { v.go = go }
    func sizeThatFits(_ p: ProposedViewSize, nsView: SettingsIndexPane, context: Context) -> CGSize? {
        CGSize(width: p.width ?? SettingsIndexView.width, height: SettingsIndexPane.height)
    }
}

@MainActor final class SettingsIndexPane: NSView {
    static let rowHeight: CGFloat = 26, top: CGFloat = 28 + Tokens.s2
    static let height = top + CGFloat(SettingsIndexModel.sections.count + SettingsIndexModel.rows.count) * rowHeight
    var go: (SettingsEntry) -> Void
    let field = FlatSearchBox(prompt: L("si.find", en: "Find a setting"))
    private let m: SettingsIndexModel
    private var rows: [SettingsIndexRow] = []
    private let none = PKLabel(L("si.none", en: "Nothing here by that name."), font: RailText.body(11), color: NSTokens.muted)
    private var obs: PKObservation?

    init(_ m: SettingsIndexModel, _ go: @escaping (SettingsEntry) -> Void) {
        self.m = m; self.go = go
        super.init(frame: NSRect(x: 0, y: 0, width: SettingsIndexView.width, height: Self.height))
        wantsLayer = true
        field.debounce = 0   // a handful of rows: every key
        field.onCommit = { [weak self] q in self?.m.query = q }
        field.onSubmit = { [weak self] _ in if let self, let e = self.m.shown.first { self.go(e) } }
        addSubview(field)
        none.isHidden = true
        addSubview(none)
        for _ in 0..<(SettingsIndexModel.sections.count + SettingsIndexModel.rows.count) {
            let r = SettingsIndexRow { [weak self] e in self?.go(e) }
            rows.append(r); addSubview(r)
        }
        obs = PKObservation { [weak self] in self?.refresh() }
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    /// The free space under the rows stays the page's.
    override func hitTest(_ p: NSPoint) -> NSView? { let v = super.hitTest(p); return v === self ? nil : v }

    private func refresh() {
        let list = m.shown, current = m.current, all = m.query.isEmpty
        if field.text != m.query { field.text = m.query }
        for (i, r) in rows.enumerated() {
            r.show(i < list.count ? list[i] : nil, on: i < list.count && all && list[i].section == current)
        }
        if none.isHidden == list.isEmpty { none.isHidden = !list.isEmpty }
    }
    override func layout() {
        super.layout()
        field.frame = CGRect(x: 0, y: 0, width: bounds.width, height: 28)
        none.frame = CGRect(x: 10, y: Self.top + 5, width: bounds.width - 10, height: 16)
        for (i, r) in rows.enumerated() { r.frame = CGRect(x: 0, y: Self.top + CGFloat(i) * Self.rowHeight, width: bounds.width, height: Self.rowHeight) }
    }
}

@MainActor final class SettingsIndexRow: NSView {
    private let label = PKLabel("", font: RailText.body(12.5), color: NSTokens.muted)
    private let bar = CALayer()
    private let press: (SettingsEntry) -> Void
    private var entry: SettingsEntry?
    private var on = false, hover = false, area: NSTrackingArea?

    init(_ press: @escaping (SettingsEntry) -> Void) {
        self.press = press
        super.init(frame: .zero)
        wantsLayer = true
        label.truncates = true
        addSubview(label)
        bar.backgroundColor = NSTokens.sign.cgColor
        bar.actions = ["hidden": NSNull(), "position": NSNull(), "bounds": NSNull()]
        layer?.addSublayer(bar)
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    func show(_ e: SettingsEntry?, on: Bool) {
        guard e != entry || on != self.on else { return }
        entry = e; self.on = on
        if isHidden != (e == nil) { isHidden = e == nil; hover = false }
        ink()
    }
    private func ink() {
        guard let e = entry else { return }
        bar.isHidden = !on
        label.set(e.title, color: on ? NSTokens.hi : hover ? NSTokens.text : NSTokens.muted, font: on ? RailText.body(12.5, .medium) : RailText.body(12.5))
    }
    override func layout() {
        super.layout()
        label.frame = CGRect(x: 8, y: (bounds.height - 16) / 2, width: max(0, bounds.width - 8), height: 16)
        bar.frame = CGRect(x: 0, y: 0, width: 2, height: bounds.height)
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(a); area = a
    }
    override func mouseEntered(with event: NSEvent) { hover = true; ink() }
    override func mouseExited(with event: NSEvent) { hover = false; ink() }
    override func mouseDown(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { accessibilityPerformPress() }
    }
    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityLabel() -> String? { entry?.title }
    override func isAccessibilitySelected() -> Bool { on }
    @discardableResult override func accessibilityPerformPress() -> Bool { guard let entry else { return false }; press(entry); return true }
}
