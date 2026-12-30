import AppKit
import PerformEngine
import SummitUI

// [audioout] The "Audio output" picker: a native NSMenu built when it opens (closes on Esc and on a
// click outside, like every menu). Devices, then the layout, then the master / phones pairs.

@MainActor
enum AudioOutputMenu {
    /// The menu for the model's current state (tests read titles and states).
    static func make(_ m: AudioOutputModel, player: Bool = false) -> NSMenu {
        let menu = NSMenu(title: AudioOutS.title)
        menu.autoenablesItems = false
        if player { addPlayer(menu, m); return menu }
        menu.addItem(header(AudioOutS.devicesHeader))
        let def = m.devices.first(where: \.isDefault)
        menu.addItem(item(def.map { AudioOutS.systemDefaultNow($0.name) } ?? AudioOutS.systemDefault, on: m.choice.uid == nil) { m.choose(nil) })
        for d in m.devices {
            var title = d.name
            if d.controller != nil { title += " · " + AudioOutS.knownController }
            if d.channels > 2 { title += " · " + AudioOutS.channels(d.channels) }
            menu.addItem(item(title, on: m.choice.uid == d.uid) { m.choose(d) })
        }
        if let uid = m.choice.uid, !m.devices.contains(where: { $0.uid == uid }) {
            let i = item(AudioOutS.notConnected(m.choice.name ?? uid), on: true) {}
            i.isEnabled = false
            menu.addItem(i)
        }
        let channels = m.pickedDevice?.channels ?? m.devices.first(where: \.isDefault)?.channels ?? 2
        guard channels >= 4 || m.choice.mode == .controller else { return menu }
        menu.addItem(.separator())
        menu.addItem(header(AudioOutS.layoutHeader))
        menu.addItem(item(AudioOutS.stereo, on: m.choice.mode == .stereo) { m.setMode(.stereo) })
        menu.addItem(item(AudioOutS.controller, on: m.choice.mode == .controller) { m.setMode(.controller) })
        if m.choice.mode == .controller {
            let pairs = AudioOutputLogic.pairs(channels: max(channels, 4))
            menu.addItem(submenu(AudioOutS.masterHeader, pairs, m.choice.master) { m.setPairs(master: $0) })
            menu.addItem(submenu(AudioOutS.phonesHeader, pairs, m.choice.phones) { m.setPairs(phones: $0) })
        }
        return menu
    }

    /// [r35] Settings › Audio output › Buffer.
    static func bufferMenu(_ m: AudioOutputModel, rate: Int) -> NSMenu {
        let menu = NSMenu(title: AudioOutS.buffer)
        menu.autoenablesItems = false
        for f in AudioOutputLogic.bufferSizes {
            let standard = f == 128
            menu.addItem(item(AudioOutputLogic.bufferLabel(f, rate: rate) + (standard ? " · " + AudioOutS.bufferDefault : ""),
                              on: (m.buffer ?? 128) == f) { m.setBuffer(standard ? nil : f) })
        }
        return menu
    }

    private static func addPlayer(_ menu: NSMenu, _ m: AudioOutputModel) {
        menu.addItem(header(AudioOutS.playerTitle))
        menu.addItem(item(AudioOutS.systemDefault, on: m.playerSetting == "") { m.playerSetting = "" })
        menu.addItem(item(AudioOutS.playerSame, on: m.playerSetting == AudioOutputModel.playerFollowsPerform) {
            m.playerSetting = AudioOutputModel.playerFollowsPerform
        })
        for d in m.devices {
            menu.addItem(item(d.name, on: m.playerSetting == d.uid) { m.playerSetting = d.uid })
        }
        if !m.playerSetting.isEmpty,
           m.playerSetting != AudioOutputModel.playerFollowsPerform,
           !m.devices.contains(where: { $0.uid == m.playerSetting }) {
            let i = item(AudioOutS.notConnected(m.playerSetting), on: true) {}
            i.isEnabled = false
            menu.addItem(i)
        }
    }

    /// Pop the menu up under the pointer (the button that was just clicked).
    /// Under `v`, the control that opened it: at the mouse it could land anywhere (pressed with the keyboard or VoiceOver).
    static func show(_ m: AudioOutputModel, player: Bool = false, under v: NSView?) {
        pop(make(m, player: player), under: v)
    }

    static func pop(_ menu: NSMenu, under v: NSView?) {
        guard let v, v.window != nil else { menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil); return }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: v.isFlipped ? v.bounds.height + 2 : -2), in: v)
    }

    private static func header(_ t: String) -> NSMenuItem {
        if #available(macOS 14.0, *) { return .sectionHeader(title: t) }
        let i = NSMenuItem(title: t, action: nil, keyEquivalent: ""); i.isEnabled = false; return i
    }

    private static func item(_ t: String, on: Bool, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
        let i = ClosureMenuItem(title: t, action: run)
        i.state = on ? .on : .off
        return i
    }

    private static func submenu(_ t: String, _ pairs: [Int], _ cur: Int, _ pick: @escaping @MainActor (Int) -> Void) -> NSMenuItem {
        let i = NSMenuItem(title: "\(t) \(AudioOutputLogic.pairLabel(cur))", action: nil, keyEquivalent: "")
        let sub = NSMenu(); sub.autoenablesItems = false
        for p in pairs { sub.addItem(item(AudioOutputLogic.pairLabel(p), on: p == cur) { pick(p) }) }
        i.submenu = sub
        return i
    }
}
