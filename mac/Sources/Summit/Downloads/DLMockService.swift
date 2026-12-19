// [downloads] A pretend SoundCloud / Bandcamp / Beatport for snapshots, tests and trying the page with no account
// (`SUMMIT_DL_MOCK=1`, or `=empty` for signed-out). Every name is invented. It behaves like the shipped service
// layer: nothing is ever downloaded by the app. A Bandcamp purchase or a free SoundCloud download is a "needs you"
// job; the file the DJ "saves" (`deliver`) arrives as small real WAV files in the staging folder, so the cleanup,
// the hand-off and the library scan run on real audio. SoundCloud starts as "needs setup". No network.
import AppKit
import Foundation

final class DLMockService: DLService, @unchecked Sendable {
    let isMock = true

    struct Track {
        var id: String
        var service: String
        var kind = "track"
        var title: String
        var artist: String
        var mix: String?
        var uploader: String?
        var album: String?
        var label: String?
        var secs: Int
        var availability: [String: Any]
        var albumTracks: [(String, Int)] = []
        var collections: [String]
    }

    private let lock = NSLock()
    private var signedIn: Set<String>
    private var selected: Set<String> = ["soundcloud:likes", "soundcloud:playlist:801", "bandcamp:purchases", "bandcamp:wishlist"]
    private var tracks: [Track] = []
    private var jobs: [String: DLJob] = [:]
    private var jobOrder: [String] = []
    private var staging: URL
    private var inbox: URL
    private var cart: [String] = []
    private var soundcloudSetUp = false

    /// After "Open" the saved file "arrives" by itself after this long (nil: never; tests and snapshots call `deliver`).
    var gatedArrivesAfter: Double? = 2.0
    /// Length of the generated audio. The library scan skips files under a minute.
    var audioSeconds = 62.0

    /// `librarySample`: a few (title, artist, ms) from the real library, so the pretend lists also hold tracks the
    /// DJ already has (and one in another version).
    /// `soundcloud`: pretend the DJ registered a SoundCloud app and signed in (off: "needs setup", as shipped).
    init(staging: URL, inbox: URL, signedIn: Bool = true, soundcloud: Bool = false, librarySample: [(title: String, artist: String, ms: Int64)] = []) {
        self.staging = staging
        self.inbox = inbox
        self.signedIn = signedIn ? (soundcloud ? ["soundcloud", "bandcamp"] : ["bandcamp"]) : []
        soundcloudSetUp = soundcloud
        try? FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
        tracks = Self.world(librarySample)
    }

    // MARK: the pretend world

    static func world(_ lib: [(title: String, artist: String, ms: Int64)]) -> [Track] {
        let none: [String: Any] = ["how": "none"]
        var t: [Track] = [
            Track(id: "soundcloud:track:101", service: "soundcloud", title: "Glasswork", artist: "Mira Halden", mix: "Extended Mix", uploader: "Mira Halden", secs: 372,
                  availability: ["how": "on_site", "url": "https://soundcloud.com/mira-halden/glasswork"], collections: ["soundcloud:likes"]),
            Track(id: "soundcloud:track:102", service: "soundcloud", title: "Low Tide", artist: "Okto Verde", uploader: "Okto Verde", secs: 341,
                  availability: ["how": "gated", "url": "https://hypeddit.com/okto-verde/low-tide", "gate": "Hypeddit", "label": "Free download"], collections: ["soundcloud:likes", "soundcloud:playlist:801"]),
            Track(id: "soundcloud:track:103", service: "soundcloud", title: "Night Bus", artist: "Tessel", mix: "Kaito Remix", uploader: "Lantern Recordings", label: "Lantern Recordings", secs: 398,
                  availability: none, collections: ["soundcloud:likes"]),
            Track(id: "soundcloud:track:104", service: "soundcloud", title: "Paper Lanterns", artist: "Arlo Finch", uploader: "Arlo Finch", secs: 305,
                  availability: ["how": "buy", "url": "https://arlofinch.bandcamp.com/track/paper-lanterns", "store": "bandcamp", "label": "Buy on Bandcamp"], collections: ["soundcloud:likes"]),
            Track(id: "soundcloud:track:105", service: "soundcloud", title: "Half Light", artist: "Sun Dial Club", uploader: "Sun Dial Club", secs: 287, availability: none, collections: ["soundcloud:likes"]),
            Track(id: "soundcloud:track:106", service: "soundcloud", title: "Kiln", artist: "Hanna Brandt", uploader: "Hanna Brandt", secs: 414, availability: none, collections: ["soundcloud:playlist:801"]),
            Track(id: "soundcloud:track:107", service: "soundcloud", title: "Harbour Lights", artist: "Port Velo", mix: "Dub", uploader: "Port Velo", secs: 366,
                  availability: ["how": "gated", "url": "https://toneden.io/port-velo/harbour-lights-dub", "gate": "ToneDen", "label": "Free download"], collections: ["soundcloud:playlist:801"]),
            Track(id: "soundcloud:track:108", service: "soundcloud", title: "Ferry Song", artist: "Okto Verde", uploader: "Okto Verde", secs: 322, availability: none, collections: ["soundcloud:playlist:802"]),
            Track(id: "bandcamp:album:4100", service: "bandcamp", kind: "album", title: "Night Works", artist: "Mira Halden", album: "Night Works", label: "Lantern Recordings", secs: 0,
                  availability: ["how": "direct"], albumTracks: [("Glass", 351), ("Copper (Extended Mix)", 402), ("Salt", 318)], collections: ["bandcamp:purchases"]),
            Track(id: "bandcamp:track:4200", service: "bandcamp", title: "Juniper", artist: "Okto Verde", album: "Juniper", secs: 336, availability: ["how": "direct"], collections: ["bandcamp:purchases"]),
            Track(id: "bandcamp:track:4201", service: "bandcamp", title: "Slow Arcade", artist: "Vale & Wren", album: "Slow Arcade EP", secs: 389, availability: ["how": "direct"], collections: ["bandcamp:purchases"]),
            Track(id: "bandcamp:track:4300", service: "bandcamp", title: "Tin Roof", artist: "Calder Moss", album: "Tin Roof", secs: 294,
                  availability: ["how": "not_purchased", "url": "https://caldermoss.bandcamp.com/track/tin-roof"], collections: ["bandcamp:wishlist"]),
            Track(id: "bandcamp:track:4301", service: "bandcamp", title: "Weathervane", artist: "Calder Moss", album: "Weathervane", secs: 301,
                  availability: ["how": "not_purchased", "url": "https://caldermoss.bandcamp.com/track/weathervane"], collections: ["bandcamp:wishlist"]),
        ]
        // Tracks the DJ already has, as a service would spell them; and one of them in a version they don't have.
        let homes = ["bandcamp:purchases", "soundcloud:likes", "bandcamp:purchases", "bandcamp:purchases", "soundcloud:likes", "soundcloud:playlist:801"]
        for (i, l) in lib.prefix(6).enumerated() {
            let bc = homes[i].hasPrefix("bandcamp")
            t.append(Track(id: bc ? "bandcamp:track:\(5000 + i)" : "soundcloud:track:\(900 + i)", service: bc ? "bandcamp" : "soundcloud",
                           title: i % 2 == 0 ? l.title : "\(l.artist) - \(l.title) [FREE DL]", artist: i % 2 == 0 ? l.artist : "Night Bus Radio",
                           uploader: "Night Bus Radio", secs: Int((l.ms + 600) / 1000), availability: bc ? ["how": "direct"] : none, collections: [homes[i]]))
        }
        if let l = lib.dropFirst(6).first ?? lib.first {
            let base = l.title.split(separator: "(").first.map { $0.trimmingCharacters(in: .whitespaces) } ?? l.title
            t.append(Track(id: "soundcloud:track:950", service: "soundcloud", title: base, artist: l.artist, mix: "Hollow Coast Remix", uploader: "Hollow Coast",
                           secs: Int(l.ms / 1000) + 41, availability: ["how": "gated", "url": "https://hypeddit.com/hollow-coast/remix", "gate": "Hypeddit", "label": "Free download"], collections: ["soundcloud:likes"]))
        }
        return t
    }

    private static let lists: [(id: String, service: String, kind: String, title: String)] = [
        ("soundcloud:likes", "soundcloud", "likes", "Likes"),
        ("soundcloud:playlist:801", "soundcloud", "playlist", "Deep Cuts"),
        ("soundcloud:playlist:802", "soundcloud", "playlist", "Warm Up Ideas"),
        ("bandcamp:purchases", "bandcamp", "purchases", "Purchases"),
        ("bandcamp:wishlist", "bandcamp", "wishlist", "Wishlist"),
    ]

    private func remoteJSON(_ t: Track) -> [String: Any] {
        var o: [String: Any] = [
            "id": t.id, "service": t.service, "kind": t.kind, "remote_id": String(t.id.split(separator: ":").last ?? ""),
            "title": t.title, "artist": t.artist, "raw_title": t.mix.map { "\(t.title) (\($0))" } ?? t.title,
            "permalink_url": "https://\(t.service).example/\(t.id.replacingOccurrences(of: ":", with: "/"))",
            "availability": t.availability, "collections": t.collections,
        ]
        if let m = t.mix { o["mix_name"] = m }
        if let u = t.uploader { o["uploader"] = u }
        if let a = t.album { o["album"] = a }
        if let l = t.label { o["label"] = l }
        if t.secs > 0 { o["duration_ms"] = t.secs * 1000 }
        if !t.albumTracks.isEmpty {
            o["album_tracks"] = t.albumTracks.enumerated().map { i, a in ["title": a.0, "track_number": i + 1, "duration_ms": a.1 * 1000] as [String: Any] }
        }
        return o
    }

    // MARK: accounts

    func accounts(verify: Bool) async throws -> [DLAccount] {
        lock.withLock {
            ["soundcloud", "bandcamp", "beatport"].map { s in
                let on = signedIn.contains(s)
                let state = s == "beatport" ? "connected" : on ? "connected" : (s == "soundcloud" && !soundcloudSetUp) ? "needs_setup" : "signed_out"
                return DLAccount(service: s, state: state,
                                 signIn: s == "soundcloud" ? "oauth" : s == "bandcamp" ? "web_session" : "none",
                                 username: s == "beatport" ? nil : on ? "nightbus" : nil, profileUrl: nil,
                                 can: s == "beatport" ? ["search"] : on ? ["read", "search"] : [], hint: nil)
            }
        }
    }
    func authBegin(service: String) async throws -> DLAuthStep {
        // The pretend world signs in at once.
        lock.withLock { _ = signedIn.insert(service); if service == "soundcloud" { soundcloudSetUp = true } }
        return DLAuthStep()
    }
    func authConfigure(service: String, clientID: String, clientSecret: String) async throws {}
    func authComplete(service: String, callbackURL: String) async throws { lock.withLock { _ = signedIn.insert(service) } }
    func authSetCookies(service: String, cookies: [[String: Any]]) async throws { lock.withLock { _ = signedIn.insert(service) } }
    func signOut(service: String) async throws { lock.withLock { _ = signedIn.remove(service) } }

    // MARK: lists

    func collections(fetch: Bool) async throws -> [DLCollection] {
        lock.withLock {
            Self.lists.filter { signedIn.contains($0.service) }.map { l in
                DLCollection(id: l.id, service: l.service, kind: l.kind, title: l.title,
                             trackCount: tracks.filter { $0.collections.contains(l.id) }.reduce(0) { $0 + max(1, $1.albumTracks.count) },
                             url: "https://\(l.service).example/\(l.kind)", selected: selected.contains(l.id), refreshedAtMs: nil)
            }
        }
    }
    func select(collection: String, selected on: Bool) async throws {
        lock.withLock { if on { _ = selected.insert(collection) } else { _ = selected.remove(collection) } }
    }
    func refresh(collections: [String]) async throws -> [String: String] {
        try? await Task.sleep(for: .milliseconds(150))
        return [:]
    }
    func tracks(collection: String) async throws -> Data {
        let rows = lock.withLock { tracks.filter { $0.collections.contains(collection) }.map(remoteJSON) }
        return try JSONSerialization.data(withJSONObject: rows)
    }

    // MARK: downloads

    func download(ids: [String]) async throws {
        lock.withLock {
            for id in ids where jobs[id] == nil || ["failed", "cancelled"].contains(jobs[id]!.state) {
                guard let t = tracks.first(where: { $0.id == id }) else { continue }
                let how = t.availability["how"] as? String
                let url: String, why: String
                switch how {
                case "direct":
                    url = "https://bandcamp.example/\(t.id.replacingOccurrences(of: ":", with: "/"))"
                    why = "You bought this on Bandcamp. On its page click “download”, choose the format, and save the file"
                case "gated":
                    url = t.availability["url"] as? String ?? ""
                    why = "A free download behind \((t.availability["gate"] as? String) ?? "a gate"). Follow its steps, then save the file"
                case "on_site":
                    url = t.availability["url"] as? String ?? ""
                    why = "The artist offers this file. Click Download under the track on SoundCloud"
                default: continue
                }
                jobs[id] = DLJob(id: id, state: "needs_you", needsYou: DLNeedsYou(url: url, reason: why, saveTo: inbox.path, openedAtMs: nil), bytesDone: 0, bytesTotal: nil, files: [], error: nil, errorCode: nil)
                if !jobOrder.contains(id) { jobOrder.append(id) }
            }
        }
    }

    func jobs() async throws -> [DLJob] { lock.withLock { jobOrder.compactMap { jobs[$0] } } }
    func cancel(ids: [String]) async throws {
        lock.withLock { for id in ids where jobs[id] != nil && !["done", "imported"].contains(jobs[id]!.state) { jobs[id]!.state = "cancelled" } }
    }
    func retry(ids: [String]) async throws {
        lock.withLock { for id in ids where jobs[id] != nil { jobs[id]!.state = "cancelled" } }
        try await download(ids: ids)
    }
    func opened(id: String) async throws {
        let wait = lock.withLock { () -> Double? in
            jobs[id]?.needsYou?.openedAtMs = Int64(Date().timeIntervalSince1970 * 1000)
            return gatedArrivesAfter
        }
        if let wait {
            Task.detached { [weak self] in
                try? await Task.sleep(for: .seconds(wait))
                self?.deliver(id)
            }
        }
    }
    /// The file (or album zip) the DJ saved "arrives" in the inbox and is claimed for its job: unpacked into staging.
    func deliver(_ id: String) {
        guard let t = lock.withLock({ tracks.first { $0.id == id } }), lock.withLock({ jobs[id]?.state == "needs_you" }) else { return }
        var files: [DLJobFile] = []
        if t.albumTracks.isEmpty {
            files.append(DLJobFile(path: write(t, name: fileName(t.artist, t.mix.map { "\(t.title) (\($0))" } ?? t.title), seed: id).path, role: "audio", trackNumber: nil, title: nil))
        } else {
            for (i, a) in t.albumTracks.enumerated() {
                let f = write(t, name: String(format: "%@ - %@ - %02d %@", t.artist, t.title, i + 1, a.0), seed: "\(id)#\(i)", sub: t.title)
                files.append(DLJobFile(path: f.path, role: "audio", trackNumber: i + 1, title: a.0))
            }
        }
        if t.service == "bandcamp", let png = Self.cover(seed: id) {
            let cover = lock.withLock { staging }.appendingPathComponent(t.albumTracks.isEmpty ? "\(fileName(t.artist, t.title)).cover.png" : "\(t.title)/cover.png")
            try? png.write(to: cover)
            files.append(DLJobFile(path: cover.path, role: "artwork", trackNumber: nil, title: nil))
        }
        lock.withLock {
            jobs[id]?.state = "done"
            jobs[id]?.needsYou = nil
            jobs[id]?.files = files
        }
    }
    func markImported(ids: [String]) async throws { lock.withLock { for id in ids where jobs[id] != nil { jobs[id]!.state = "imported" } } }
    func remove(ids: [String], deleteFiles: Bool) async throws {
        lock.withLock {
            for id in ids {
                if deleteFiles { for f in jobs[id]?.files ?? [] { try? FileManager.default.removeItem(atPath: f.path) } }
                jobs[id] = nil
                jobOrder.removeAll { $0 == id }
            }
        }
    }
    func scanInbox() async throws -> Int { 0 }
    func folders() async throws -> DLFolders { lock.withLock { DLFolders(staging: staging.path, inbox: inbox.path, alsoWatch: []) } }
    func setFolders(staging s: String?, inbox i: String?, alsoWatch: [String]?) async throws -> DLFolders {
        lock.withLock {
            if let s { staging = URL(fileURLWithPath: s) }
            if let i { inbox = URL(fileURLWithPath: i) }
        }
        return try await folders()
    }

    private func fileName(_ artist: String, _ title: String) -> String {
        "\(artist) - \(title)".replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: ":", with: "_")
    }

    private func write(_ t: Track, name: String, seed: String, sub: String? = nil) -> URL {
        let dir = sub.map { staging.appendingPathComponent($0) } ?? staging
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(name + ".wav")
        try? Self.wav(seconds: audioSeconds, seed: seed).write(to: url)
        return url
    }

    /// A quiet two-tone WAV (8 kHz mono, 16-bit); the tones depend on `seed`, so every file's content differs.
    static func wav(seconds: Double, seed: String) -> Data {
        let sr = 8000.0
        let n = Int(seconds * sr)
        var h: UInt64 = 1469598103934665603
        for b in seed.utf8 { h = (h ^ UInt64(b)) &* 1099511628211 }
        let f1 = 110 + Double(h % 400), f2 = 220 + Double((h >> 16) % 500)
        var pcm = [Int16](repeating: 0, count: n)
        for i in 0..<n {
            let t = Double(i) / sr
            let beat = t * 2.1
            let env = exp(-(beat - floor(beat)) * 5)
            pcm[i] = Int16((0.22 * sin(2 * .pi * f1 * t) * env + 0.1 * sin(2 * .pi * f2 * t)) * 30000)
        }
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        d.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + n * 2)); d.append(contentsOf: Array("WAVEfmt ".utf8))
        u32(16); u16(1); u16(1); u32(UInt32(sr)); u32(UInt32(sr) * 2); u16(2); u16(16)
        d.append(contentsOf: Array("data".utf8)); u32(UInt32(n * 2))
        pcm.withUnsafeBytes { d.append(contentsOf: $0) }
        return d
    }

    /// A small two-colour cover so the cleanup list has art to show.
    static func cover(seed: String) -> Data? {
        var h: UInt64 = 1469598103934665603
        for b in seed.utf8 { h = (h ^ UInt64(b)) &* 1099511628211 }
        let hue = CGFloat(h % 360) / 360
        guard let ctx = CGContext(data: nil, width: 160, height: 160, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let a = NSColor(hue: hue, saturation: 0.65, brightness: 0.55, alpha: 1).cgColor
        let b = NSColor(hue: (hue + 0.12).truncatingRemainder(dividingBy: 1), saturation: 0.5, brightness: 0.95, alpha: 1).cgColor
        ctx.setFillColor(a); ctx.fill(CGRect(x: 0, y: 0, width: 160, height: 160))
        ctx.setFillColor(b); ctx.fillEllipse(in: CGRect(x: 30 + CGFloat(h % 40), y: 30 + CGFloat((h >> 8) % 40), width: 80, height: 80))
        guard let img = ctx.makeImage() else { return nil }
        return NSBitmapImageRep(cgImage: img).representation(using: .png, properties: [:])
    }

    // MARK: stores

    func find(trackID: String) async throws -> DLFindResult {
        guard let t = lock.withLock({ tracks.first { $0.id == trackID } }) else { throw DLError.message("not_available: unknown track") }
        return try await find(t)
    }
    func find(artist: String, title: String, durationMs: Int64?) async throws -> DLFindResult {
        try await find(Track(id: "query", service: "soundcloud", title: title, artist: artist, secs: Int((durationMs ?? 372_000) / 1000), availability: [:], collections: []))
    }
    private func find(_ t: Track) async throws -> DLFindResult {
        try? await Task.sleep(for: .milliseconds(120))
        func m(_ service: String, _ n: Int, title: String, mix: String?, secs: Int, price: Double, cur: String, score: Double, reasons: [String]) -> DLStoreMatch {
            let o: [String: Any] = ["service": service, "kind": "track", "remote_id": "\(n)", "title": title, "artist": t.artist, "mix_name": mix ?? NSNull(),
                                    "label": t.label ?? "Lantern Recordings", "duration_ms": secs * 1000, "url": "https://\(service).example/track/\(n)", "price": price, "currency": cur,
                                    "score": score, "reasons": reasons, "cart_ref": ["id": n]]
            return DLStoreMatch(service: service, remoteId: "\(n)", title: title, artist: t.artist, mixName: mix, album: nil, label: t.label ?? "Lantern Recordings",
                                durationMs: Int64(secs) * 1000, url: "https://\(service).example/track/\(n)", price: price, currency: cur, score: score, reasons: reasons,
                                raw: (try? JSONSerialization.data(withJSONObject: o)) ?? Data())
        }
        let matches = [
            m("bandcamp", 7101, title: t.title, mix: t.mix, secs: t.secs + 2, price: 1.5, cur: "EUR", score: 0.96, reasons: ["same artist", "title matches", "2 s longer"]),
            m("bandcamp", 7102, title: t.title, mix: "Instrumental", secs: t.secs, price: 1.5, cur: "EUR", score: 0.62, reasons: ["same artist", "different mix", "same length"]),
            m("bandcamp", 7103, title: t.title, mix: "Radio Edit", secs: max(150, t.secs - 140), price: 1.0, cur: "EUR", score: 0.58, reasons: ["same artist", "different mix", "2:20 shorter"]),
        ]
        return DLFindResult(matches: matches, links: [DLSearchLink(service: "bandcamp", url: "https://bandcamp.example/search?q=x"), DLSearchLink(service: "beatport", url: "https://beatport.example/search?q=x")], errors: [])
    }

    func saveForPurchase(_ match: DLStoreMatch) async throws -> DLCartOutcome {
        try? await Task.sleep(for: .milliseconds(150))
        let n = lock.withLock { () -> Int in
            if !cart.contains(match.id) { cart.append(match.id) }
            return cart.count
        }
        // Like the real service layer: Bandcamp saves to the account's wishlist (its cart lives in a browser cookie).
        return DLCartOutcome(result: "wishlisted", cartUrl: nil, url: "https://bandcamp.example/nightbus/wishlist", reason: nil, cartCount: n)
    }
}
