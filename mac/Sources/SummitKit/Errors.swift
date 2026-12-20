import Foundation

/// Every API failure, as a sentence a person can act on (`message`) plus the next step where there is one.
public enum SummitError: LocalizedError, Sendable, Equatable {
    /// The service isn't answering at this address.
    case unreachable(server: String)
    /// The service answered with an error; `detail` is its own explanation (FastAPI's `detail`).
    case http(status: Int, detail: String?)
    /// The reply wasn't what this app version understands.
    case decoding(what: String, detail: String)
    /// A playlist changed elsewhere since you loaded it (409); reload and re-apply.
    case conflict
    case timedOut
    case cancelled
    case other(String)
    /// A path Summit doesn't serve any more (it was the retired Python helper's).
    case notAvailable(String)
    /// [fixlib] Summit's library database isn't open yet (nothing in-process answers): try again in a moment.
    case notReady

    public var errorDescription: String? { message }

    public var message: String {
        switch self {
        case .unreachable(let s):
            // The in-process placeholder host is never a place a person can do anything about.
            if s.hasPrefix("summit.invalid") { return SummitError.notReady.message }
            return "Can't reach \(s)."
        case .http(let status, let detail):
            let d = detail.map { $0.hasSuffix(".") ? $0 : $0 + "." }
            switch status {
            case 404: return d ?? "That item no longer exists. Reload the library (⌘R)."
            case 403: return d ?? "This change was refused."
            case 500...: return "Summit hit an error\(d.map { ": " + $0 } ?? ".")"
            default: return d ?? "Error \(status)."
            }
        case .decoding(let what, let detail):
            return "The reply for \(what) wasn't understood (\(detail))."
        case .conflict: return "This playlist changed on another device. It has been reloaded; make the change again."
        case .timedOut: return "That took too long. Summit may be busy analyzing; try again in a moment."
        case .cancelled: return "Cancelled."
        case .other(let s): return s
        case .notAvailable(let p): return "This isn't part of Summit any more (\(p) belonged to the retired Python helper)."
        case .notReady: return "Summit's library database isn't open yet. Try again in a moment (Settings › Library database shows its state)."
        }
    }

    static func from(_ error: Error, server: String) -> SummitError {
        if let e = error as? SummitError { return e }
        if error is CancellationError { return .cancelled }
        if let u = error as? URLError {
            switch u.code {
            case .cancelled: return .cancelled
            case .timedOut: return .timedOut
            case .cannotConnectToHost, .cannotFindHost, .networkConnectionLost, .notConnectedToInternet, .dnsLookupFailed:
                return .unreachable(server: server)
            default: return .other("Network error: \(u.localizedDescription)")
            }
        }
        if let d = error as? DecodingError { return .decoding(what: "a request", detail: describe(d)) }
        return .other(error.localizedDescription)
    }

    static func describe(_ e: DecodingError) -> String {
        func path(_ c: DecodingError.Context) -> String { c.codingPath.map { $0.intValue.map(String.init) ?? $0.stringValue }.joined(separator: ".") }
        switch e {
        case .keyNotFound(let k, let c): return "missing \(path(c)).\(k.stringValue)"
        case .typeMismatch(_, let c), .valueNotFound(_, let c), .dataCorrupted(let c): return "bad value at \(path(c))"
        @unknown default: return "\(e)"
        }
    }
}

public extension Error {
    /// A plain-language message for any error (SummitError or otherwise).
    var summitMessage: String { (self as? SummitError)?.message ?? localizedDescription }
}
