import Foundation
import Observation
import SummitKit
import SummitUI

/// Device sync state for the Sync screen and the sidebar LED: devices (hot-plug polling), the library of playlists
/// that can go to devices, per-device picks, the one running job, the preview, the Wi-Fi card report, the phone.
/// One per window (`SyncModel.shared(for:)`), so leaving and re-entering Sync keeps everything.
@MainActor @Observable
final class SyncModel {
    enum Availability: Equatable { case unknown, available, remote, forbidden }

    let api: APIClient
    let toasts: ToastCenter

    var availability: Availability = .unknown
    var devices: [SyncDeviceStatus] = []
    var selected: String {
        didSet { if selected != oldValue { UserDefaults.standard.set(selected, forKey: "summit.sync.device") } }
    }

    var library: SyncLibrary?
    var libError: String?
    var libLoading = false
    var config: SyncConfig?

    var garminPicks: Set<String> = []
    var fiioPicks: Set<String> = []
    /// FiiO: nil config = "every playlist" until a box is unticked.
    var fiioAll = true
    var scope = "library"
    var sourceFilter = "all"
    var textFilter = ""

    var contents: [String: SyncContents] = [:]
    /// Contents read in progress / failed, per device (shown inside "On device", not in the job box).
    var contentsMessage: [String: String] = [:]
    var contentsError: [String: String] = [:]

    var job: SyncJob?
    var jobBoxVisible = false
    var plan: PlanSheetModel?
    var lastPlanArgs: JSONValue?

    var wifi: WifiCardStatus?
    var lan: LanInfo?
    var lanError: String?
    var stream: StreamInfo?
    var streamError: String?

    /// Set by the Sync screen while it's on screen: hot-plug polls every 3 s instead of 8 s.
    var onScreen = false
    /// Summit playlists changed while Sync was hidden: re-read the playlist summary next time.
    var stale = false

    @ObservationIgnored private var started = false
    @ObservationIgnored private var jobTask: Task<Void, Never>?
    @ObservationIgnored private var saveTask: Task<Void, Never>?
    @ObservationIgnored private var wifiAt = Date.distantPast

    private static var instances: [ObjectIdentifier: SyncModel] = [:]
    static func shared(api: APIClient, toasts: ToastCenter) -> SyncModel {
        let k = ObjectIdentifier(api)
        if let m = instances[k] { return m }
        let m = SyncModel(api: api, toasts: toasts)
        instances[k] = m
        return m
    }

    init(api: APIClient, toasts: ToastCenter) {
        self.api = api
        self.toasts = toasts
        selected = UserDefaults.standard.string(forKey: "summit.sync.device") ?? ""
        if !api.isLocal { availability = .remote }
    }

    var device: SyncDeviceStatus? { devices.first { $0.id == selected } }
    var anyConnected: Bool { devices.contains { $0.connected } }
    var jobRunning: Bool { job?.running == true }
    var picks: Set<String> { selected == "fiio" ? fiioPicks : garminPicks }

    // MARK: start / polling

    /// Begin polling (idempotent).
    func start() {
        guard !started else { return }
        started = true
        guard availability != .remote else { return }
        Task {
            await loadConfig()
            await loadDevices()
            await loadPhone()
            if availability == .forbidden { return }
            if selected.isEmpty || (selected != "phone" && device == nil) {
                selected = devices.first { $0.connected }?.id ?? devices.first?.id ?? "garmin"
            }
            await pollJob()
            // Hot-plug: every 3 s while Sync is on screen.
            var last = Date()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                // Off screen the shell's own 8 s poll drives the sidebar LED; here only hot-plug while visible.
                guard onScreen, Date().timeIntervalSince(last) >= 3 else { continue }
                last = Date()
                let before = devices.map { "\($0.id):\($0.connected)" }
                await loadDevices()
                if availability == .forbidden { return }
                if onScreen, before != devices.map({ "\($0.id):\($0.connected)" }), let d = device, d.connected { readContents() }
                if onScreen, selected == "fiio", device?.connected == false, Date().timeIntervalSince(wifiAt) > 15 { await loadWifi() }
                if onScreen, selected == "phone" { await loadPhone() }
            }
        }
    }

    /// Entering the screen: fresh devices, the library if stale, contents of the open device.
    func appeared() {
        onScreen = true
        start()
        guard availability != .remote else { Task { await loadPhone() }; return }
        Task {
            await loadDevices()
            if library == nil || stale { stale = false; await loadLibrary() }
            openDevice(selected, force: true)
        }
    }

    func loadConfig() async {
        guard availability != .remote else { return }
        do {
            let c = try await api.syncSettings()
            config = c
            garminPicks = Set(c.garmin_playlists ?? [])
            fiioAll = c.fiio_playlists == nil
            fiioPicks = Set(c.fiio_playlists ?? [])
            scope = c.fiio_scope ?? "library"
        } catch {
            if isForbidden(error) { availability = .forbidden }
        }
    }

    func loadDevices() async {
        guard availability != .remote else { return }
        do {
            Self.set(&devices, try await api.syncDeviceList())
            Self.set(&availability, .available)
        } catch {
            if isForbidden(error) { Self.set(&availability, .forbidden) }
        }
    }

    func loadLibrary(force: Bool = false) async {
        libLoading = true
        defer { libLoading = false }
        do {
            library = try await api.syncLibrarySummary(force: force)
            libError = nil
            if fiioAll, let l = library { fiioPicks = Set(l.playlists.filter { $0.syncable > 0 }.map(\.name)) }
        } catch {
            library = nil
            libError = error.summitMessage
        }
    }

    func loadWifi() async {
        wifiAt = Date()
        wifi = try? await api.wifiCardStatus()
    }

    func loadPhone() async {
        // [akshell] Polled every few seconds: assign only real changes, so an idle Settings / Sync screen doesn't
        // re-evaluate (and re-lay out) its sections on every poll.
        do { Self.set(&stream, try await api.streamInfo()); Self.set(&streamError, nil) } catch { Self.set(&streamError, error.summitMessage) }
        guard api.isLocal else { return }
        do { Self.set(&lan, try await api.lanStatus()); Self.set(&lanError, nil) } catch { Self.set(&lanError, error.summitMessage) }
    }

    /// Writes only when the value changed (an @Observable write always notifies, even with the same value).
    private static func set<T: Equatable>(_ v: inout T, _ new: T) { if v != new { v = new } }

    private func isForbidden(_ e: Error) -> Bool {
        if case .http(403, _)? = e as? SummitError { return true }
        return false
    }

    // MARK: devices

    func openDevice(_ id: String, force: Bool = false) {
        guard force || id != selected else { return }
        selected = id
        if id == "phone" { Task { await loadPhone() }; return }
        if let d = device, d.connected { readContents() }
        else if id == "fiio" { Task { await loadWifi() } }
    }

    /// Show the cached read at once, then start a fresh `contents` job (silently skipped when another job runs).
    func readContents() {
        let dev = selected
        guard dev == "garmin" || dev == "fiio" else { return }
        Task {
            do {
                if let c = try await api.cachedContents(device: dev) { contents[dev] = c }
                contentsError[dev] = nil
                if let j = try await api.startDeviceJob("contents", device: dev) { job = j; contentsMessage[dev] = j.message }
                await pollJob()
            } catch {
                let msg = error.summitMessage
                if !msg.hasPrefix("Busy") { toasts.error(msg) }
            }
        }
    }

    func eject() {
        Task {
            do {
                try await api.ejectCard()
                toasts.show(L("sy.ejected"))
                await loadDevices()
            } catch { toasts.error(error.summitMessage) }
        }
    }

    // MARK: picks

    func isPicked(_ name: String) -> Bool { picks.contains(name) }

    func setPicked(_ name: String, _ on: Bool) {
        if selected == "fiio" {
            if on { fiioPicks.insert(name) } else { fiioPicks.remove(name) }
            fiioChanged()
        } else {
            if on { garminPicks.insert(name) } else { garminPicks.remove(name) }
        }
    }

    func pick(_ names: [String], _ on: Bool) {
        if selected == "fiio" {
            if on { fiioPicks.formUnion(names) } else { fiioPicks.subtract(names) }
            fiioChanged()
        } else {
            if on { garminPicks.formUnion(names) } else { garminPicks.subtract(names) }
        }
    }

    func clearPicks() {
        if selected == "fiio" { fiioPicks.removeAll(); fiioChanged() } else { garminPicks.removeAll() }
    }

    func setScope(_ s: String) { scope = s; saveFiioPicks() }

    private func fiioChanged() {
        if let l = library { fiioAll = l.playlists.allSatisfy { $0.syncable == 0 || fiioPicks.contains($0.name) } }
        saveFiioPicks()
    }

    /// The player reads the card's picks over Wi-Fi, so they're saved as they change (400 ms debounce).
    func saveFiioPicks() {
        saveTask?.cancel()
        let body: [String: JSONValue] = ["fiio_playlists": fiioAll ? .null : JSONValue(ordered(fiioPicks)), "fiio_scope": .string(scope)]
        saveTask = Task {
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled else { return }
            do { try await api.saveSyncSettings(body) } catch { toasts.error(error.summitMessage) }
        }
    }

    /// Library order (Summit's, then rekordbox's, then the Music app's), whatever order they were ticked in.
    func ordered(_ names: Set<String>) -> [String] {
        guard let l = library else { return names.sorted() }
        return l.playlists.map(\.name).filter { names.contains($0) }
    }

    var filteredPlaylists: [SyncPlaylist] {
        guard let l = library else { return [] }
        let f = textFilter.trimmingCharacters(in: .whitespaces).lowercased()
        return l.playlists.filter {
            (sourceFilter == "all" || $0.source == sourceFilter || (sourceFilter == "selected" && picks.contains($0.name))) && (f.isEmpty || $0.name.lowercased().contains(f) || $0.display.lowercased().contains(f))
        }
    }
    var isFiltered: Bool { sourceFilter != "all" || !textFilter.trimmingCharacters(in: .whitespaces).isEmpty }

    var selectionSummary: String {
        guard let l = library else { return "" }
        let chosen = l.playlists.filter { picks.contains($0.name) }
        if chosen.isEmpty { return selected == "fiio" && scope == "library" ? "" : L("sy.pickOne") }
        let n = chosen.reduce(0) { $0 + $1.syncable }, b = chosen.reduce(0) { $0 + $1.bytes }
        return SyncText.selSummary(playlists: chosen.count, tracks: n, bytes: b)
    }

    var canPreview: Bool {
        guard let d = device, d.connected, !jobRunning, library != nil else { return false }
        if d.id == "garmin" || scope == "playlists" { return !picks.isEmpty }
        return true
    }

    /// Why "Preview sync" is greyed out, in words.
    var previewBlocker: String? {
        guard let d = device else { return nil }
        if !d.connected { return SyncText.notConnectedHelp(d.id, mount: d.mount) }
        if jobRunning { return L("sync.why.busy", en: "Wait for the running job to finish.") }
        if library == nil { return libError ?? L("sy.loading") }
        if (d.id == "garmin" || scope == "playlists") && picks.isEmpty { return L("sy.pickOne") }
        return nil
    }

    /// "Send to device…" from Playlists: tick a Summit playlist for the device on screen (the watch if none).
    func preselect(summitID pid: String) async {
        if library == nil { await loadLibrary() }
        guard let p = library?.playlists.first(where: { $0.source == "summit" && $0.summitID == pid }), p.syncable > 0 else {
            toasts.show(L("sy.notSyncable")); return
        }
        let d = selected == "fiio" ? "fiio" : "garmin"
        if selected != d { openDevice(d) }
        sourceFilter = "summit"; textFilter = ""
        pick([p.name], true)
        toasts.show(L("sy.preselected", ["x": p.display, "d": SyncText.deviceName(d)]))
    }

    // MARK: jobs

    private func planArgs() -> JSONValue {
        if selected == "garmin" { return ["playlists": JSONValue(ordered(garminPicks))] }
        return ["playlists": fiioAll ? .null : JSONValue(ordered(fiioPicks)), "scope": .string(scope)]
    }

    func preview() {
        let args = planArgs()
        lastPlanArgs = args
        start("plan", args)
    }

    func syncNow() {
        plan = nil
        start("sync", lastPlanArgs ?? planArgs())
    }

    func wipe() { start("wipe", ["confirm": "DELETE"]) }

    private func start(_ action: String, _ body: JSONValue) {
        let dev = selected
        Task {
            // A routine contents read may still be running: let it finish rather than answer "Busy".
            if let j = job, j.running, j.kind == "contents" {
                while job?.running == true, job?.kind == "contents" { await pollJob(); try? await Task.sleep(for: .milliseconds(200)) }
            }
            do {
                job = try await api.startDeviceJob(action, device: dev, body: body)
                jobBoxVisible = true
                await pollJob()
            } catch { toasts.error(error.summitMessage) }
        }
    }

    func cancelJob() { Task { try? await api.cancelDeviceJob(); await pollJob() } }

    /// Poll the job every 600 ms while it runs (1.5 s after an error); handles its end once.
    func pollJob() async {
        guard jobTask == nil else { return }
        let t = Task { [weak self] in
            guard let self else { return }
            var was = self.job
            while !Task.isCancelled {
                do {
                    let j = try await self.api.syncCurrentJob()
                    self.job = j
                    if let j, j.kind == "contents" {
                        if j.running { self.contentsMessage[j.device] = j.message }
                        else { self.contentsMessage[j.device] = nil }
                        if j.status == "error" { self.contentsError[j.device] = j.error }
                    } else if j?.running == true { self.jobBoxVisible = true }
                    if let j, !j.running {
                        if let w = was, w.running, w.id == j.id { await self.finished(j) }
                        break
                    }
                    if j == nil { break }
                    was = j
                    try? await Task.sleep(for: .milliseconds(600))
                } catch {
                    if self.availability == .forbidden { break }
                    try? await Task.sleep(for: .milliseconds(1500))
                }
            }
            self.jobTask = nil
        }
        jobTask = t
        await t.value
    }

    private func finished(_ j: SyncJob) async {
        guard j.status == "done" else { return }
        switch j.kind {
        case "contents":
            if let r = j.result, let c = try? r.decode(SyncContents.self) { contents[j.device] = c }
        case "plan":
            jobBoxVisible = false
            if let r = j.result, let p = try? r.decode(SyncPlan.self), selected == j.device {
                plan = PlanSheetModel(device: j.device, plan: p)
                // Its window (Return = Sync now) opens on the Sync screen only, never over the decks.
                if !onScreen { toasts.show(L("sync.planReady", en: "The sync preview is ready on the Sync screen.")) }
            }
        default:
            await loadDevices()
            try? await Task.sleep(for: .milliseconds(300))
            if selected == j.device, device?.connected == true { readContents() }
        }
    }

    /// The finished job's result in a sentence.
    func resultText(_ j: SyncJob) -> String {
        guard let r = j.result else { return "" }
        let errs = (r["errors"]?.int ?? 0) > 0 ? L("sy.r.errors", ["n": r["errors"]!.int!]) : ""
        if j.kind == "wipe" { return L("sy.r.wipe", ["n": SyncFmt.num(r["deleted"]?.int), "f": SyncFmt.bytes(r["free"]?.double)]) }
        if j.device == "garmin" {
            return L("sy.r.garmin", ["n": SyncFmt.num(r["sent"]?.int), "b": SyncFmt.bytes(r["sent_bytes"]?.double), "d": r["deleted"]?.int ?? 0,
                                     "p": r["playlists"]?.int ?? 0, "f": SyncFmt.bytes(r["free"]?.double)]) + errs
        }
        var s = L("sy.r.fiio", ["n": SyncFmt.num(r["copied"]?.int), "b": SyncFmt.bytes(r["copied_bytes"]?.double), "d": r["deleted"]?.int ?? 0,
                                "p": r["playlists"]?.int ?? 0, "f": SyncFmt.bytes(r["free"]?.double)])
        if let n = r["renamed"]?.int, n > 0 { s += L("sy.r.renamed", ["n": n]) }
        if let n = r["held"]?.int, n > 0 {
            s += " " + L("sync.r.held", en: "{n} not deleted, because some songs couldn't be copied.", ["n": SyncFmt.num(n)])
        }
        if let n = r["app_tracks"]?.int, n > 0 { s += L("sy.r.app", ["n": SyncFmt.num(n)]) }
        return s + errs
    }

    // MARK: phone / LAN

    func setLan(enabled: Bool? = nil, newCode: Bool = false) {
        Task {
            do { lan = try await api.setLan(enabled: enabled, newCode: newCode) } catch { toasts.error(error.summitMessage) }
        }
    }

    func forget(_ d: LanInfo.Device) {
        Task {
            do {
                lan = try await api.forgetLanDevice(d.id)
                toasts.show(L("sync.forgot", en: "Forgot {x}. It has to pair again to sync.", ["x": d.name]))
            } catch { toasts.error(error.summitMessage) }
        }
    }

    func setKeepAwake(_ on: Bool) {
        Task {
            do { _ = try await api.setKeepAwake(on); stream = try? await api.streamInfo() } catch { toasts.error(error.summitMessage) }
        }
    }

    func streamCopies(_ run: Bool) {
        Task {
            do {
                _ = run ? try await api.startStreamCopies() : try await api.stopStreamCopies()
                stream = try? await api.streamInfo()
            } catch { toasts.error(error.summitMessage) }
        }
    }

    /// Phone tile LED: a Tailscale phone online, or a paired device seen in the last 10 minutes.
    var phoneActive: Bool {
        let peers = stream?.tailscale?["peers"]?.array ?? []
        if peers.contains(where: { $0["online"]?.bool == true }) { return true }
        let now = Date().timeIntervalSince1970
        return lan?.devices.contains { ($0.seen ?? 0) > now - 600 } ?? false
    }
}

/// The preview sheet's content.
struct PlanSheetModel: Identifiable {
    let id = UUID()
    let device: String
    let plan: SyncPlan
}
