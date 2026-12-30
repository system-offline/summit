import AppKit
import Foundation
import Observation
import PerformEngine
import SummitKit
import SummitUI

/// Controllers screen state: detected MIDI controllers, the active mapping, the live monitor, MIDI learn with undo,
/// saved/imported maps (JSON files in ~/summit/data/controllers), the rekordbox importer, and the Pro DJ Link
/// listener. Talks to the engine only through `pe_controller_call` (PerformEngine/Controllers.swift).
@MainActor @Observable
final class CtlModel {
    static let shared = CtlModel()

    private(set) var actions: [ControllerAction] = []
    private(set) var state: ControllerEngineState?
    private(set) var map: ControllerMapDoc?
    /// The map picked to look at while audio is off (its id).
    var previewID: String?
    /// The map the screen shows: the controller's own, or with audio off one of the saved or built-in ones to look at.
    var shownMap: ControllerMapDoc? {
        if audioOn { return map }
        return (saved + builtin).first { $0.id == previewID } ?? saved.first ?? builtin.first
    }
    private(set) var monitor: [ControllerMonitorEntry] = []
    private(set) var saved: [ControllerMapDoc] = []
    private(set) var builtin: [ControllerMapDoc] = []
    private(set) var rekordboxFiles: [RekordboxCSVFile] = []
    private(set) var rekordboxError: String?
    var importReport: RekordboxImport?
    private(set) var undoStack: [[ControllerBinding]] = []
    private(set) var message: String?
    private(set) var error: String?
    /// [units] Every controller, and the one whose map, messages and learning the screen shows (0: the main one).
    private(set) var units: [ControllerUnit] = []
    private(set) var unit = 0
    /// The two decks in the function table's columns (0: A B, 1: C D, 2: E F).
    var deckPair = 0
    private(set) var link: ProLinkState?
    private(set) var linkMatch: [Int: ProLinkMatchResult] = [:]

    @ObservationIgnored private var lastSeq: UInt64 = 0
    @ObservationIgnored private var lastRevision: UInt64?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private(set) var visible = 0

    var engine: Engine? { PerformModel.shared.engine }
    var audioOn: Bool { PerformModel.shared.audioOn }
    var learning: ControllerLearnTarget? { state?.learn.armed }

    /// `SUMMIT_CONTROLLERS_DIR` (tests) or ~/summit/data/controllers.
    static var dir: URL {
        if let d = ProcessInfo.processInfo.environment["SUMMIT_CONTROLLERS_DIR"] { return URL(fileURLWithPath: d) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/controllers")
    }

    // MARK: lifecycle

    func appear() {
        visible += 1
        // [akdecks] Showing the screen reads nothing on main: the function list, built-in / saved maps, rekordbox's
        // MIDI mapping list and the engine state are read on a background queue and applied when they differ (the
        // switch to Controllers took 260 ms). Snapshots read at once (the demo needs them).
        if PerformModel.isSnapshot {
            if actions.isEmpty {
                actions = (try? ControllerAPI.call(nil, "actions", as: [ControllerAction].self)) ?? []
                builtin = (try? ControllerAPI.call(nil, "builtin", as: [ControllerMapDoc].self)) ?? []
            }
            loadSaved()
            loadRekordboxList()
            demoIfRequested()
            poll()
        } else {
            loadInBackground()
            pollInBackground()
        }
        if timer == nil {
            // [akdecks] The 10 Hz poll reads off the main thread (three engine JSON calls and a CoreMIDI port scan per
            // tick were ~14 ms frames on an idle Controllers screen); only the changes are applied on main.
            timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in // ADR-0009
                MainActor.assumeIsolated { CtlModel.shared.pollInBackground() }
            }
        }
    }

    /// [akdecks] Reads the function list, maps and rekordbox's map list in the background before the first visit (the
    /// AppKit screen's idle build), so the first show has its rows. No timer, no engine state.
    func preload() {
        // [akdecks] Everything the screen shows is read and applied while it is still hidden (the idle build), so the
        // first show applies nothing: appear's own reads find the same data (or the engine's change counter unmoved).
        guard !PerformModel.isSnapshot else { return }   // snapshots read on show (the demo starts things)
        if actions.isEmpty { loadInBackground() }
        preloading = true
        pollInBackground()
        if !pollInFlight { preloading = false }   // [sw-bugs] nothing to read: left set, a later read landed in the hidden screen
    }
    private var preloading = false

    /// Snapshots only (`SUMMIT_CONTROLLERS_DEMO=midi|link` with `--snapshot controllers`): a null engine with a few
    /// controller messages fed in, or the simulated Pro DJ Link rig, so the screen can be checked without hardware.
    func demoIfRequested() {
        guard PerformModel.isSnapshot, let demo = ProcessInfo.processInfo.environment["SUMMIT_CONTROLLERS_DEMO"] else { return }
        if demo == "link" {
            UserDefaults.standard.set(1, forKey: "controllers.tab")
            startLink(simulate: true)
            return
        }
        UserDefaults.standard.set(0, forKey: "controllers.tab")
        PerformModel.shared.startAudio()
        guard let e = engine else { return }
        // Hot cue pad, a jog turn, the B volume fader, shift + cue (DJControl MIX map).
        // [units] A box beside it, and a second controller, both simulated (no port is opened).
        if ProcessInfo.processInfo.environment["SUMMIT_CONTROLLERS_UNIT"] != nil { demoUnits(e) }
        e.midiIn([0x96, 0x00, 0x7F, 0xB1, 0x0A, 0x01, 0xB2, 0x00, 0x50, 0x90, 0x03, 0x7F, 0x94, 0x06, 0x7F, 0x90, 0x03, 0x00, 0x91, 0x07, 0x7F])
        if let a = actions.first(where: { $0.id == "deck.loop" }) { learn(a, deck: 1, params: .object(["beats": .number(4)])) }
    }

    /// Simulated controllers beside the main one (tests and snapshots).
    func demoUnits(_ e: Engine, _ ports: [String] = ["MIDI Mix", "DDJ-FLX4"]) {
        for port in ports {
            guard let m = try? mapObject(bestMap(for: port)) else { continue }
            _ = try? ControllerAPI.call(e, "unit.add", ["port": port, "map": m, "virtual": true], as: Int.self)
        }
        poll()
        if let u = ProcessInfo.processInfo.environment["SUMMIT_CONTROLLERS_UNIT"].flatMap(Int.init), u > 0 { select(u) }
    }

    private struct ShowRead: Sendable {
        var actions: [ControllerAction]?
        var builtin: [ControllerMapDoc]?
        var saved: [ControllerMapDoc] = []
        var rekordbox: [RekordboxCSVFile] = []
        var rekordboxError: String?
    }
    private func loadInBackground() {
        let needActions = actions.isEmpty, dir = Self.dir
        pollQueue.async {
            var r = ShowRead()
            if needActions {
                r.actions = (try? ControllerAPI.call(nil, "actions", as: [ControllerAction].self)) ?? []
                r.builtin = (try? ControllerAPI.call(nil, "builtin", as: [ControllerMapDoc].self)) ?? []
            }
            r.saved = Self.readSaved(dir)
            do { r.rekordbox = try ControllerAPI.call(nil, "rekordbox.list", as: [RekordboxCSVFile].self) }
            catch { r.rekordboxError = error.localizedDescription }
            let read = r
            RunLoop.main.perform(inModes: [.common]) {
                MainActor.assumeIsolated {
                    let m = CtlModel.shared
                    if let a = read.actions, m.actions.isEmpty { m.actions = a; m.builtin = read.builtin ?? [] }
                    if m.saved != read.saved { m.saved = read.saved }
                    if m.rekordboxFiles != read.rekordbox { m.rekordboxFiles = read.rekordbox }
                    if m.rekordboxError != read.rekordboxError { m.rekordboxError = read.rekordboxError }
                }
            }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
    }

    func disappear() {
        visible -= 1
        guard visible <= 0 else { return }
        visible = 0
        if learning != nil { cancelLearn() }
        timer?.invalidate()
        timer = nil
    }

    /// Hook from PerformModel.startAudio: put the user's saved map on the auto-connected controller.
    /// [warmups] Off the main thread on the poll queue (the saved maps' files + the engine's state and map.set: ~10 ms
    /// in Perform's first show at launch); the list is published on main. Polls run after it on the same queue.
    /// UI QA (Prewarm off) keeps the synchronous path: a block published later lands in swift-testing's outer run
    /// loop (any view update there that posts an event ends the test process: status 0 mid-run, release 30's train).
    func engineStarted(_ e: Engine) {
        CtlPickups.shared.clear()   // [ctlview] a new engine waits for nothing
        let dir = Self.dir
        guard Prewarm.enabled else {
            loadSaved()
            guard let st = try? ControllerAPI.call(e, "state", as: ControllerEngineState.self) else { return }
            if let user = saved.first(where: { Self.isMine($0, for: st.map) }) {
                _ = try? ControllerAPI.call(e, "map.set", key: "map", value: user, as: Bool.self)
            }
            CtlUnits.push(e, CtlUnits.shared.prefs, dir: dir)
            return
        }
        let units = CtlUnits.shared.prefs
        pollQueue.async {
            let list = Self.readSaved(dir)
            if let st = try? ControllerAPI.call(e, "state", as: ControllerEngineState.self),
               let user = list.first(where: { Self.isMine($0, for: st.map) }) {
                _ = try? ControllerAPI.call(e, "map.set", key: "map", value: user, as: Bool.self)
            }
            CtlUnits.push(e, units, dir: dir)   // [ctlview] from here on known controllers connect by themselves
            RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated { if CtlModel.shared.saved != list { CtlModel.shared.saved = list } } }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
    }

    // MARK: several controllers

    /// The controllers the screen lists: the ports there are, then the added ones that aren't plugged in.
    struct Port: Equatable {
        var port: String
        var unit: ControllerUnit?
        var present: Bool
    }
    var portList: [Port] {
        let ports = state?.ports ?? []
        let there = ports.map { p in Port(port: p, unit: units.first { $0.port == p }, present: true) }
        return there + units.compactMap { u in
            guard let p = u.port, !ports.contains(p) else { return nil }
            return Port(port: p, unit: u, present: u.connected)
        }
    }

    /// Show another controller's map, messages and learning.
    func select(_ id: Int) {
        guard id != unit else { return }
        if learning != nil { cancelLearn() }
        unit = id
        undoStack = []
        monitor = []
        lastSeq = 0; lastRevision = nil; lastGen = nil
        state = nil; map = nil
        poll()
        firstDecks()
    }

    /// The table opens on the first decks the map plays (E F for a box beside the main controller).
    private func firstDecks() { deckPair = min(2, max(0, ((map?.routing ?? []).compactMap { $0 }.min() ?? 0) / 2)) }

    /// A controller's switch. On: it connects now if it is plugged in, and by itself from then on. Off: disconnected,
    /// nothing stays held, and it stays so until Connect or the switch.
    func setAuto(_ p: Port, _ on: Bool) {
        CtlUnits.shared.change(p.port) { $0.auto = on }
        if on {
            if p.unit?.connected != true, p.present { connect(p.port) }
        } else if let u = p.unit, let e = engine {
            if unit == u.unit, u.unit != 0 { select(0) }
            _ = try? ControllerAPI.call(e, u.unit == 0 ? "unit.on" : "unit.remove", ["unit": u.unit, "on": false], as: Bool.self)
            poll()
        }
    }

    /// The engine's number for the controller at `port` (0: the main one).
    static func unit(at port: String) -> Int {
        guard let e = PerformModel.shared.engine, let us = try? ControllerAPI.call(e, "units", as: [ControllerUnit].self) else { return 0 }
        return us.first { $0.port == port }?.unit ?? 0
    }

    /// What one background poll read (applied on main by `apply`).
    private struct PollRead: Sendable {
        var linkEpoch = 0
        var readEpoch = 0
        var hadEngine = false
        var state: ControllerEngineState?
        var units: [ControllerUnit] = []
        var map: ControllerMapDoc??
        var monitor: [ControllerMonitorEntry] = []
        var link: ProLinkState??
        var linkFailed = false
        var error: String?
    }
    @ObservationIgnored let pollQueue = DispatchQueue(label: "summit.controllers.poll", qos: .userInitiated)
    @ObservationIgnored private var pollInFlight = false
    @ObservationIgnored private var lastGen: UInt64?   // nil: read at the next tick whatever the counter says
    @ObservationIgnored private var lastFullRead = 0.0
    /// When the stopped / failing Pro DJ Link state is read next, and the back-off after failures.
    @ObservationIgnored private(set) var linkNextProbe = 0.0
    @ObservationIgnored private(set) var linkBackoff = 0.0
    /// Bumped by start / stop: a background read from before it can't put the old state back.
    @ObservationIgnored private var linkEpoch = 0

    /// [sw-bugs] Bumped by every read on main (`poll`, after an edit) and by a new engine: a background read taken before
    /// it is older than what's shown (it put the map from before the edit back, and saved that to disk).
    @ObservationIgnored private var readEpoch = 0
    @ObservationIgnored private weak var polledEngine: Engine?
    /// [sw-bugs] Audio was stopped and started: the new engine counts its revisions and monitor entries from 0 (the
    /// monitor stayed silent until it had passed the old engine's count).
    private func noteEngine(_ e: Engine) {
        guard e !== polledEngine else { return }
        polledEngine = e
        unit = 0
        readEpoch += 1
        lastSeq = 0; lastRevision = nil; lastGen = nil
        if !monitor.isEmpty { monitor = [] }
    }

    /// The next `pollInBackground` reads whatever the engine's counter says (tests).
    func forgetPoll() { lastGen = nil; pollInFlight = false }

    /// The timer's poll: the engine calls run on a background queue; at most one in flight.
    func pollInBackground() {
        guard !pollInFlight else { return }
        if let e = engine { noteEngine(e) }
        let e = engine, since = lastSeq, rev = lastRevision, mapID = map?.id, unit = unit
        let now = CACurrentMediaTime()
        // [akdecks] Pro DJ Link: read every tick only while it runs; stopped or unknown, a probe now and then (2 s),
        // and after a failed read a growing back-off (1, 2, 4 … 10 s). Starting / stopping reads at once (`poll`).
        let wantLink = link?.running == true ? true : now >= linkNextProbe
        // [akdecks] The engine publishes a change counter in the shared region: no controller JSON while it stands
        // still (a full read every 5 s as the fallback).
        if let e {
            let g = e.controllerGen
            if g == lastGen, state != nil, !wantLink, now - lastFullRead < 5 { return }
            lastGen = g
        } else if !wantLink {
            return
        }
        lastFullRead = now
        pollInFlight = true
        let epoch = linkEpoch, mainReads = readEpoch
        pollQueue.async {
            var r = PollRead()
            r.linkEpoch = epoch
            r.readEpoch = mainReads
            if let e {
                r.hadEngine = true
                do {
                    let st = try ControllerAPI.call(e, "state", ["unit": unit], as: ControllerEngineState.self)
                    r.state = st
                    r.units = try ControllerAPI.call(e, "units", as: [ControllerUnit].self)
                    if st.revision != rev || mapID != st.map.id { r.map = .some(try? ControllerAPI.call(e, "map.get", ["unit": unit], as: ControllerMapDoc.self)) }
                    r.monitor = try ControllerAPI.call(e, "monitor", ["since": since, "unit": unit], as: [ControllerMonitorEntry].self)
                } catch { r.error = error.localizedDescription }
            }
            if wantLink {
                do { r.link = .some(try ControllerAPI.call(nil, "prodjlink.state", as: ProLinkState.self)) }
                catch { r.link = .some(nil); r.linkFailed = true }
            }
            let read = r
            RunLoop.main.perform(inModes: [.common]) { MainActor.assumeIsolated { CtlModel.shared.apply(read) } }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
    }

    private func apply(_ r: PollRead) {
        pollInFlight = false
        guard timer != nil || preloading else { lastGen = nil; return }   // hidden meanwhile: read again on the next show
        preloading = false
        if r.hadEngine, r.readEpoch != readEpoch {
            lastGen = nil   // [sw-bugs] older than what's shown: read again
        } else if r.hadEngine, engine != nil {
            if let e = r.error, e != error { error = e }
            if let st = r.state {
                if st != state { state = st }
                if r.units != units { units = r.units }
                if case .some(let m) = r.map, st.revision != lastRevision || map?.id != st.map.id {
                    let changed = lastRevision != nil && st.revision != lastRevision
                    lastRevision = st.revision
                    let old = map
                    map = m
                    if changed, Self.edited(old, m) { autosave() }
                }
            }
            let new = r.monitor.filter { $0.seq > lastSeq }
            if let last = new.last {
                lastSeq = last.seq
                monitor.append(contentsOf: new)
                if monitor.count > 60 { monitor.removeFirst(monitor.count - 60) }
            }
        } else if engine == nil, state != nil {
            state = nil; map = nil; units = []; lastRevision = nil
        }
        if case .some(let l) = r.link, r.linkEpoch == linkEpoch {
            if l != link { link = l }
            noteLinkRead(failed: r.linkFailed)
        }
    }

    /// After a Pro DJ Link read: back off after a failure, a slow probe while stopped.
    func noteLinkRead(failed: Bool, now: Double = CACurrentMediaTime()) {
        if failed {
            linkBackoff = min(10, max(1, linkBackoff * 2))
            linkNextProbe = now + linkBackoff
        } else {
            linkBackoff = 0
            linkNextProbe = link?.running == true ? 0 : now + 2
        }
    }

    /// Reads now on main (after a user action, so the screen shows its result at once).
    func poll() {
        readEpoch += 1
        if let e = engine {
            noteEngine(e)
            do {
                let st = try ControllerAPI.call(e, "state", ["unit": unit], as: ControllerEngineState.self)
                if st != state { state = st }
                let us = try ControllerAPI.call(e, "units", as: [ControllerUnit].self)
                if us != units { units = us }
                if st.revision != lastRevision || map?.id != st.map.id {
                    let changed = lastRevision != nil && st.revision != lastRevision
                    lastRevision = st.revision
                    let old = map
                    map = try? ControllerAPI.call(e, "map.get", ["unit": unit], as: ControllerMapDoc.self)
                    if changed, Self.edited(old, map) { autosave() }
                }
                let new = try ControllerAPI.call(e, "monitor", ["since": lastSeq, "unit": unit], as: [ControllerMonitorEntry].self)
                if let last = new.last {
                    lastSeq = last.seq
                    monitor.append(contentsOf: new)
                    if monitor.count > 60 { monitor.removeFirst(monitor.count - 60) }
                }
            } catch {
                self.error = error.localizedDescription
            }
        } else if state != nil {
            state = nil; map = nil; units = []; lastRevision = nil
        }
        if link?.running == true || CACurrentMediaTime() >= linkNextProbe {
            var failed = false
            let l: ProLinkState?
            do { l = try ControllerAPI.call(nil, "prodjlink.state", as: ProLinkState.self) } catch { l = nil; failed = true }
            if l != link { link = l }
            noteLinkRead(failed: failed)
        }
    }

    // MARK: devices

    /// Connect to a port with the best map for it: the user's saved map, a built-in, rekordbox's CSV, or a new empty
    /// map to learn into. The first one is the main controller; with that one there, it is added beside it.
    func connect(_ port: String) {
        guard let e = engine else { return }
        let m = bestMap(for: port)
        let main = units.first { $0.unit == 0 }
        do {
            // A box for decks C to F is never the main controller (as in the engine's own connecting).
            let decks = (m.routing ?? []).compactMap { $0 }
            let box = !decks.isEmpty && !decks.contains { $0 < 2 }
            if box || (main?.port != nil && main?.port != port) {
                let id = try ControllerAPI.call(e, "unit.add", ["port": port, "map": try mapObject(m)], as: Int.self)
                select(id)
            } else {
                select(0)
                _ = try ControllerAPI.call(e, "connect", ["port": port, "map": try mapObject(m)], as: Bool.self)
            }
            message = CtlS.connectedWith(port, m.name)
            error = nil
        } catch { self.error = error.localizedDescription }
        poll()
        firstDecks()
    }

    func bestMap(for port: String) -> ControllerMapDoc { Self.bestMap(for: port, saved: saved, builtin: builtin, files: rekordboxFiles) }
    nonisolated static func bestMap(for port: String, saved: [ControllerMapDoc], builtin: [ControllerMapDoc], files: [RekordboxCSVFile]) -> ControllerMapDoc {
        if let m = saved.first(where: { $0.matches(port: port) }) { return m }
        if let m = builtin.first(where: { $0.matches(port: port) }) { return m }
        let key = port.lowercased()
        if let f = files.first(where: { key.contains($0.name.lowercased()) || $0.name.lowercased().contains(key) }),
           let r = try? ControllerAPI.call(nil, "rekordbox.import", ["path": f.path], as: RekordboxImport.self) {
            var m = r.map
            m.ports = [port]
            return m
        }
        return ControllerMapDoc(id: "user-" + ctlSlug(port), name: port, ports: [port])
    }

    /// The XDJ-AZ has its own integration (HID session, screens): Summit's XDJ-AZ support handles it.
    static func isXdjAz(_ port: String) -> Bool { port.uppercased().contains("XDJ-AZ") }

    // MARK: maps

    func use(_ m: ControllerMapDoc) {
        guard let e = engine else { error = CtlS.needsAudio; return }
        do {
            _ = try ControllerAPI.call(e, "map.set", key: "map", value: m, unit: unit, as: Bool.self)
            undoStack = []
            message = CtlS.using(m.name)
            if let port = state?.port { give(port, m) }
        } catch { self.error = error.localizedDescription }
        poll()
        firstDecks()
    }

    /// The revision also counts connecting and choosing a map: only another set of bindings in the same map is an edit.
    /// (Saving on every revision froze a copy of a built-in map that nobody had touched, and it never got a fix again.)
    nonisolated static func edited(_ old: ControllerMapDoc?, _ new: ControllerMapDoc?) -> Bool {
        guard let old, let new, old.id == new.id else { return false }
        return old.inputs != new.inputs
    }

    /// The saved map the controller with map `m` gets when audio starts. (One without ports was put aside.)
    nonisolated private static func isMine(_ s: ControllerMapDoc, for m: ControllerMapSummary) -> Bool {
        guard let ports = s.ports, !ports.isEmpty else { return false }
        return s.id == "user-" + m.id || ports == m.ports
    }

    /// `m` is about to be saved over another map with its id: that one stays in the list, under another name and for no
    /// controller. Returns its new name.
    @discardableResult
    func keepAside(before m: ControllerMapDoc) -> String? {
        guard var old = saved.first(where: { $0.id == m.id }), old.inputs != m.inputs else { return nil }
        var n = 1
        while saved.contains(where: { $0.id == "\(m.id)-earlier-\(n)" }) { n += 1 }
        old.id = "\(m.id)-earlier-\(n)"
        old.name = CtlS.earlier(old.name, n)
        old.ports = []
        save(old)
        return old.name
    }

    /// The user chose `m` for the controller at `port`: it gets this one the next time too. Maps that would come first
    /// stay in the list, for no controller.
    private func give(_ port: String, _ m: ControllerMapDoc) {
        for var s in saved where s.id != m.id && s.matches(port: port) { s.ports = []; save(s) }
        guard var mine = saved.first(where: { $0.id == m.id }), !mine.matches(port: port) else { return }
        mine.ports = (mine.ports ?? []) + [port]
        save(mine)
    }

    /// Edited maps are saved on every change. A built-in becomes the user's copy on the first edit.
    private func autosave() {
        guard var m = map else { return }
        if m.source == "builtin" {
            m.source = "user"
            m.id = "user-" + m.id
            m.name = CtlS.myCopy(m.name)
            if let kept = keepAside(before: m) { message = CtlS.keptEarlier(kept) }
            if let e = engine { _ = try? ControllerAPI.call(e, "map.set", key: "map", value: m, unit: unit, as: Bool.self) }
            map = m
            }
        save(m)
    }

    func save(_ m: ControllerMapDoc) {
        do {
            try FileManager.default.createDirectory(at: Self.dir, withIntermediateDirectories: true)
            try ControllerAPI.encodeMap(m).write(to: Self.dir.appendingPathComponent(ctlSlug(m.id) + ".json"), options: .atomic)
            loadSaved()
        } catch { self.error = error.localizedDescription }
    }

    func loadSaved() { saved = Self.readSaved(Self.dir) }
    nonisolated private static func readSaved(_ dir: URL) -> [ControllerMapDoc] {
        let urls = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        return urls.filter { $0.pathExtension == "json" }
            .compactMap { try? ControllerAPI.decodeMap(Data(contentsOf: $0)) }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    @ObservationIgnored weak var toasts: ToastCenter?

    func deleteSaved(_ m: ControllerMapDoc) {
        do { try FileManager.default.removeItem(at: Self.dir.appendingPathComponent(ctlSlug(m.id) + ".json")) }
        catch { self.error = error.localizedDescription; return }
        loadSaved()
        toasts?.show(CtlS.deleted(m.name), undo: { [weak self] in self?.save(m) })
    }

    func exportMap() {
        guard let m = shownMap else { return }
        let p = NSSavePanel()
        p.nameFieldStringValue = ctlSlug(m.name) + ".summit-controller.json"
        p.allowedContentTypes = [.json]
        guard p.runModal() == .OK, let url = p.url else { return }
        do { try ControllerAPI.encodeMap(m).write(to: url, options: .atomic); message = CtlS.exported(url.lastPathComponent) }
        catch { self.error = error.localizedDescription }
    }

    func importFile() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.json]
        guard p.runModal() == .OK, let url = p.url else { return }
        importFile(url)
    }

    /// A dropped or chosen .json map: validated by the engine, saved, used.
    func importFile(_ url: URL) {
        do {
            let m = try ControllerAPI.decodeMap(Data(contentsOf: url))
            _ = try ControllerAPI.call(nil, "map.validate", key: "map", value: m, as: Bool.self)
            let kept = keepAside(before: m)
            save(m)
            if engine != nil { use(m) }
            message = kept.map(CtlS.keptEarlier) ?? CtlS.imported(m.name)
        } catch { self.error = CtlS.importFailed(error.localizedDescription) }
    }

    // MARK: rekordbox

    func loadRekordboxList() {
        do { rekordboxFiles = try ControllerAPI.call(nil, "rekordbox.list", as: [RekordboxCSVFile].self); rekordboxError = nil }
        catch { rekordboxFiles = []; rekordboxError = error.localizedDescription }
    }

    func importRekordbox(_ f: RekordboxCSVFile) {
        do { importReport = try ControllerAPI.call(nil, "rekordbox.import", ["path": f.path], as: RekordboxImport.self) }
        catch { self.error = error.localizedDescription }
    }

    func adoptImport() {
        guard let r = importReport else { return }
        let kept = keepAside(before: r.map)
        save(r.map)
        if engine != nil { use(r.map) }
        if let kept { message = CtlS.keptEarlier(kept) }
        importReport = nil
    }

    // MARK: learn, edit, undo

    func learn(_ a: ControllerAction, deck: Int?, params: ControllerJSON? = nil) {
        guard let e = engine else { error = CtlS.needsAudio; return }
        if let m = map { pushUndo(m.inputs) }
        let t = ControllerLearnTarget(action: a.id, deck: a.deck ? deck : nil, params: params)
        do {
            var p = try JSONSerialization.jsonObject(with: ControllerAPI.encoder.encode(t)) as? [String: Any] ?? [:]
            p["unit"] = unit
            _ = try ControllerAPI.call(e, "learn.arm", p, as: Bool.self)
            error = nil
        } catch { self.error = error.localizedDescription; _ = undoStack.popLast() }
        poll()
    }

    func cancelLearn() {
        if let e = engine { _ = try? ControllerAPI.call(e, "learn.cancel", ["unit": unit], as: Bool.self) }
        _ = undoStack.popLast()
        poll()
    }

    func remove(_ b: ControllerBinding) {
        guard engine != nil else { error = CtlS.needsAudio; return }
        guard let m = map else { return }
        setInputs(m.inputs.filter { $0 != b }, undoable: true)
    }

    func undo() {
        guard let prev = undoStack.popLast() else { return }
        setInputs(prev, undoable: false)
    }

    private func pushUndo(_ inputs: [ControllerBinding]) {
        undoStack.append(inputs)
        if undoStack.count > 50 { undoStack.removeFirst() }
    }

    private func setInputs(_ inputs: [ControllerBinding], undoable: Bool) {
        guard let e = engine, let m = map else { return }
        if undoable { pushUndo(m.inputs) }
        do { _ = try ControllerAPI.call(e, "map.set_inputs", key: "inputs", value: inputs, unit: unit, as: Bool.self) }
        catch { self.error = error.localizedDescription }
        poll()
    }

    /// Bindings for an action (and deck / params), for the function table.
    func bindings(_ action: String, deck: Int?, params: ControllerJSON? = nil) -> [ControllerBinding] {
        guard let m = shownMap else { return [] }
        let route = m.routing ?? []
        return m.inputs.filter { b in
            guard b.action == action else { return false }
            if let deck {
                let sd = b.deck.map { $0 < route.count ? (route[$0] ?? -1) : $0 }
                if sd != deck { return false }
            }
            if let params, b.params != params { return false }
            return true
        }
    }

    // MARK: Pro DJ Link

    func startLink(simulate: Bool) {
        do {
            _ = try ControllerAPI.call(nil, "prodjlink.start", ["simulate": simulate], as: ProLinkState.self)
            error = nil
        } catch { self.error = error.localizedDescription }
        link = nil
        linkNextProbe = 0
        linkEpoch += 1
        poll()
    }

    func stopLink() {
        _ = try? ControllerAPI.call(nil, "prodjlink.stop", as: Bool.self)
        link = nil
        linkMatch = [:]
        linkNextProbe = 0
        linkEpoch += 1
        poll()
    }

    /// "Auto" for a player: the deck it drives finds its own player again. A player on no deck is automatic already (this
    /// used to clear deck A's choice).
    func assignAuto(_ p: ProLinkPlayer) { if let d = p.summitDeck { assign(deck: d, player: nil) } }

    func assign(deck: Int, player: Int?) {
        var p: [String: Any] = ["deck": deck]
        if let player { p["player"] = player }
        _ = try? ControllerAPI.call(nil, "prodjlink.assign", p, as: Bool.self)
        poll()
    }

    /// Match a player's track to the library (length + tempo), and use it for the deck if it's confident.
    func match(player: ProLinkPlayer, library: [Track]) {
        let cands: [[String: Any]] = library.map { t in
            ["id": t.id, "title": t.title, "artist": t.artist, "duration": Double(t.dur), "bpm": Double(t.bpm ?? 0)]
        }
        do {
            let r = try ControllerAPI.call(nil, "prodjlink.match", ["player": player.number, "candidates": cands],
                                           as: ProLinkMatchReply.self)
            linkMatch[player.number] = r.result
            if r.result.confident, let best = r.result.best, let deck = player.summitDeck {
                setMatch(deck: deck, trackID: best.id, bpm: library.first { $0.id == best.id }?.bpm.map(Double.init))
            }
        } catch { self.error = error.localizedDescription }
    }

    func setMatch(deck: Int, trackID: String?, bpm: Double?) {
        var p: [String: Any] = ["deck": deck]
        if let trackID { p["track_id"] = trackID }
        if let bpm { p["bpm"] = bpm }
        _ = try? ControllerAPI.call(nil, "prodjlink.set_match", p, as: Bool.self)
        poll()
    }

    func clearMessage() { message = nil; error = nil }

    private func mapObject(_ m: ControllerMapDoc) throws -> Any {
        try JSONSerialization.jsonObject(with: ControllerAPI.encodeMap(m))
    }
}

func ctlSlug(_ s: String) -> String {
    var o = ""
    for c in s.lowercased() {
        if c.isLetter || c.isNumber { o.append(c) } else if !o.hasSuffix("-") { o.append("-") }
    }
    return o.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
}
