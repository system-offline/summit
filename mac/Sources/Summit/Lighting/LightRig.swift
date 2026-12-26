import Foundation
import SummitObjC
import PerformEngine
import SummitKit
import SummitUI

// [rig] The rig ("fitting"): which venue Lighting runs, its lights (patch, position, aim) and the guided light check.
// Edits go through the engine's venue editor on the private worker engine, are saved at once, and the running stage
// and output follow without a restart. Undo puts the venue file back as it was. The light check uses live overrides:
// with no output chosen it only shows on the stage.

/// The chosen rig. "light.rig" holds a venue's name; nil = MAIN, or "MAIN (pixel bars)" with the Pixel bars switch.
enum LightRigPrefs {
    static let key = "light.rig"
    static var custom: String? {
        get { UserDefaults.standard.string(forKey: key) }
        set {
            if let newValue { UserDefaults.standard.set(newValue, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }
    static var name: String { custom ?? (LightPixelPrefs.on ? LightPixelPrefs.venueName : "MAIN") }
}

/// Reading and checking venue files (no engine needed).
enum LightRigFile {
    typealias Doc = Lighting.VenueDoc
    typealias Fixture = Lighting.VenueFixture

    /// The engine's file name for a venue (show::sanitize).
    static func file(_ name: String) -> URL {
        let f = String(name.map { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") ? $0 : "_" })
        return VizVenue.venuesDir.appendingPathComponent("\(f).json")
    }

    static func load(_ name: String) -> Doc? {
        (try? Data(contentsOf: file(name))).flatMap { try? JSONDecoder().decode(Doc.self, from: $0) }
    }

    /// [rig] Each rig as it was before its first change in Summit, kept beside the rigs until the user deletes it.
    static var originalsDir: URL { VizVenue.venuesDir.appendingPathComponent("originals", isDirectory: true) }
    static func original(_ name: String) -> URL { originalsDir.appendingPathComponent(file(name).lastPathComponent) }

    /// Before any change to a rig: keep the file as it is now, once. Throws rather than letting the change go ahead
    /// without a way back.
    static func keepOriginal(_ name: String) throws {
        let from = file(name), to = original(name), fm = FileManager.default
        guard fm.fileExists(atPath: from.path), !fm.fileExists(atPath: to.path) else { return }
        try fm.createDirectory(at: originalsDir, withIntermediateDirectories: true)
        try Data(contentsOf: from).write(to: to, options: .atomic)
    }

    /// The original differs from the rig now: there is something to restore.
    static func canRestore(_ name: String) -> Bool {
        guard let o = try? Data(contentsOf: original(name)), let n = try? Data(contentsOf: file(name)) else { return false }
        if o == n { return false }
        let a = try? JSONSerialization.jsonObject(with: o) as? NSDictionary, b = try? JSONSerialization.jsonObject(with: n) as? NSDictionary
        return a != b
    }

    /// MAIN is the user's SoundSwitch rig and the pixel-bar rig comes from it: they keep their names.
    static func isBuiltIn(_ name: String) -> Bool { name == "MAIN" || name == LightPixelPrefs.venueName }

    private struct NameOnly: Decodable { var name: String }
    /// Saved venues by their own names, MAIN first.
    static func names() -> [String] {
        let files = (try? FileManager.default.contentsOfDirectory(at: VizVenue.venuesDir, includingPropertiesForKeys: nil)) ?? []
        let all = files.filter { $0.pathExtension == "json" }
            .compactMap { (try? Data(contentsOf: $0)).flatMap { try? JSONDecoder().decode(NameOnly.self, from: $0) }?.name }
        return all.sorted { ($0 == "MAIN" ? 0 : 1, $0.lowercased()) < ($1 == "MAIN" ? 0 : 1, $1.lowercased()) }
    }

    /// Why a new rig can't have this name (nil = fine).
    @MainActor static func nameProblem(_ name: String) -> String? {
        let n = name.trimmingCharacters(in: .whitespaces)
        if n.isEmpty { return L("rig.name.empty", en: "Give the rig a name") }
        if FileManager.default.fileExists(atPath: file(n).path) { return L("rig.name.taken", en: "There is already a rig called {n}", ["n": n]) }
        return nil
    }

    /// A new venue file: empty, or a copy of `from` (every field of the copy is kept).
    static func create(_ name: String, from: String?) throws {
        var o: [String: Any] = ["version": 1, "fixtures": [Any](), "groups": [Any](), "source": "Made in Summit"]
        if let from {
            guard let c = try JSONSerialization.jsonObject(with: Data(contentsOf: file(from))) as? [String: Any] else { throw CocoaError(.fileReadCorruptFile) }
            o = c
            o["source"] = "Copy of \(from)"
        }
        o["name"] = name
        try FileManager.default.createDirectory(at: VizVenue.venuesDir, withIntermediateDirectories: true)
        try JSONSerialization.data(withJSONObject: o, options: [.prettyPrinted, .sortedKeys]).write(to: file(name), options: .atomic)
    }

    static func footprint(_ f: Fixture) -> Int { max(1, (f.channels.map(\.offset).max() ?? 0) + 1) }
    static func range(_ f: Fixture) -> ClosedRange<Int> { f.address...(f.address + footprint(f) - 1) }

    /// Lights whose DMX addresses can't work: outside 1–512, or shared with another light (id → that light, nil = outside).
    static func conflicts(_ d: Doc) -> [UInt32: UInt32?] {
        var out: [UInt32: UInt32?] = [:]
        for (i, a) in d.fixtures.enumerated() {
            let r = range(a)
            if r.lowerBound < 1 || r.upperBound > 512 { out[a.id] = .some(nil) }
            for b in d.fixtures[(i + 1)...] where b.universe == a.universe && r.overlaps(range(b)) {
                if out[a.id] == nil { out[a.id] = b.id }
                if out[b.id] == nil { out[b.id] = a.id }
            }
        }
        return out
    }

    /// The lights to move so nothing overlaps: the later one of each clash, and those outside 1–512.
    static func toMove(_ d: Doc) -> [UInt32] {
        var kept: [Fixture] = [], move: [UInt32] = []
        for f in d.fixtures {
            let r = range(f)
            if r.lowerBound < 1 || r.upperBound > 512 || kept.contains(where: { $0.universe == f.universe && range($0).overlaps(r) }) { move.append(f.id) }
            else { kept.append(f) }
        }
        return move
    }

    /// Left to right, front row of the walk first: the order the light check goes in.
    static func walk(_ d: Doc) -> [UInt32] {
        func x(_ f: Fixture) -> Float { f.position?.first ?? 0 }
        let lights = d.fixtures.filter { !isFog($0) }
        return (lights.filter { $0.kind != "bar" }.sorted { x($0) < x($1) } + lights.filter { $0.kind == "bar" }.sorted { x($0) < x($1) }).map(\.id)
    }

    /// Whether an output carries a DMX line (from 0). Control One has two; Art-Net has them all.
    static func reaches(_ o: LightOutputChoice, universe u: Int) -> Bool {
        switch o {
        case .none, .artNet: true
        case .enttec(_, let line): line == u
        case .controlOne: u < 2
        }
    }

    static func isFog(_ f: Fixture) -> Bool { f.kind == "fog" || f.channels.contains { $0.kind == "fog" } }

    /// The group a new light joins, so every show uses it (nil = fog: never part of a show).
    static func group(kind: String) -> String? { kind == "fog" ? nil : kind == "bar" ? "bars" : "wedges" }

    /// Where `count` new lights of a kind go: a row across the stage, behind any row already there.
    static func row(kind: String, count: Int, in d: Doc) -> (position: [Float], spacing: [Float], mount: String) {
        let truss = kind == "mover" || kind == "effect"
        let y: Float = truss ? 3.8 : 0
        var z: Float = kind == "bar" ? 0.5 : truss ? 0.9 : 2
        func busy(_ z: Float) -> Bool { d.fixtures.contains { f in f.position.map { $0.count == 3 && abs($0[1] - y) < 0.5 && abs($0[2] - z) < 0.3 } ?? false } }
        while busy(z), z < 6 { z += 0.6 }
        let half: Float = count > 1 ? min(4.5, Float(count - 1) * 0.75) : 0
        return ([-half, y, z], [count > 1 ? 2 * half / Float(count - 1) : 0, 0, 0], truss ? "truss" : "floor")
    }
}

/// Which way a light points, in words.
enum LightAim: String, CaseIterable {
    case auto, up, crowd, booth, down
    var vector: [Float]? {
        switch self {
        case .auto: nil
        case .up: [0, 1, 0]
        case .crowd: [0, 0.25, 1]
        case .booth: [0, 0.5, -1]
        case .down: [0, -1, 0]
        }
    }
    @MainActor var title: String {
        switch self {
        case .auto: L("rig.aim.auto", en: "Auto")
        case .up: L("rig.aim.up", en: "Up")
        case .crowd: L("rig.aim.crowd", en: "Crowd")
        case .booth: L("rig.aim.booth", en: "DJ")
        case .down: L("rig.aim.down", en: "Down")
        }
    }
    static func of(_ a: [Float]?) -> LightAim? {
        guard let a, a.count == 3 else { return .auto }
        func n(_ v: [Float]) -> [Float] { let l = max(1e-6, (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).squareRoot()); return v.map { $0 / l } }
        let u = n(a)
        return allCases.first { c in c.vector.map { v in zip(n(v), u).allSatisfy { abs($0 - $1) < 0.02 } } ?? false }
    }
}

/// The light check's walk.
struct LightRigCheck: Equatable {
    enum Colour: String, CaseIterable { case white, red, green, blue
        var rgb: Lighting.Color {
            switch self {
            case .white: .white
            case .red: .init(r: 255, g: 0, b: 0)
            case .green: .init(r: 0, g: 255, b: 0)
            case .blue: .init(r: 0, g: 0, b: 255)
            }
        }
    }
    var order: [UInt32]
    var index = 0
    var results: [UInt32: Bool] = [:]
    var colour = Colour.white
    /// The other lights are dark while checking (never while a deck plays: the show goes on around the checked one).
    var darkens: Bool
    var current: UInt32? { order.indices.contains(index) ? order[index] : nil }
    var finished: Bool { index >= order.count }
}

@MainActor @Observable final class LightRigModel {
    static let shared = LightRigModel()

    private(set) var names: [String] = []
    private(set) var doc: Lighting.VenueDoc?
    private(set) var profiles: [Lighting.FixtureProfile] = []
    private(set) var busy = false
    var error: String?
    var selected: UInt32?
    private(set) var check: LightRigCheck?

    private var light: LightModel { .shared }
    var name: String { LightRigPrefs.name }
    @ObservationIgnored private var tail: Task<Void, Never>?

    func fixture(_ id: UInt32?) -> Lighting.VenueFixture? { id.flatMap { i in doc?.fixtures.first { $0.id == i } } }

    /// The files have been read once (before that the panel is blank rather than "No rig yet").
    private(set) var loaded = false

    /// [r33] `load`, the files read off the main thread (every rig is opened for its name: 5-15 ms).
    func loadSoon() {
        guard RowStage.live else { load(); return }
        let n = name
        Task.detached(priority: .userInitiated) {
            let names = LightRigFile.names(), doc = LightRigFile.load(n)
            await MainActor.run {
                let s = LightRigModel.shared
                guard s.name == n else { s.load(); return }
                s.take(names, doc)
            }
        }
    }
    /// Read the rig's file and the list of rigs (small local files).
    func load() { take(LightRigFile.names(), LightRigFile.load(name)) }

    private func take(_ n: [String], _ d: Lighting.VenueDoc?) {
        loaded = true
        if names != n { names = n }
        doc = d
        if fixture(selected) == nil { selected = doc.flatMap { LightRigFile.walk($0).first ?? $0.fixtures.first?.id } }
        if profiles.isEmpty { loadProfiles() }
    }

    private func loadProfiles() {
        run { l in try l.fixtureProfiles() } then: { [weak self] p in self?.profiles = p }
    }

    // MARK: engine work, one at a time, off the main thread

    private func run<T: Sendable>(_ work: @escaping @Sendable (Lighting) throws -> T, then done: @escaping @MainActor (T) -> Void) {
        let before = tail
        busy = true
        tail = Task { [weak self] in
            await before?.value
            guard let self else { return }
            defer { self.busy = false }
            do {
                let w = try self.light.acquireWorker()
                defer { self.light.releaseWorker() }
                let l = w.lighting
                done(try await Task.detached(priority: .userInitiated) { try work(l) }.value)
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    /// Wait for the edits asked for so far (tests).
    func settle() async { await tail?.value }

    /// Apply edits to the current rig, save, and let the running lights follow. One undo step.
    func edit(_ what: String, select: Bool = false, _ ops: [Lighting.VenueOp]) {
        let n = name
        error = nil
        run { l -> (Data?, [UInt32]) in
            try LightRigFile.keepOriginal(n)
            let before = try? Data(contentsOf: LightRigFile.file(n))
            _ = try l.openVenue(n, reload: true)
            defer { try? l.closeVenueEditor(n, discard: true) }
            var ids: [UInt32] = []
            for op in ops { ids += try l.applyVenueEdit(n, op, live: false).state.ids }
            // Groups keep their left-to-right order (chases run along it).
            let d = try l.openVenue(n).venue
            for g in d.groups where g.name == "wedges" || g.name == "bars" {
                let x = Dictionary(d.fixtures.map { ($0.id, $0.position?.first ?? 0) }, uniquingKeysWith: { a, _ in a })
                let sorted = g.fixtures.enumerated().sorted { (x[$0.element] ?? 0, $0.offset) < (x[$1.element] ?? 0, $1.offset) }.map(\.element)
                if sorted != g.fixtures { _ = try l.applyVenueEdit(n, .setGroup(g.name, fixtures: sorted), live: false) }
            }
            try l.saveVenue(n)
            return (before, ids)
        } then: { [weak self] before, ids in
            guard let self else { return }
            if select, let id = ids.first { self.selected = id }
            self.changed(n)
            if let before { self.registerUndo(n, before, what) }
        }
    }

    private func registerUndo(_ n: String, _ data: Data, _ what: String) {
        guard let undo = light.app?.undoManager else { return }
        undo.registerUndo(withTarget: self) { m in
            MainActor.assumeIsolated {
                let url = LightRigFile.file(n)
                let now = try? Data(contentsOf: url)
                do { try data.write(to: url, options: .atomic) } catch { m.error = error.localizedDescription; return }
                m.changed(n)
                if let now { m.registerUndo(n, now, what) }
            }
        }
        undo.setActionName(what)
    }

    /// The rig as it was before its first change in Summit (undoable like any other change).
    func restoreOriginal() {
        let n = name
        guard let o = try? Data(contentsOf: LightRigFile.original(n)), let now = try? Data(contentsOf: LightRigFile.file(n)) else { return }
        stopCheck()
        do { try o.write(to: LightRigFile.file(n), options: .atomic) } catch { self.error = error.localizedDescription; return }
        selected = nil
        changed(n)
        registerUndo(n, now, L("rig.undo.restore", en: "Restore Original Rig"))
    }

    /// Undo for the message about the last rename or delete: that one and nothing else.
    @ObservationIgnored private(set) var renameUndo: @MainActor () -> Void = {}

    /// Rename or delete (`to` nil) a rig that isn't in use; its original goes with it. One undo step.
    @discardableResult func rename(_ n: String, to raw: String?) -> Bool {
        guard n != name, !LightRigFile.isBuiltIn(n) else { return false }
        let new = raw?.trimmingCharacters(in: .whitespaces)
        if let new { if new == n { return true }; if let p = LightRigFile.nameProblem(new) { error = p; return false } }
        let files = [LightRigFile.file(n), LightRigFile.original(n)] + (new.map { [LightRigFile.file($0), LightRigFile.original($0)] } ?? [])
        let before = files.map { ($0, try? Data(contentsOf: $0)) }
        do {
            guard let data = before[0].1 else { return false }
            if let new {
                for (from, to) in [(data, files[2]), (before[1].1, files[3])] as [(Data?, URL)] {
                    guard let from, var o = try JSONSerialization.jsonObject(with: from) as? [String: Any] else { continue }
                    o["name"] = new
                    try JSONSerialization.data(withJSONObject: o, options: [.prettyPrinted, .sortedKeys]).write(to: to, options: .atomic)
                }
            }
            for f in files.prefix(2) where FileManager.default.fileExists(atPath: f.path) { try FileManager.default.removeItem(at: f) }
        } catch { self.error = error.localizedDescription; put(before); return false }
        error = nil
        load()
        renameUndo = undoFiles(before, new == nil ? L("rig.undo.delete", en: "Delete Rig") : L("rig.undo.rename", en: "Rename Rig"))
        return true
    }

    private func put(_ files: [(URL, Data?)]) {
        for (u, d) in files {
            if let d { try? d.write(to: u, options: .atomic) } else { try? FileManager.default.removeItem(at: u) }
        }
        load()
    }

    /// Undo puts `files` back unless one of them has changed since (another rig made under the deleted one's name).
    private func undoFiles(_ files: [(URL, Data?)], _ what: String) -> @MainActor () -> Void {
        guard let undo = light.app?.undoManager else { return {} }
        let left = files.map { try? Data(contentsOf: $0.0) }
        return LightUndoStep.add(to: undo, name: what) { [weak self] step in
            guard let self else { return }
            let now = files.map { ($0.0, try? Data(contentsOf: $0.0)) }
            guard zip(now, left).allSatisfy({ $0.1 == $1 }) else {
                self.light.app?.toasts.show(L("rig.undo.changed", en: "Not undone: that rig has changed since"))
                return
            }
            // The renamed rig may be in use by now: the lights go to MAIN before its file goes.
            if files.contains(where: { $0.0 == LightRigFile.file(self.name) && $0.1 == nil }) { self.choose("MAIN") }
            self.put(files)
            if step == .command { _ = self.undoFiles(now, what) }
        }
    }

    /// A venue file changed: reload it, and put it on the running lights when it is the one in use.
    private func changed(_ n: String) {
        load()
        if n == name { light.useRig() }
    }

    // MARK: rigs

    func choose(_ n: String) {
        stopCheck()
        error = nil
        selected = nil
        let px = n == LightPixelPrefs.venueName
        LightRigPrefs.custom = n == "MAIN" || px ? nil : n
        if n == "MAIN" || px { LightPixelPrefs.on = px }
        LightPixelModel.shared.pixelBars = LightPixelPrefs.on && LightRigPrefs.custom == nil
        load()
        light.useRig()
    }

    /// Make a rig (empty, or a copy of the current one) and switch to it. False = the name can't be used (`error`).
    @discardableResult func create(_ raw: String, copy: Bool) -> Bool {
        let n = raw.trimmingCharacters(in: .whitespaces)
        if let p = LightRigFile.nameProblem(n) { error = p; return false }
        do { try LightRigFile.create(n, from: copy ? name : nil) } catch { self.error = error.localizedDescription; return false }
        choose(n)
        return true
    }

    // MARK: lights

    func add(_ p: Lighting.FixtureProfile, mode: String?, count: Int) {
        guard let d = doc else { return }
        let r = LightRigFile.row(kind: p.kind, count: count, in: d)
        edit(L("rig.undo.add", en: "Add Lights"), select: true,
             [.addFixture(profile: p.id, mode: mode, position: r.position, spacing: r.spacing, mount: r.mount, count: count,
                          group: LightRigFile.group(kind: p.kind))])
    }

    func patch(_ f: Lighting.VenueFixture, universe: Int? = nil, address: Int? = nil) {
        let u = max(0, min(15, universe ?? f.universe)), a = max(1, min(512, address ?? f.address))
        guard u != f.universe || a != f.address else { return }
        edit(L("rig.undo.patch", en: "Change DMX Address"), [.patch(f.id, universe: u, address: a)])
    }

    func move(_ id: UInt32, x: Float, z: Float) {
        guard let f = fixture(id) else { return }
        let y = f.position.map { $0.count == 3 ? $0[1] : 0 } ?? 0
        edit(L("rig.undo.move", en: "Move Light"), [.place(id, position: [x, y, z])])
    }

    func hang(_ f: Lighting.VenueFixture, truss: Bool) {
        let p = f.position ?? [0, 0, 1]
        edit(L("rig.undo.hang", en: "Hang Light"), [.place(f.id, position: [p[0], truss ? 3.8 : 0, truss ? 0.9 : p[2]], mount: truss ? "truss" : "floor")])
    }

    func aim(_ f: Lighting.VenueFixture, _ a: LightAim) {
        edit(L("rig.undo.aim", en: "Aim Light"), [a.vector.map { .place(f.id, aim: $0) } ?? .place(f.id, clearAim: true)])
    }

    func fixAddresses() {
        guard let d = doc else { return }
        let ids = LightRigFile.toMove(d)
        guard !ids.isEmpty else { return }
        edit(L("rig.undo.auto", en: "Give Free Addresses"), [.autoPatch(ids: ids)])
    }

    // MARK: light check

    /// Light one fixture after another. Lighting comes on if needed; the output stays as chosen (none = stage only).
    func startCheck(from id: UInt32? = nil) {
        guard let d = doc else { return }
        let order = LightRigFile.walk(d)
        guard !order.isEmpty else { return }
        if !light.isOn { light.turnOn() }
        guard light.isOn else { error = light.lastError; return }
        error = nil
        let playing = light.musicPlaying
        check = LightRigCheck(order: order, index: id.flatMap { order.firstIndex(of: $0) } ?? 0, darkens: !playing)
        showCheck()
    }

    func answer(_ works: Bool) {
        guard var c = check, let id = c.current else { return }
        c.results[id] = works
        c.index += 1
        check = c
        showCheck()
    }

    func goto(_ i: Int) {
        guard var c = check else { return }
        c.index = max(0, min(c.order.count, i))
        check = c
        showCheck()
    }

    func colour(_ k: LightRigCheck.Colour) { check?.colour = k; showCheck() }

    /// "Another light came on": the two lights' addresses are the wrong way round in the rig, so swap them.
    func swapCurrent(with other: UInt32) {
        guard let a = fixture(check?.current), let b = fixture(other), a.id != b.id else { return }
        edit(L("rig.undo.swap", en: "Swap Addresses"), [.patch(a.id, universe: b.universe, address: b.address),
                                                         .patch(b.id, universe: a.universe, address: a.address)])
    }

    /// Always leaves the show as it was: both overrides are released.
    func stopCheck() {
        guard check != nil else { return }
        check = nil
        for id in ["rig-check", "rig-check-dark"] { try? light.liveLighting?.release(override: id) }
    }

    /// Polled with the lighting state: music starting mid-check gives the other lights back to the show.
    func deckPlaying(_ on: Bool) {
        guard on, check?.darkens == true else { return }
        check?.darkens = false
        try? light.liveLighting?.release(override: "rig-check-dark")
    }

    private func showCheck() {
        guard let c = check, let l = light.liveLighting else { return }
        guard let id = c.current else {
            for id in ["rig-check", "rig-check-dark"] { try? l.release(override: id) }
            return
        }
        selected = id
        do {
            if c.darkens { try l.press(.init(id: "rig-check-dark", kind: .blackout, priority: 110)) }
            // Colour over the dark: intensity alone keeps the show's colour, so the light carries its own.
            try l.press(.init(id: "rig-check", kind: .intensity(level: 1, color: c.colour.rgb), groups: ["fixture:\(id)"], priority: 120))
        } catch { self.error = error.localizedDescription }
    }

    /// Why the light being checked can't be seen on the real rig (nil = it can).
    var checkWarning: String? {
        if light.blackout { return L("rig.check.blackout", en: "Blackout is on: turn it off to see the lights") }
        if light.master < 0.1 { return L("rig.check.master", en: "The master dimmer is down: raise it to see the lights") }
        if let e = light.outputError { return e }
        if case .enttec(_, let u) = light.output, let f = fixture(check?.current ?? selected), !LightRigFile.reaches(light.output, universe: f.universe) {
            return L("rig.check.enttec", en: "This light is on DMX {l}; the Enttec adapter is set to DMX {u} (Output, at the top)", ["l": f.universe + 1, "u": u + 1])
        }
        return nil
    }
}
