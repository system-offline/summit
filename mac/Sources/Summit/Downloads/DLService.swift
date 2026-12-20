// [downloads] The service layer as the page sees it: accounts, the lists to follow, the download queue with its
// "needs you" state and watched inbox, store search and cart. `DLSourcesBridge` is the real one (perform/sources
// through `sc_call "sources.*"`); `DLMockService` (DLMockService.swift) is a pretend world for snapshots, tests and
// trying the page without accounts.
import Foundation
import PerformEngine

protocol DLService: AnyObject, Sendable {
    /// "mock" shows a banner on the page so nobody mistakes pretend lists for their accounts.
    var isMock: Bool { get }
    func accounts(verify: Bool) async throws -> [DLAccount]
    /// What to do to connect: SoundCloud → the authorize URL for the browser; Bandcamp → its login page for a web view.
    func authBegin(service: String) async throws -> DLAuthStep
    func authConfigure(service: String, clientID: String, clientSecret: String) async throws
    func authComplete(service: String, callbackURL: String) async throws
    func authSetCookies(service: String, cookies: [[String: Any]]) async throws
    func signOut(service: String) async throws

    func collections(fetch: Bool) async throws -> [DLCollection]
    func select(collection: String, selected: Bool) async throws
    /// Read the followed lists from the services (waits). Errors per list come back in the dictionary.
    func refresh(collections: [String]) async throws -> [String: String]
    /// A list's tracks as raw JSON (`[RemoteTrack]`): handed to the core's `downloads.ingest` as is.
    func tracks(collection: String) async throws -> Data

    func download(ids: [String]) async throws
    func jobs() async throws -> [DLJob]
    func cancel(ids: [String]) async throws
    func retry(ids: [String]) async throws
    func opened(id: String) async throws
    func markImported(ids: [String]) async throws
    func remove(ids: [String], deleteFiles: Bool) async throws
    func scanInbox() async throws -> Int
    func folders() async throws -> DLFolders
    func setFolders(staging: String?, inbox: String?, alsoWatch: [String]?) async throws -> DLFolders

    func find(trackID: String) async throws -> DLFindResult
    /// The same for a track the service layer has not listed (a pasted link): by name.
    func find(artist: String, title: String, durationMs: Int64?) async throws -> DLFindResult
    func saveForPurchase(_ match: DLStoreMatch) async throws -> DLCartOutcome
}

struct DLAuthStep: Sendable, Hashable {
    /// SoundCloud: open this in the browser.
    var authorizeURL: String?
    var callbackScheme: String?
    var redirectURI: String?
    /// Bandcamp: show this page in a web view until `doneCookie` appears for `cookieDomain`.
    var loginURL: String?
    var cookieDomain: String?
    var doneCookie: String?
}

/// perform/sources through the core handle.
final class DLSourcesBridge: DLService, @unchecked Sendable {
    let core: SummitCore
    let isMock: Bool
    init(core: SummitCore) {
        self.core = core
        isMock = ProcessInfo.processInfo.environment["SUMMIT_SOURCES_MOCK"] == "1"
    }

    /// Whether this build's engine answers `sources.*` at all.
    static func available(_ core: SummitCore) -> Bool {
        guard let d = try? core.callRaw("sources.methods", "{}") else { return false }
        return d.starts(with: Data("{\"ok\"".utf8))
    }

    private func raw(_ m: String, _ p: [String: Any] = [:]) async throws -> Data { try await core.dlRaw(m, p) }
    private func get<T: Decodable & Sendable>(_ m: String, _ p: [String: Any] = [:]) async throws -> T { try await core.dl(m, p) }

    func accounts(verify: Bool) async throws -> [DLAccount] { try await get("sources.accounts", ["verify": verify]) }

    func authBegin(service: String) async throws -> DLAuthStep {
        struct R: Decodable, Sendable { var authorizeUrl: String?; var callbackScheme: String?; var redirectUri: String?; var loginUrl: String?; var cookieDomain: String?; var doneCookie: String? }
        let r: R = try await get("sources.auth.begin", ["service": service])
        return DLAuthStep(authorizeURL: r.authorizeUrl, callbackScheme: r.callbackScheme, redirectURI: r.redirectUri, loginURL: r.loginUrl, cookieDomain: r.cookieDomain, doneCookie: r.doneCookie)
    }
    func authConfigure(service: String, clientID: String, clientSecret: String) async throws {
        _ = try await raw("sources.auth.configure", ["service": service, "client_id": clientID, "client_secret": clientSecret])
    }
    func authComplete(service: String, callbackURL: String) async throws {
        _ = try await raw("sources.auth.complete", ["service": service, "callback_url": callbackURL])
    }
    func authSetCookies(service: String, cookies: [[String: Any]]) async throws {
        _ = try await raw("sources.auth.set_cookies", ["service": service, "cookies": cookies])
    }
    func signOut(service: String) async throws { _ = try await raw("sources.auth.sign_out", ["service": service]) }

    func collections(fetch: Bool) async throws -> [DLCollection] { try await get("sources.collections", ["fetch": fetch]) }
    func select(collection: String, selected: Bool) async throws { _ = try await raw("sources.collections.select", ["id": collection, "selected": selected]) }

    func refresh(collections: [String]) async throws -> [String: String] {
        let d = try await raw("sources.refresh", ["collections": collections, "wait": true])
        // RefreshStatus: {errors: [{collection, message}]}; read loosely so a field rename doesn't break the page.
        var out: [String: String] = [:]
        if let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any], let errs = o["errors"] as? [[String: Any]] {
            for e in errs {
                let id = e["collection"] as? String ?? e["collection_id"] as? String ?? e["id"] as? String ?? ""
                out[id] = e["message"] as? String ?? e["error"] as? String ?? "couldn't read this list"
            }
        }
        return out
    }
    func tracks(collection: String) async throws -> Data { try await raw("sources.tracks", ["collection": collection, "include_hidden": true]) }

    func download(ids: [String]) async throws { _ = try await raw("sources.download", ["ids": ids]) }
    func jobs() async throws -> [DLJob] { try await get("sources.jobs") }
    func cancel(ids: [String]) async throws { _ = try await raw("sources.jobs.cancel", ["ids": ids]) }
    func retry(ids: [String]) async throws { _ = try await raw("sources.jobs.retry", ["ids": ids]) }
    func opened(id: String) async throws { _ = try await raw("sources.jobs.opened", ["id": id]) }
    func markImported(ids: [String]) async throws { _ = try await raw("sources.jobs.mark_imported", ["ids": ids]) }
    func remove(ids: [String], deleteFiles: Bool) async throws { _ = try await raw("sources.jobs.remove", ["ids": ids, "delete_files": deleteFiles]) }
    func scanInbox() async throws -> Int {
        struct R: Decodable, Sendable { var claimed: Int }
        return (try await get("sources.inbox.scan") as R).claimed
    }
    func folders() async throws -> DLFolders { try await get("sources.folders") }
    func setFolders(staging: String?, inbox: String?, alsoWatch: [String]?) async throws -> DLFolders {
        var p: [String: Any] = [:]
        if let staging { p["staging"] = staging }
        if let inbox { p["inbox"] = inbox }
        if let alsoWatch { p["also_watch"] = alsoWatch }
        return try await get("sources.folders.set", p)
    }

    func find(trackID: String) async throws -> DLFindResult {
        try DLStoreMatch.parseFind(try await raw("sources.find", ["track_id": trackID]))
    }
    func find(artist: String, title: String, durationMs: Int64?) async throws -> DLFindResult {
        var q: [String: Any] = ["artist": artist, "title": title]
        if let durationMs, durationMs > 0 { q["duration_ms"] = durationMs }
        return try DLStoreMatch.parseFind(try await raw("sources.find", ["query": q]))
    }
    func saveForPurchase(_ match: DLStoreMatch) async throws -> DLCartOutcome {
        let m = (try? JSONSerialization.jsonObject(with: match.raw)) ?? [:]
        return try await get("sources.save_for_purchase", ["match": m])
    }
}

extension DLStoreMatch {
    /// `sources.find`'s reply: {matches: [StoreMatch], links: [{service, url}], errors}.
    static func parseFind(_ d: Data) throws -> DLFindResult {
        guard let o = try JSONSerialization.jsonObject(with: d) as? [String: Any] else { throw DLError.message("find: empty reply") }
        let matches: [DLStoreMatch] = (o["matches"] as? [[String: Any]] ?? []).compactMap { m in
            guard let service = m["service"] as? String, let url = m["url"] as? String else { return nil }
            return DLStoreMatch(service: service, remoteId: m["remote_id"] as? String ?? url, title: m["title"] as? String ?? "", artist: m["artist"] as? String ?? "",
                                mixName: m["mix_name"] as? String, album: m["album"] as? String, label: m["label"] as? String,
                                durationMs: (m["duration_ms"] as? NSNumber)?.int64Value, url: url, price: (m["price"] as? NSNumber)?.doubleValue,
                                currency: m["currency"] as? String, score: (m["score"] as? NSNumber)?.doubleValue ?? 0, reasons: m["reasons"] as? [String] ?? [],
                                raw: (try? JSONSerialization.data(withJSONObject: m)) ?? Data())
        }
        let links = (o["links"] as? [[String: Any]] ?? []).compactMap { l -> DLSearchLink? in
            guard let s = l["service"] as? String, let u = l["url"] as? String else { return nil }
            return DLSearchLink(service: s, url: u)
        }
        let errors = (o["errors"] as? [Any] ?? []).map { e in (e as? String) ?? ((e as? [String: Any])?["message"] as? String) ?? "\(e)" }
        return DLFindResult(matches: matches.sorted { $0.score > $1.score }, links: links, errors: errors)
    }
}
