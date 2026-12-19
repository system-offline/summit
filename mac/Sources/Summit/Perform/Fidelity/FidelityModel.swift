import AppKit
import Foundation
import Observation
import PerformEngine
import SummitCoreKit

/// [fidelity] The fidelity ledger in the app: polls the engine's ranked ledger (2 Hz, off the main thread) and,
/// when a track loads on a deck, fetches the track's source analysis (`fidelity.source`: measured on first ask,
/// stored in the library afterwards) and hands it to the engine for that load.
@MainActor
@Observable
final class FidelityModel {
    static let shared = FidelityModel()

    private(set) var ledger: FidelityLedger?
    /// Per deck: the source analysis is being measured (first time for this track).
    private(set) var analysing = [Bool](repeating: false, count: 4)
    /// Per deck: last source analysis error ("can't decode …"), shown in the popover.
    private(set) var sourceError = [String?](repeating: nil, count: 4)
    /// Per deck: ms the measurement took (nil = from the library).
    private(set) var measuredMs = [Double?](repeating: nil, count: 4)

    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var busy = false
    @ObservationIgnored private var tokens = [Int](repeating: 0, count: 4)
    @ObservationIgnored private var lastLoad: [(String, UInt64)?] = Array(repeating: nil, count: 4)

    private var engine: Engine? { PerformModel.shared.engine }
    private var core: SummitCore? { LiveMode.shared.core?.core ?? SessionGuard.shared.coreModel?.core }

    func start() {
        guard timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.poll() }
        }
        poll()
    }

    func poll() {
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
                if let l, l != self.ledger { self.ledger = l }
            }
        }
    }

    /// PerformModel, after `id` is live on deck `d` with load generation `gen`.
    func deckLoaded(_ d: Int, id: String, gen: UInt64, force: Bool = false) {
        guard (0..<4).contains(d) else { return }
        lastLoad[d] = (id, gen)
        tokens[d] += 1
        let token = tokens[d]
        sourceError[d] = nil
        start()
        guard let core else { sourceError[d] = FidS.noLibrary; return }
        // the measurement decodes the file (read-only): show progress only if it isn't stored yet
        let slow = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            if self?.tokens[d] == token { self?.analysing[d] = true }
        }
        Task.detached(priority: .utility) { [engine] in
            let params = force ? #"{"uid":\#(Self.json(id)),"force":true}"# : #"{"uid":\#(Self.json(id))}"#
            var srcJSON: String?
            var ms: Double?
            var err: String?
            do {
                let data = try core.callRaw("fidelity.source", params)
                if let o = try JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    if let e = o["error"] as? String { err = e }
                    if let ok = o["ok"] as? [String: Any], let s = ok["source"],
                       let d = try? JSONSerialization.data(withJSONObject: s) {
                        srcJSON = String(data: d, encoding: .utf8)
                        if (ok["cached"] as? Bool) == false { ms = ok["ms"] as? Double }
                    }
                }
            } catch { err = "\(error)" }
            if let srcJSON { engine?.setSourceFidelity(deck: d, gen: gen, json: srcJSON) }
            await MainActor.run { [weak self] in
                guard let self, self.tokens[d] == token else { return }
                slow.cancel()
                self.analysing[d] = false
                self.sourceError[d] = err
                self.measuredMs[d] = ms
                self.poll()
            }
        }
    }

    /// "Measure again" in the popover.
    func remeasure(_ d: Int) {
        guard (0..<4).contains(d), let (id, gen) = lastLoad[d] else { return }
        deckLoaded(d, id: id, gen: gen, force: true)
    }

    nonisolated static func json(_ s: String) -> String {
        (try? String(data: JSONSerialization.data(withJSONObject: [s]), encoding: .utf8)).flatMap { $0?.dropFirst().dropLast() }.map(String.init) ?? "\"\""
    }

    func deck(_ d: Int) -> FidelityDeck? { ledger?.decks.first { $0.deck == d } }
}
