import CPerformEngine
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// XDJ-AZ controller (perform/engine/src/xdjaz*.rs). The engine finds the unit by itself (SOURCE ›
// SOFTWARE CONTROL), maps its controls, drives its LEDs and screens, and routes each deck to its
// own AZ channel pair while it is live. The app supplies what the engine can't know (title,
// artist, artwork, key) and handles LOAD / browse requests.

/// A request from the controller that the app carries out (the engine has no browser).
public enum ControllerEvent: Equatable, Sendable {
    case load(deck: Int)
    case nextTrack(deck: Int)
    case instantDouble(deck: Int, from: Int)
    case browse(delta: Int)
    case browsePress
    case back
    /// SHIFT + browse: zoom the waveforms (steps, + = closer).
    case zoom(delta: Int)
    /// The unit's pads of a deck are in this mode now.
    case padMode(deck: Int, mode: String)
    /// A fader or knob of the controller waits (where it stands, 0...1) or has taken over (nil).
    case pickup(control: String, deck: Int, hardware: Double?)
}

/// One message from the controller and what it did ("controller check" view).
public struct ControllerLogEntry: Decodable, Equatable, Sendable {
    public let bytes: String
    /// The command JSON it produced, or nil.
    public let command: String?
    public let note: String?

    enum CodingKeys: String, CodingKey { case bytes, command, note }
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        bytes = try c.decode(String.self, forKey: .bytes)
        note = try c.decodeIfPresent(String.self, forKey: .note)
        if let v = try? c.decodeIfPresent(AnyJSON.self, forKey: .command) {
            command = v.text
        } else {
            command = nil
        }
    }
}

/// XDJ-AZ status: connection, session, audio routing, and the controller-check log.
public struct XdjAzState: Decodable, Equatable, Sendable {
    public let enabled: Bool
    public let connected: Bool
    /// The unit answers the session (its screens show Summit's decks).
    public let live: Bool
    public let sessions: Int
    public let error: String?
    /// Audio goes to the AZ's channels (external-mixer mode).
    public let audio: Bool
    public let shift: [Bool]
    public let vinyl: [Bool]
    public let padMode: [String]
    /// Deck-state packets per second (target 125, as rekordbox) and their p99 timing deviation (ms).
    public let stateHz: Double?
    public let stateJitterMs: Double?
    public let recent: [ControllerLogEntry]

    enum CodingKeys: String, CodingKey {
        case enabled, connected, live, sessions, error, audio, shift, vinyl, recent
        case padMode = "pad_mode"
        case stateHz = "state_hz"
        case stateJitterMs = "state_jitter_ms"
    }
}

extension Engine {
    /// Key code for the engine: tonic semitone (C = 0) + 12 if minor; -1 if unknown. Accepts
    /// Camelot ("8A") or names ("Am", "A minor", "F#", "Bbm").
    public static func keyCode(_ key: String?) -> Int {
        guard let raw = key?.trimmingCharacters(in: .whitespaces), !raw.isEmpty else { return -1 }
        let k = raw.uppercased()
        // Camelot: number 1–12 + A (minor) / B (major)
        if let last = k.last, last == "A" || last == "B", let n = Int(k.dropLast()), (1...12).contains(n) {
            let minor: [Int: Int] = [1: 8, 2: 3, 3: 10, 4: 5, 5: 0, 6: 7, 7: 2, 8: 9, 9: 4, 10: 11, 11: 6, 12: 1]
            let major: [Int: Int] = [1: 11, 2: 6, 3: 1, 4: 8, 5: 3, 6: 10, 7: 5, 8: 0, 9: 7, 10: 2, 11: 9, 12: 4]
            return last == "A" ? minor[n]! + 12 : major[n]!
        }
        let names: [String: Int] = ["C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11]
        guard let first = k.first, let base = names[String(first)] else { return -1 }
        var rest = Substring(raw.dropFirst())
        var t = base
        if rest.hasPrefix("#") || rest.hasPrefix("♯") { t += 1; rest = rest.dropFirst() }
        else if rest.hasPrefix("b") || rest.hasPrefix("♭") { t -= 1; rest = rest.dropFirst() }
        let r = rest.trimmingCharacters(in: .whitespaces).lowercased()
        let isMinor = r.hasPrefix("m") && !r.hasPrefix("maj")
        return ((t % 12) + 12) % 12 + (isMinor ? 12 : 0)
    }

    /// Title, artist, album, key and artwork of the track just loaded on `deck`, for the XDJ-AZ
    /// screens and key sync. `artwork` is any image file's data; it's re-encoded as the 240×240
    /// baseline JPEG the jog screens show. Call after `load`/`startLoad`.
    public func setTrackInfo(deck: Int, title: String, artist: String, album: String = "",
                             key: String?, artwork: Data?, preencoded: Bool = false) {
        let jpeg = preencoded ? (artwork ?? Data()) : (artwork.flatMap { Engine.jogArtwork($0) } ?? Data())
        let code = Int32(Engine.keyCode(key))
        jpeg.withUnsafeBytes { b in
            _ = pe_set_track_info(h, Int32(deck), title, artist, album, code,
                                  b.bindMemory(to: UInt8.self).baseAddress, b.count)
        }
    }

    /// 240×240 baseline JPEG (centre crop), what the AZ's jog screens draw.
    public static func jogArtwork(_ data: Data, side: Int = 240) -> Data? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let img = CGImageSourceCreateImageAtIndex(src, 0, nil),
              let ctx = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        let w = CGFloat(img.width), hgt = CGFloat(img.height), s = CGFloat(side)
        let scale = max(s / w, s / hgt)
        ctx.interpolationQuality = .high
        ctx.draw(img, in: CGRect(x: (s - w * scale) / 2, y: (s - hgt * scale) / 2, width: w * scale, height: hgt * scale))
        guard let out = ctx.makeImage() else { return nil }
        let buf = NSMutableData()
        guard let dst = CGImageDestinationCreateWithData(buf, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dst, out, [kCGImageDestinationLossyCompressionQuality: 0.85,
                                              kCGImagePropertyJFIFIsProgressive: false] as CFDictionary)
        guard CGImageDestinationFinalize(dst) else { return nil }
        return buf as Data
    }

    /// Controller requests since the last call (LOAD, browse, next track, instant double).
    /// Poll with the display frame and act on them.
    public func takeControllerEvents() -> [ControllerEvent] {
        guard pe_controller_events_pending(h) else { return [] }   // [zerocopy] nothing to drain: no call, no string
        guard let p = pe_controller_events_json(h) else { return [] }
        defer { pe_string_free(p) }
        // [zerocopy] the common case (nothing happened) decodes nothing
        if p[0] == 0x5B, p[1] == 0x5D, p[2] == 0 { return [] }
        jsonDecodes &+= 1; JSONGate.countUngated(#function)
        guard let arr = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [[String: Any]]
        else { return [] }
        return arr.compactMap { e in
            let deck = e["deck"] as? Int ?? 0
            switch e["type"] as? String {
            case "load": return .load(deck: deck)
            case "next_track": return .nextTrack(deck: deck)
            case "instant_double": return .instantDouble(deck: deck, from: e["from"] as? Int ?? (deck ^ 1))
            case "browse": return .browse(delta: e["delta"] as? Int ?? 0)
            case "browse_press": return .browsePress
            case "back": return .back
            case "zoom": return .zoom(delta: e["delta"] as? Int ?? 0)
            case "pad_mode": return .padMode(deck: deck, mode: e["mode"] as? String ?? "")
            case "pickup": return .pickup(control: e["control"] as? String ?? "", deck: deck, hardware: e["hardware"] as? Double)
            default: return nil
            }
        }
    }
}

public struct XdjAzBrowserRow: Encodable, Equatable, Sendable {
    public let text: String
    public let bpm: Float?
    /// Engine key code (0..11 major, 12..23 minor, -1 unknown).
    public let key: Int
    public let selected: Bool
    public let folder: Bool

    public init(text: String, bpm: Float? = nil, key: Int = -1, selected: Bool = false, folder: Bool = false) {
        self.text = text
        self.bpm = bpm
        self.key = key
        self.selected = selected
        self.folder = folder
    }
}

public struct XdjAzBrowserDetail: Encodable, Equatable, Sendable {
    public let title: String
    public let artist: String
    public let album: String
    public let genre: String
    public let durationS: Int
    public let bpm: Float?
    public let keyText: String
    public let rating: Int
    public let colorId: Int

    enum CodingKeys: String, CodingKey {
        case title, artist, album, genre, bpm, rating
        case durationS = "duration_s"
        case keyText = "key_text"
        case colorId = "color_id"
    }

    public init(title: String, artist: String = "", album: String = "", genre: String = "",
                durationS: Int = 0, bpm: Float? = nil, keyText: String = "", rating: Int = 0, colorId: Int = 0) {
        self.title = title
        self.artist = artist
        self.album = album
        self.genre = genre
        self.durationS = max(0, min(durationS, 65535))
        self.bpm = bpm
        self.keyText = keyText
        self.rating = max(0, min(rating, 5))
        self.colorId = max(0, min(colorId, 8))
    }
}

private struct XdjAzBrowserPayload: Encodable {
    let title: String
    let rows: [XdjAzBrowserRow]
    let detail: XdjAzBrowserDetail?
}

extension Engine {
    /// Push the active Perform browser window, selected-track metadata, and thumbnail artwork to
    /// the XDJ-AZ 10.1" display (`0x2a`, `0x3a`, `0x2b`).
    /// Pass `preencoded: true` when `artwork` was already produced by `Engine.jogArtwork(..., side: 160)`.
    public func setXdjAzBrowser(title: String, rows: [XdjAzBrowserRow], detail: XdjAzBrowserDetail?, artwork: Data?, preencoded: Bool = false) {
        let payload = XdjAzBrowserPayload(title: title, rows: rows, detail: detail)
        guard let jsonData = try? JSONEncoder().encode(payload),
              let json = String(data: jsonData, encoding: .utf8) else { return }
        var jpeg = Data()
        if let artwork {
            if preencoded, artwork.count <= Int(UInt16.max) {
                jpeg = artwork
            } else if let j160 = Engine.jogArtwork(artwork, side: 160), j160.count <= Int(UInt16.max) {
                jpeg = j160
            } else if let j120 = Engine.jogArtwork(artwork, side: 120), j120.count <= Int(UInt16.max) {
                jpeg = j120
            }
        }
        jpeg.withUnsafeBytes { b in
            _ = pe_xdjaz_set_browser(h, json, b.bindMemory(to: UInt8.self).baseAddress, b.count)
        }
    }

    /// Tempo ranges (%) exposed by the specified control surface profile.
    public static func tempoRanges(for surface: EngineSurface) -> [Double] {
        surface.tempoRangesPct
    }

    /// Look for the XDJ-AZ and hold it (on by default), or release it. `autoAudio`: each deck
    /// plays on its own AZ channel while the unit is live (the AZ's mixer does the mixing).
    public func setXdjAz(enabled: Bool, autoAudio: Bool = true) {
        _ = pe_xdjaz_enable(h, enabled, autoAudio)
    }

    /// Hide BPM values on the XDJ-AZ hardware display (`0x21`, `DataId::BpmText`, and browser).
    public func setXdjAzPracticeMode(_ on: Bool) {
        pe_xdjaz_set_practice_mode(h, on)
    }

    public func xdjAzState(includeTelemetry: Bool = true) -> XdjAzState? {
        guard let p = pe_xdjaz_state_json_v2(h, includeTelemetry) else { return nil }
        defer { pe_string_free(p) }
        return JSONGate.decode("xdjaz", p, as: XdjAzState.self)   // [zerocopy] decode on change
    }

    public func controllerEventsPending() -> Bool {
        pe_controller_events_pending(h)
    }

    /// Output route: nil = the system default (headphone mix); otherwise external-mixer mode on
    /// the device whose name contains `device`, decks on the given 0-based channel pairs.
    public func setOutputRoute(device: String?, pairs: [Int] = [0, 2, 4, 6]) {
        let p = pairs.map(Int32.init)
        p.withUnsafeBufferPointer { b in
            _ = pe_set_output_route(h, device, device == nil ? nil : b.baseAddress, device == nil ? 0 : b.count)
        }
    }

    /// Instant double: `deck` takes `from`'s track, position, play state, tempo, cues and loop at
    /// once (no decode). Throws when `deck` is playing or `from` is empty.
    public func instantDouble(deck: Int, from: Int) throws {
        let r = pe_instant_double(h, Int32(deck), Int32(from))
        if r != PE_OK { throw EngineError.last(r) }
    }
}

/// Minimal JSON value, to show a command object as text.
private struct AnyJSON: Decodable {
    let text: String
    init(from d: Decoder) throws {
        let c = try d.singleValueContainer()
        if c.decodeNil() { text = "null"; return }
        if let o = try? c.decode([String: AnyJSON].self) {
            text = "{" + o.sorted { $0.key < $1.key }.map { "\"\($0.key)\":\($0.value.text)" }.joined(separator: ",") + "}"
        } else if let a = try? c.decode([AnyJSON].self) {
            text = "[" + a.map(\.text).joined(separator: ",") + "]"
        } else if let b = try? c.decode(Bool.self) {
            text = b ? "true" : "false"
        } else if let n = try? c.decode(Double.self) {
            text = n == n.rounded() && abs(n) < 1e15 ? String(Int(n)) : String(n)
        } else if let s = try? c.decode(String.self) {
            text = "\"\(s)\""
        } else {
            text = "?"
        }
    }
}
