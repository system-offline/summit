import Foundation
import Observation
import PerformEngine

/// A curated subset of color schemes from `LSchemeCatalog`. Track patterns supply movement, intensity, and phrasing;
/// the active Show + selected Color Scheme supply the live palette across every deck via `OverrideKind::Scheme`.
struct LightingShow: Codable, Sendable, Equatable, Identifiable {
    var id: String
    var name: String
    var schemeIDs: [String]
}

@MainActor @Observable
final class LightingShowStore {
    static let shared = LightingShowStore()

    private struct DiskState: Codable {
        var version: Int = 1
        var shows: [LightingShow]
        var activeShowID: String
        var activeSchemeID: String?
        var autoCycleEnabled: Bool
    }

    /// Fallback scheme IDs matching `perform/lighting/src/schemes/mod.rs` when the engine catalog has not been loaded.
    static let fallbackSchemeIDs: [String] = [
        "ice_fire", "magenta_cyan", "red_blue", "acid_uv", "festival",
        "sodium", "amber_white", "tungsten", "ember", "sunset",
        "deep_ocean", "mono_teal", "congo", "uv_punch", "techno_rw",
        "gold_white", "purple_amber", "laser_green", "ice_cyan",
    ]

    private let storeURL: URL
    private let catalogOverride: [String]?
    private(set) var shows: [LightingShow] = []
    private(set) var activeShowID: String = ""
    private(set) var activeSchemeID: String?
    var autoCycleEnabled: Bool = false {
        didSet {
            guard !loading, autoCycleEnabled != oldValue else { return }
            save()
        }
    }
    @ObservationIgnored private var loading = false
    @ObservationIgnored private var lastLeadTrackID: String?
    @ObservationIgnored private let saveQueue = DispatchQueue(label: "summit.lighting.showstore", qos: .utility)

    func flushForTests() { saveQueue.sync {} }

    init(storeURL: URL? = nil, catalogIDs: [String]? = nil) {
        self.storeURL = storeURL ?? LightModel.dataDir.appendingPathComponent("show-palettes.json")
        self.catalogOverride = catalogIDs
        load()
    }

    var availableSchemeIDs: [String] {
        if let catalogOverride { return catalogOverride }
        if let schemes = LSchemeCatalog.shared?.schemes, !schemes.isEmpty {
            return schemes.map(\.id)
        }
        return Self.fallbackSchemeIDs
    }

    var activeShow: LightingShow? {
        shows.first { $0.id == activeShowID } ?? shows.first
    }

    func show(id: String) -> LightingShow? {
        shows.first { $0.id == id }
    }

    func setAutoCycle(_ enabled: Bool) {
        autoCycleEnabled = enabled
    }

    func selectShow(_ id: String) {
        selectShow(id, applyTo: LightModel.shared.liveLighting)
    }

    func selectShow(_ id: String, applyTo lighting: Lighting?) {
        guard let target = shows.first(where: { $0.id == id }) else { return }
        activeShowID = target.id
        if let current = activeSchemeID, target.schemeIDs.contains(current) {
            activeSchemeID = current
        } else {
            activeSchemeID = target.schemeIDs.first
        }
        save()
        applyActiveScheme(to: lighting)
    }

    func selectScheme(_ schemeID: String) {
        selectScheme(schemeID, applyTo: LightModel.shared.liveLighting)
    }

    func selectScheme(_ schemeID: String, applyTo lighting: Lighting?) {
        guard let active = activeShow else { return }
        guard active.schemeIDs.contains(schemeID) else { return }
        activeSchemeID = schemeID
        save()
        applyActiveScheme(to: lighting)
    }

    /// Applies the active Show's selected Color Scheme to the running engine.
    func applyActiveScheme(to lighting: Lighting?) {
        guard let lighting else { return }
        try? lighting.setLiveScheme(activeSchemeID)
    }

    @discardableResult
    func advanceScheme() -> String? {
        advanceScheme(applyTo: LightModel.shared.liveLighting)
    }

    @discardableResult
    func advanceScheme(applyTo lighting: Lighting?) -> String? {
        guard let active = activeShow, !active.schemeIDs.isEmpty else { return nil }
        let next: String
        if let current = activeSchemeID, let idx = active.schemeIDs.firstIndex(of: current) {
            next = active.schemeIDs[(idx + 1) % active.schemeIDs.count]
        } else {
            next = active.schemeIDs[0]
        }
        activeSchemeID = next
        save()
        applyActiveScheme(to: lighting)
        return next
    }

    /// Advances to the next scheme in the active Show only when Auto-Cycle is enabled and the lead deck changes track.
    @discardableResult
    func noteLeadTrackChange(_ trackID: String?) -> Bool {
        noteLeadTrackChange(trackID, applyTo: LightModel.shared.liveLighting)
    }

    @discardableResult
    func noteLeadTrackChange(_ trackID: String?, applyTo lighting: Lighting?) -> Bool {
        guard let trackID else {
            lastLeadTrackID = nil
            return false
        }
        let previous = lastLeadTrackID
        lastLeadTrackID = trackID
        guard autoCycleEnabled, previous != nil, previous != trackID else { return false }
        guard let active = activeShow, active.schemeIDs.count > 1 else { return false }
        advanceScheme(applyTo: lighting)
        return true
    }

    @discardableResult
    func createShow(name: String, schemeIDs: [String] = []) -> LightingShow {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = trimmed.isEmpty ? "New Show" : trimmed
        let valid = normalizedSchemeIDs(schemeIDs)
        let picked = valid.isEmpty ? Array(availableSchemeIDs.prefix(4)) : valid
        let show = LightingShow(id: UUID().uuidString.lowercased(), name: finalName, schemeIDs: picked)
        shows.append(show)
        save()
        return show
    }

    func renameShow(_ id: String, to name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let idx = shows.firstIndex(where: { $0.id == id }) else { return }
        shows[idx].name = trimmed
        save()
    }

    @discardableResult
    func duplicateShow(_ id: String) -> LightingShow? {
        guard let src = shows.first(where: { $0.id == id }) else { return nil }
        let copy = LightingShow(id: UUID().uuidString.lowercased(), name: "\(src.name) Copy", schemeIDs: src.schemeIDs)
        shows.append(copy)
        save()
        return copy
    }

    func deleteShow(_ id: String) {
        deleteShow(id, applyTo: LightModel.shared.liveLighting)
    }

    func deleteShow(_ id: String, applyTo lighting: Lighting?) {
        guard shows.count > 1, let idx = shows.firstIndex(where: { $0.id == id }) else { return }
        shows.remove(at: idx)
        var schemeChanged = false
        if activeShowID == id {
            activeShowID = shows[0].id
            if let cur = activeSchemeID, !shows[0].schemeIDs.contains(cur) {
                activeSchemeID = shows[0].schemeIDs.first
                schemeChanged = true
            } else if activeSchemeID == nil {
                activeSchemeID = shows[0].schemeIDs.first
                schemeChanged = true
            }
        }
        save()
        if schemeChanged { applyActiveScheme(to: lighting) }
    }

    func toggleScheme(_ schemeID: String, in showID: String) {
        toggleScheme(schemeID, in: showID, applyTo: LightModel.shared.liveLighting)
    }

    func toggleScheme(_ schemeID: String, in showID: String, applyTo lighting: Lighting?) {
        guard let idx = shows.firstIndex(where: { $0.id == showID }) else { return }
        var schemeChanged = false
        if let pos = shows[idx].schemeIDs.firstIndex(of: schemeID) {
            guard shows[idx].schemeIDs.count > 1 else { return }
            shows[idx].schemeIDs.remove(at: pos)
            if activeShowID == showID, activeSchemeID == schemeID {
                activeSchemeID = shows[idx].schemeIDs.first
                schemeChanged = true
            }
        } else {
            shows[idx].schemeIDs.append(schemeID)
            if activeShowID == showID, activeSchemeID == nil {
                activeSchemeID = schemeID
                schemeChanged = true
            }
        }
        save()
        if schemeChanged { applyActiveScheme(to: lighting) }
    }

    func moveScheme(in showID: String, from: Int, to: Int) {
        guard let idx = shows.firstIndex(where: { $0.id == showID }) else { return }
        var ids = shows[idx].schemeIDs
        guard ids.indices.contains(from), ids.indices.contains(to), from != to else { return }
        let item = ids.remove(at: from)
        ids.insert(item, at: to)
        shows[idx].schemeIDs = ids
        save()
    }

    // MARK: persistence

    private func normalizedSchemeIDs(_ ids: [String]) -> [String] {
        let allowed = Set(availableSchemeIDs)
        var seen: Set<String> = []
        var out: [String] = []
        for id in ids where !id.isEmpty && !seen.contains(id) {
            if allowed.isEmpty || allowed.contains(id) {
                seen.insert(id)
                out.append(id)
            }
        }
        return out
    }

    private func seedDefaults() -> [LightingShow] {
        let all = availableSchemeIDs
        func pick(_ preferred: [String]) -> [String] {
            let matched = preferred.filter { all.contains($0) }
            return matched.isEmpty ? Array(all.prefix(4)) : matched
        }
        return [
            LightingShow(id: "club-night", name: "Club Night", schemeIDs: pick(["ice_fire", "magenta_cyan", "red_blue", "acid_uv", "techno_rw"])),
            LightingShow(id: "warm-lounge", name: "Warm Lounge", schemeIDs: pick(["sodium", "amber_white", "tungsten", "sunset"])),
            LightingShow(id: "full-spectrum", name: "Full Spectrum", schemeIDs: pick(["festival", "deep_ocean", "purple_amber", "gold_white", "laser_green", "ice_cyan"])),
        ]
    }

    private func load() {
        loading = true
        defer { loading = false }
        if let data = try? Data(contentsOf: storeURL),
           let decoded = try? JSONDecoder().decode(DiskState.self, from: data),
           !decoded.shows.isEmpty {
            shows = decoded.shows
            activeShowID = shows.contains(where: { $0.id == decoded.activeShowID }) ? decoded.activeShowID : shows[0].id
            autoCycleEnabled = decoded.autoCycleEnabled
            if let cur = decoded.activeSchemeID, activeShow?.schemeIDs.contains(cur) == true {
                activeSchemeID = cur
            } else {
                activeSchemeID = activeShow?.schemeIDs.first
            }
            return
        }
        shows = seedDefaults()
        activeShowID = shows[0].id
        activeSchemeID = shows[0].schemeIDs.first
        autoCycleEnabled = false
    }

    private func save() {
        guard !LightModel.isSnapshot || catalogOverride != nil else { return }
        let url = storeURL
        let state = DiskState(
            shows: shows,
            activeShowID: activeShowID,
            activeSchemeID: activeSchemeID,
            autoCycleEnabled: autoCycleEnabled
        )
        saveQueue.async {
            let dir = url.deletingLastPathComponent()
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let enc = JSONEncoder()
            enc.outputFormatting = [.prettyPrinted, .sortedKeys]
            if let data = try? enc.encode(state) {
                try? data.write(to: url, options: .atomic)
            }
        }
    }
}
