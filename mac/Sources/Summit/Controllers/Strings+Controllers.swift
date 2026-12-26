import SummitUI

/// Controllers screen strings (EN/JA).
@MainActor
enum CtlS {
    static var title: String { L("ctl.title", en: "Controllers") }
    static var tabMidi: String { L("ctl.tab.midi", en: "MIDI controllers") }
    static var tabLink: String { L("ctl.tab.link", en: "Pro DJ Link") }
    static var devices: String { L("ctl.devices", en: "Detected") }
    static var noPorts: String { L("ctl.noports", en: "No MIDI controller found. Plug one in over USB, or pair a Bluetooth one in Audio MIDI Setup › MIDI Studio.") }
    static var connect: String { L("ctl.connect", en: "Connect") }
    static var connected: String { L("ctl.connected", en: "Connected") }
    static var notPlugged: String { L("ctl.notplugged", en: "Not plugged in") }
    static var mapFromRekordbox: String { L("ctl.rbmap", en: "Map from rekordbox") }
    static var isOff: String { L("ctl.isoff", en: "Off") }
    static var showUnit: String { L("ctl.showunit", en: "Click to see and change its mapping") }
    static var learnDecks: String { L("ctl.learndecks", en: "Decks") }
    static var azNote: String { L("ctl.az", en: "Handled by the XDJ-AZ integration (Perform)") }
    static var audioOffShort: String { L("ctl.audiooff.short", en: "Audio is off: nothing connected.") }   // [fixlight]
    static var needsAudio: String { L("ctl.needsaudio", en: "Controllers run inside Perform's engine. Start audio to connect one, watch its messages and learn controls.") }
    static var startAudio: String { L("ctl.startaudio", en: "Start audio") }
    static var maps: String { L("ctl.maps", en: "Mappings") }
    static var builtinMaps: String { L("ctl.builtin", en: "Built in") }
    static var savedMaps: String { L("ctl.saved", en: "Yours") }
    static var noSaved: String { L("ctl.nosaved", en: "Maps you learn or import are saved here. Drop a .json map on this window to import it.") }
    static var use: String { L("ctl.use", en: "Use") }
    static var importFile: String { L("ctl.importfile", en: "Import…") }
    static var export: String { L("ctl.export", en: "Export…") }
    static var undo: String { L("ctl.undo", en: "Undo") }
    static var rekordbox: String { L("ctl.rb", en: "From rekordbox") }
    static var rekordboxHelp: String { L("ctl.rbhelp", en: "rekordbox's own maps for Pioneer DJ controllers, read from its app (read-only). Pick yours to get a first map, then fix anything with learn.") }
    static var rekordboxMissing: String { L("ctl.rbmissing", en: "rekordbox 7 isn't installed, so its maps aren't available.") }
    static var filter: String { L("ctl.filter", en: "Filter") }
    static var monitor: String { L("ctl.monitor", en: "Press a control to see what it does") }
    static var monitorEmpty: String { L("ctl.monitorempty", en: "Nothing yet. Move any knob, fader or button on the controller.") }
    static var functions: String { L("ctl.functions", en: "Summit functions") }
    static var functionsHelp: String { L("ctl.functionshelp", en: "Click a cell, then move a control to assign it. Esc cancels. × removes a control. Changes are saved as you go.") }
    static var learnArmed: String { L("ctl.armed", en: "Move a control on the controller…") }
    static var cancel: String { L("ctl.cancel", en: "Cancel") }
    static var noMap: String { L("ctl.nomap", en: "No mapping active") }
    static var unmappedTitle: String { L("ctl.unmapped", en: "Not mapped") }
    static var global: String { L("ctl.global", en: "Global") }
    static var shift: String { L("ctl.shift", en: "Shift") }
    static var noCommand: String { L("ctl.nocommand", en: "no command") }
    static var linkHelp: String { L("ctl.linkhelp", en: "Follow CDJs and XDJs on the network so the lights can follow another DJ. Summit only listens: it never announces itself or sends anything to the players.") }
    static var listen: String { L("ctl.listen", en: "Listen") }
    static var simulate: String { L("ctl.simulate", en: "Simulate players") }
    static var stop: String { L("ctl.stop", en: "Stop") }
    static var noPlayers: String { L("ctl.noplayers", en: "No players heard yet. Connect this Mac to the same network (or switch) as the CDJs. Players send beats only while a track plays.") }
    static var linkOff: String { L("ctl.linkoff", en: "Not listening.") }
    static var encryption: String { L("ctl.encryption", en: "Players updated to AlphaTheta's 2026 security firmware (CDJ-3000 3.64+, CDJ-3000X) may encrypt Pro DJ Link. If packets arrive but can't be read, they are counted under \"unreadable\".") }
    static var players: String { L("ctl.players", en: "Players") }
    static var devicesOnLink: String { L("ctl.linkdevices", en: "Devices") }
    static var lightingDecks: String { L("ctl.lightdecks", en: "Lighting follows") }
    static var auto: String { L("ctl.auto", en: "Auto") }
    static var match: String { L("ctl.match", en: "Find in library") }
    static var packets: String { L("ctl.packets", en: "Packets") }
    static var onAir: String { L("ctl.onair", en: "on air") }
    static var offAir: String { L("ctl.offair", en: "off air") }
    static var playing: String { L("ctl.playing", en: "playing") }
    static var stopped: String { L("ctl.stopped", en: "stopped") }
    static var adopt: String { L("ctl.adopt", en: "Use this map") }
    static var close: String { L("ctl.close", en: "Close") }
    static func connectedWith(_ p: String, _ m: String) -> String { L("ctl.connwith", en: "{p} connected with \"{m}\"", ["p": p, "m": m]) }
    static func earlier(_ m: String, _ n: Int) -> String { n == 1 ? L("ctl.earlier", en: "{m} (earlier)", ["m": m]) : L("ctl.earlierN", en: "{m} (earlier {n})", ["m": m, "n": n]) }
    static func keptEarlier(_ m: String) -> String { L("ctl.keptEarlier", en: "Your map from before is kept as \"{m}\"", ["m": m]) }
    static func deleted(_ m: String) -> String { L("ctl.deleted", en: "Deleted \"{m}\"", ["m": m]) }
    static func using(_ m: String) -> String { L("ctl.using", en: "Using \"{m}\"", ["m": m]) }
    static func myCopy(_ m: String) -> String { L("ctl.mycopy", en: "{m} (mine)", ["m": m]) }
    static func exported(_ f: String) -> String { L("ctl.exported", en: "Exported {f}", ["f": f]) }
    static func imported(_ m: String) -> String { L("ctl.imported", en: "Imported \"{m}\"", ["m": m]) }
    static func importFailed(_ e: String) -> String { L("ctl.importfailed", en: "Couldn't import: {e}", ["e": e]) }
    static func importSummary(_ a: Int, _ l: Int, _ u: Int) -> String {
        L("ctl.importsum", en: "{a} controls and {l} lights mapped; {u} rekordbox functions have no Summit equivalent.", ["a": a, "l": l, "u": u])
    }
    static func mapInfo(_ n: Int, _ o: Int) -> String { L("ctl.mapinfo", en: "{n} controls · {o} lights", ["n": n, "o": o]) }
}
