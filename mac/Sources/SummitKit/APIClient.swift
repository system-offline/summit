import Foundation

/// The stores' data access, addressed by the API paths the phone also speaks (`/api/library`, `/art/{id}` …).
/// In the app every path is answered in-process by the installed `LocalRoutes` (Summit's own database and services,
/// SummitCoreKit); there is no server to fall back to. Only tests that pass a `URLSessionConfiguration` (a mock
/// URLProtocol) reach the network layer.
/// All methods are `nonisolated async`: requests and JSON decoding run off the main actor.
/// Errors are always `SummitError` (plain-language `message`).
public final class APIClient: Sendable {
    public let base: URL
    let session: URLSession
    private let localBox = LocalBox()

    /// Only tests (a mock URLProtocol) may use the network layer; the app never does.
    let allowsNetwork: Bool

    /// The in-process data source (Summit's own database and services) that answers every path. See `LocalRoutes`.
    public var local: (any LocalRoutes)? { localBox.value }
    public func install(local: (any LocalRoutes)?) { localBox.value = local }

    /// A placeholder origin for path URLs: nothing listens there and nothing is sent to it.
    public static let inProcessBase = URL(string: "http://summit.invalid/")!

    /// `configuration`: tests pass one with a mock URLProtocol (that turns the network layer on).
    public init(base: URL = APIClient.inProcessBase, configuration: URLSessionConfiguration? = nil) {
        self.base = base
        allowsNetwork = configuration != nil
        let cfg = configuration ?? URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 30
        cfg.httpMaximumConnectionsPerHost = 8
        cfg.requestCachePolicy = .reloadIgnoringLocalCacheData
        cfg.urlCache = nil
        session = URLSession(configuration: cfg)
    }

    /// "host:port", for messages.
    public var hostLabel: String { "\(base.host ?? "?")\(base.port.map { ":\($0)" } ?? "")" }

    /// Absolute URL for a path like "/art/abc?s=256".
    public func url(_ path: String, query: [String: String] = [:]) -> URL {
        let p = path.hasPrefix("/") ? String(path.dropFirst()) : path
        var c = URLComponents(url: base.appendingPathComponent(""), resolvingAgainstBaseURL: false)!
        let parts = p.split(separator: "?", maxSplits: 1)
        c.path = (c.path.hasSuffix("/") ? c.path : c.path + "/") + (parts.first.map(String.init) ?? "")
        var items = parts.count > 1 ? URLComponents(string: "?" + parts[1])?.queryItems ?? [] : []
        items += query.sorted { $0.key < $1.key }.map { URLQueryItem(name: $0.key, value: $0.value) }
        c.queryItems = items.isEmpty ? nil : items
        return c.url!
    }

    // MARK: generic requests

    public func get<T: Decodable & Sendable>(_ path: String, query: [String: String] = [:], as: T.Type = T.self,
                                              timeout: TimeInterval? = nil) async throws -> T {
        try await request("GET", path, query: query, body: Optional<JSONValue>.none, timeout: timeout)
    }

    public func post<T: Decodable & Sendable>(_ path: String, _ body: JSONValue? = nil, as: T.Type = T.self,
                                               timeout: TimeInterval? = nil) async throws -> T {
        try await request("POST", path, body: body, timeout: timeout)
    }

    public func put<T: Decodable & Sendable>(_ path: String, _ body: JSONValue? = nil, as: T.Type = T.self) async throws -> T {
        try await request("PUT", path, body: body)
    }

    public func delete<T: Decodable & Sendable>(_ path: String, _ body: JSONValue? = nil, as: T.Type = T.self) async throws -> T {
        try await request("DELETE", path, body: body)
    }

    /// Raw bytes (art, files). Throws `.http(404)` when missing.
    public func data(_ path: String, query: [String: String] = [:], timeout: TimeInterval? = nil) async throws -> Data {
        let (data, _) = try await raw("GET", url(path, query: query), body: nil, timeout: timeout)
        return data
    }

    /// Low-level: send, check status, return bytes + response.
    public func raw(_ method: String, _ url: URL, body: Data?, timeout: TimeInterval? = nil) async throws -> (Data, HTTPURLResponse) {
        if let local, let (path, query) = localPath(url) {
            if let data = try await local.respond(method, path, query: query, body: body) {
                return (data, HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
            }
            if !allowsNetwork { throw SummitError.notAvailable(path) }
        }
        guard allowsNetwork else {
            throw SummitError.other("Summit's library database isn't open yet, so nothing can be shown. See Settings › Library database.")
        }
        return try await network(method, url, body: body, timeout: timeout)
    }

    /// "/api/x" and its query items when `url` is below `base`.
    func localPath(_ url: URL) -> (String, [String: String])? {
        guard url.host == base.host, url.port == base.port else { return nil }
        let basePath = base.path.hasSuffix("/") ? String(base.path.dropLast()) : base.path
        guard url.path.hasPrefix(basePath) else { return nil }
        var path = String(url.path.dropFirst(basePath.count))
        if !path.hasPrefix("/") { path = "/" + path }
        var q: [String: String] = [:]
        for i in URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? [] { q[i.name] = i.value ?? "" }
        return (path, q)
    }

    func network(_ method: String, _ url: URL, body: Data?, timeout: TimeInterval? = nil) async throws -> (Data, HTTPURLResponse) {
        var req = URLRequest(url: url)
        req.httpMethod = method
        if let timeout { req.timeoutInterval = timeout }
        if let body {
            req.httpBody = body
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        do {
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse else { throw SummitError.other("No HTTP response") }
            if http.statusCode == 409 { throw SummitError.conflict }
            guard (200..<300).contains(http.statusCode) else {
                throw SummitError.http(status: http.statusCode, detail: Self.detail(data))
            }
            return (data, http)
        } catch {
            throw SummitError.from(error, server: hostLabel)
        }
    }

    public func request<T: Decodable & Sendable, B: Encodable & Sendable>(
        _ method: String, _ path: String, query: [String: String] = [:], body: B?, timeout: TimeInterval? = nil
    ) async throws -> T {
        let bodyData = try body.map { try JSONEncoder().encode($0) }
        let (data, _) = try await raw(method, url(path, query: query), body: bodyData, timeout: timeout)
        if T.self == Empty.self { return Empty() as! T }
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch let e as DecodingError {
            throw SummitError.decoding(what: path.split(separator: "?").first.map(String.init) ?? path, detail: SummitError.describe(e))
        }
    }

    static func detail(_ data: Data) -> String? {
        guard let v = try? JSONDecoder().decode(JSONValue.self, from: data) else {
            let s = String(data: data.prefix(300), encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines)
            guard let s, !s.isEmpty, !s.hasPrefix("<") else { return nil }  // HTML error pages: not useful
            return s
        }
        if let s = v["detail"]?.string { return s }
        if let a = v["detail"]?.array { return a.compactMap { $0["msg"]?.string }.joined(separator: "; ") }
        return nil
    }
}

/// An in-process data source for API paths (the Mac app's own database and services). `respond` returns the JSON /
/// bytes for that path, or nil when the path isn't one Summit serves (the caller gets `SummitError.notAvailable`).
/// Errors are `SummitError` (`.conflict` for a stale playlist edit).
public protocol LocalRoutes: Sendable {
    func respond(_ method: String, _ path: String, query: [String: String], body: Data?) async throws -> Data?
}

final class LocalBox: @unchecked Sendable {
    private let lock = NSLock()
    private var v: (any LocalRoutes)?
    var value: (any LocalRoutes)? {
        get { lock.withLock { v } }
        set { lock.withLock { v = newValue } }
    }
}
