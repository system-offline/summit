import CPerformEngine
import Foundation

// [sources] The app's HTTP stack for perform/sources (`sc_sources_set_transport`, perform/ffi/src/sources.rs).
// Requests to SoundCloud and Bandcamp leave through URLSession, the system's own network stack, instead of the
// Rust crate's built-in client. The session is ephemeral: no cookie jar, no cache, nothing on disk. Cookies and
// tokens arrive as headers on each request (from the Keychain, in Rust) and are never stored or logged here.

/// Installs the transport once per process. Called when the core opens.
public enum SourcesTransport {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var installed = false

    public static func install() {
        lock.lock(); defer { lock.unlock() }
        guard !installed else { return }
        installed = true
        sc_sources_set_transport({ _, request in
            guard let request else { return nil }
            let reply = SourcesTransfer.run(Data(bytes: request, count: strlen(request)))
            return reply.withUnsafeBytes { raw -> UnsafeMutablePointer<CChar>? in
                // malloc'd, NUL-terminated: the Rust side frees it.
                guard let p = malloc(raw.count + 1)?.assumingMemoryBound(to: CChar.self) else { return nil }
                if let base = raw.baseAddress { memcpy(p, base, raw.count) }
                p[raw.count] = 0
                return p
            }
        }, nil)
    }
}

/// One request: blocks the calling (Rust worker) thread until the response is in, or the file is written.
final class SourcesTransfer: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private static let session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.httpCookieStorage = nil
        c.httpShouldSetCookies = false
        c.httpCookieAcceptPolicy = .never
        c.urlCache = nil
        c.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        c.timeoutIntervalForRequest = 60
        c.waitsForConnectivity = false
        return URLSession(configuration: c)
    }()

    private let id: UInt64
    private let saveTo: String?
    private let done = DispatchSemaphore(value: 0)
    private var status = 0
    private var headers: [[String]] = []
    private var body = Data()
    private var file: FileHandle?
    private var written: Int64 = 0
    private var error: String?

    private init(id: UInt64, saveTo: String?) { self.id = id; self.saveTo = saveTo }

    static func run(_ requestJSON: Data) -> Data {
        func fail(_ words: String) -> Data { (try? JSONSerialization.data(withJSONObject: ["error": words])) ?? Data("{\"error\":\"failed\"}".utf8) }
        guard let o = try? JSONSerialization.jsonObject(with: requestJSON) as? [String: Any],
              let urlText = o["url"] as? String, let url = URL(string: urlText), url.scheme == "https" else { return fail("bad request") }
        var req = URLRequest(url: url)
        req.httpMethod = o["method"] as? String ?? "GET"
        req.httpShouldHandleCookies = false
        for h in o["headers"] as? [[String]] ?? [] where h.count == 2 { req.setValue(h[1], forHTTPHeaderField: h[0]) }
        if let b = o["body"] as? String, !b.isEmpty { req.httpBody = Data(b.utf8) }
        let t = SourcesTransfer(id: (o["id"] as? NSNumber)?.uint64Value ?? 0, saveTo: o["save_to"] as? String)
        let task = session.dataTask(with: req)
        task.delegate = t
        task.resume()
        t.done.wait()
        t.file = nil
        if let e = t.error { return fail(e) }
        var out: [String: Any] = ["status": t.status, "headers": t.headers]
        if t.saveTo != nil { out["bytes"] = t.written } else { out["body"] = String(decoding: t.body, as: UTF8.self) }
        return (try? JSONSerialization.data(withJSONObject: out)) ?? fail("unreadable answer")
    }

    // Redirects are the Rust side's to follow (it decides which headers may go along).
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse, completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        if let h = response as? HTTPURLResponse {
            status = h.statusCode
            headers = h.allHeaderFields.compactMap { k, v in
                guard let k = k as? String else { return nil }
                return [k, "\(v)"]
            }
            if let path = saveTo {
                let type = (h.value(forHTTPHeaderField: "Content-Type") ?? "").lowercased()
                // 200 replaces the file, 206 appends; a web page (or anything else) is never written.
                if (status == 200 || status == 206), !type.hasPrefix("text/html") {
                    let fm = FileManager.default
                    if status == 200 || !fm.fileExists(atPath: path) { fm.createFile(atPath: path, contents: nil) }
                    file = FileHandle(forWritingAtPath: path)
                    if status == 206 { _ = try? file?.seekToEnd() }
                    if file == nil { error = "could not write the download"; completionHandler(.cancel); return }
                } else {
                    completionHandler(.cancel)
                    return
                }
            }
        }
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        if let file {
            if sc_sources_cancelled(id) { dataTask.cancel(); return }
            do {
                try file.write(contentsOf: data)
                written += Int64(data.count)
            } catch {
                self.error = "could not write the download (disk full?)"
                dataTask.cancel()
            }
        } else if saveTo == nil, body.count < 32 << 20 {
            body.append(data)
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError err: Error?) {
        try? file?.synchronize()
        try? file?.close()
        if let e = err as? URLError, e.code != .cancelled, error == nil {
            // Words only: a URLError's description can carry the URL.
            switch e.code {
            case .timedOut: error = "timed out"
            case .notConnectedToInternet, .networkConnectionLost: error = "connection lost"
            case .cannotFindHost, .dnsLookupFailed: error = "host not found"
            case .secureConnectionFailed, .serverCertificateUntrusted, .serverCertificateHasBadDate: error = "secure connection failed"
            default: error = "request failed"
            }
        }
        done.signal()
    }
}
