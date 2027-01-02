import AppKit
import Foundation
import Observation
import PerformEngine
import SummitCoreKit
import SummitUI
import SwiftUI

/// [fidelity] The fidelity ledger in the app: polls the engine's ranked ledger (2 Hz, off the main thread) and,
/// when a track loads on a deck, fetches the track's source analysis (`fidelity.source`: measured on first ask,
/// stored in the library afterwards) and hands it to the engine for that load.
@MainActor
@Observable
final class FidelityModel {
    static let shared = FidelityModel()

    private(set) var ledger: FidelityLedger?
    /// Per deck: the source analysis is being measured (first time for this track).
    private(set) var analysing = [Bool](repeating: false, count: PerformModel.maxDecks)
    /// Per deck: last source analysis error ("can't decode …"), shown in the popover.
    private(set) var sourceError = [String?](repeating: nil, count: PerformModel.maxDecks)
    /// Per deck: ms the measurement took (nil = from the library).
    private(set) var measuredMs = [Double?](repeating: nil, count: PerformModel.maxDecks)

    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var popoverCount = 0
    @ObservationIgnored private var busy = false
    @ObservationIgnored private var tokens = [Int](repeating: 0, count: PerformModel.maxDecks)
    @ObservationIgnored private var lastLoad: [(String, UInt64)?] = Array(repeating: nil, count: PerformModel.maxDecks)

    private var engine: Engine? { PerformModel.shared.engine }
    private var core: SummitCore? { LiveMode.shared.core?.core ?? SessionGuard.shared.coreModel?.core }

    func popoverOpened() {
        popoverCount += 1
        start()
    }

    func popoverClosed() {
        popoverCount = max(0, popoverCount - 1)
        if popoverCount == 0 {
            timer?.invalidate()
            timer = nil
        }
    }

    func start() {
        if popoverCount == 0 && !PerformModel.isSnapshot {
            snapshotDemo()
            return
        }
        guard timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.poll() }
        }
        timer?.tolerance = 0.1   // [swcpu] wake with the other pollers
        poll()
        snapshotDemo()
    }

    /// Snapshots only. SUMMIT_FIDELITY_DEMO=1: deck A keylock at +9.2 % with a −1.25 st key shift, deck B stems
    /// off; SUMMIT_FIDELITY_OUT=<dir>: also render the popovers (they don't draw offscreen) to PNGs there.
    @ObservationIgnored private var demoDone = false
    private func snapshotDemo() {
        let env = ProcessInfo.processInfo.environment
        guard PerformModel.isSnapshot, !demoDone, env["SUMMIT_FIDELITY_DEMO"] != nil || env["SUMMIT_FIDELITY_OUT"] != nil else { return }
        demoDone = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(2.5))
            if env["SUMMIT_FIDELITY_DEMO"] != nil, let e = self.engine {
                for j in [#"{"type":"pitch_range","deck":0,"percent":16}"#, #"{"type":"keylock","deck":0,"on":true}"#,
                          #"{"type":"pitch","deck":0,"value":0.575}"#, #"{"type":"key_shift","deck":0,"semitones":-1.25}"#,
                          #"{"type":"volume","deck":0,"value":1.0}"#, #"{"type":"volume","deck":1,"value":1.0}"#,
                          #"{"type":"master_volume","value":1.0}"#, #"{"type":"play","deck":0}"#, #"{"type":"play","deck":1}"#] {
                    try? e.send(json: j)
                }
            }
            try? await Task.sleep(for: .seconds(3.5))
            self.poll()
            try? await Task.sleep(for: .seconds(0.6))
            guard let dir = env["SUMMIT_FIDELITY_OUT"] else { return }
            let views: [(String, AnyView)] = [
                ("fid-deck-a", AnyView(FidelityDeckPopover(d: 0).frame(width: 440))),
                ("fid-deck-b", AnyView(FidelityDeckPopover(d: 1).frame(width: 440))),
                ("fid-master", AnyView(FidelityMasterPopover().frame(width: 440))),
            ]
            for (name, v) in views {
                let r = ImageRenderer(content: v.background(Tokens.menuBg).environment(\.colorScheme, .dark))
                r.scale = 2
                if let img = r.nsImage, let t = img.tiffRepresentation, let b = NSBitmapImageRep(data: t),
                   let png = b.representation(using: .png, properties: [:]) {
                    try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
                }
            }
            if let l = self.ledger, let d = try? JSONSerialization.data(withJSONObject: ["levels": l.decks.map(\.level) + [l.master.level]]) {
                try? d.write(to: URL(fileURLWithPath: dir).appendingPathComponent("fid-levels.json"))
            }
        }
    }

    /// Tests: a fixed ledger, polling off; nil = back to normal.
    func setLedgerForTesting(_ l: FidelityLedger?) { fixed = l != nil; ledger = l }
    @ObservationIgnored private var fixed = false

    func poll() {
        guard !fixed else { return }
        guard !busy, let engine else {
            if self.engine == nil, ledger != nil { ledger = nil }
            return
        }
        busy = true
        Task.detached(priority: .utility) { [engine] in
            let l = engine.fidelity()
            await MainActor.run { [weak self] in
                guard let self else { return }
                self.busy = false
                if let l, !self.fixed, l != self.ledger { self.ledger = l }
            }
        }
    }

    /// PerformModel, after `id` is live on deck `d` with load generation `gen`.
    func deckLoaded(_ d: Int, id: String, gen: UInt64, force: Bool = false) {
        guard PerformModel.isDeck(d) else { return }
        lastLoad[d] = (id, gen)
        tokens[d] += 1
        let token = tokens[d]
        sourceError[d] = nil
        start()
        let cachedOnly = !force && LiveActivityGate.shared.isActive
        guard let core else { sourceError[d] = FidS.noLibrary; return }
        // the measurement decodes the file (read-only): show progress only if it isn't stored yet
        let slow = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            if !cachedOnly, self?.tokens[d] == token { self?.analysing[d] = true }
        }
        Task.detached(priority: .utility) { [engine] in
            let params: String
            if force {
                params = #"{"uid":\#(Self.json(id)),"force":true}"#
            } else if cachedOnly {
                params = #"{"uid":\#(Self.json(id)),"cached_only":true}"#
            } else {
                params = #"{"uid":\#(Self.json(id))}"#
            }
            var srcJSON: String?
            var ms: Double?
            var err: String?
            do {
                let data = try core.callRaw("fidelity.source", params)
                if let o = try JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    if let e = o["error"] as? String { err = e }
                    if let ok = o["ok"] as? [String: Any],
                       let s = ok["source"], !(s is NSNull),
                       let d = try? JSONSerialization.data(withJSONObject: s) {
                        srcJSON = String(data: d, encoding: .utf8)
                        if (ok["cached"] as? Bool) == false { ms = ok["ms"] as? Double }
                    }
                }
            } catch { err = "\(error)" }
            if let srcJSON { engine?.setSourceFidelity(deck: d, gen: gen, json: srcJSON) }
            let (err2, ms2) = (err, ms)
            await MainActor.run { [weak self] in
                guard let self, self.tokens[d] == token else { return }
                slow.cancel()
                self.analysing[d] = false
                self.sourceError[d] = err2
                self.measuredMs[d] = ms2
                self.poll()
            }
        }
    }

    /// "Measure again" in the popover.
    func remeasure(_ d: Int) {
        guard PerformModel.isDeck(d), let (id, gen) = lastLoad[d] else { return }
        deckLoaded(d, id: id, gen: gen, force: true)
    }

    nonisolated static func json(_ s: String) -> String {
        (try? String(data: JSONSerialization.data(withJSONObject: [s]), encoding: .utf8)).flatMap { $0?.dropFirst().dropLast() }.map(String.init) ?? "\"\""
    }

    func deck(_ d: Int) -> FidelityDeck? { ledger?.decks.first { $0.deck == d } }
}
