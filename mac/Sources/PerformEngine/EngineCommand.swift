import CPerformEngine
import Foundation

public enum JogMode: Int32, Sendable, Codable { case scratch = 0, nudge = 1, seek = 2 }
public enum EQBand: Int32, Sendable, Codable, CaseIterable { case low = 0, mid = 1, high = 2 }
public enum HotcueAction: Int32, Sendable, Codable { case set = 0, trigger = 1, clear = 2, release = 3 }
public enum HeadphoneMode: Int32, Sendable, Codable { case blend = 0, split = 1 }
public enum CrossfaderSide: UInt8, Sendable, Codable, CaseIterable {
    case a = 0, thru = 1, b = 2
    public var jsonName: String {
        switch self { case .a: return "a"; case .thru: return "thru"; case .b: return "b" }
    }
}

/// Every engine command (the table in perform/DESIGN.md). Decks are 0 (A) and 1 (B). Knobs are
/// 0...1 with 0.5 = centre / flat unless noted. Sent as a C struct (no JSON) by `Engine.send`.
public enum EngineCommand: Sendable, Equatable {
    case play(deck: Int)
    case pause(deck: Int)
    case togglePlay(deck: Int)
    /// CDJ cue: stopped → set/return; held at the cue point → preview while down.
    case cue(deck: Int, down: Bool)
    case seek(deck: Int, seconds: Double)
    /// Jog ticks (±; 248 per revolution = 1.8 s of audio in scratch mode).
    case jog(deck: Int, delta: Double, mode: JogMode)
    case jogTouch(deck: Int, down: Bool)
    /// Pitch fader −1...1 (scaled by the range). The controller's top is −.
    case pitch(deck: Int, value: Double)
    /// 6, 10, 16 or 100 (WIDE) percent.
    case pitchRange(deck: Int, percent: Double)
    case keylock(deck: Int, on: Bool)
    case sync(deck: Int)
    case volume(deck: Int, value: Double)
    /// 0 = kill, 0.5 = flat, 1 = +6 dB.
    case eq(deck: Int, band: EQBand, value: Double)
    /// 0.5 off, below = low-pass, above = high-pass.
    case filter(deck: Int, value: Double)
    case pfl(deck: Int, on: Bool)
    /// 0 = A, 1 = B.
    case crossfader(Double)
    case masterVolume(Double)
    case headphoneVolume(Double)
    /// 0 = cue only, 1 = master only.
    case cueMix(Double)
    case headphoneMode(HeadphoneMode)
    case masterCue(Bool)
    /// `seconds` for `.set` restores a saved cue; nil = the play position.
    case hotcue(deck: Int, index: Int, action: HotcueAction, seconds: Double? = nil)
    /// Beats (1, 2, 4, 8, ...); 0 exits the loop.
    case loop(deck: Int, beats: Double)
    case eject(deck: Int)
    /// dB on top of the automatic gain, until the next track (0 = automatic).
    case trim(deck: Int, db: Double)

    var cValue: PECommand {
        func c(_ kind: Int32, _ deck: Int = 0, arg: Int32 = 0, arg2: Int32 = 0, _ value: Double = 0) -> PECommand {
            PECommand(kind: kind, deck: Int32(clamping: deck), arg: arg, arg2: arg2, value: value)
        }
        let k = { (x: Int) in Int32(x) }
        switch self {
        case .play(let d): return c(k(PE_CMD_PLAY), d)
        case .pause(let d): return c(k(PE_CMD_PAUSE), d)
        case .togglePlay(let d): return c(k(PE_CMD_TOGGLE_PLAY), d)
        case .cue(let d, let down): return c(k(PE_CMD_CUE), d, arg: down ? 1 : 0)
        case .seek(let d, let s): return c(k(PE_CMD_SEEK), d, s)
        case .jog(let d, let delta, let mode): return c(k(PE_CMD_JOG), d, arg: mode.rawValue, delta)
        case .jogTouch(let d, let down): return c(k(PE_CMD_JOG_TOUCH), d, arg: down ? 1 : 0)
        case .pitch(let d, let v): return c(k(PE_CMD_PITCH), d, v)
        case .pitchRange(let d, let p): return c(k(PE_CMD_PITCH_RANGE), d, p)
        case .keylock(let d, let on): return c(k(PE_CMD_KEYLOCK), d, arg: on ? 1 : 0)
        case .sync(let d): return c(k(PE_CMD_SYNC), d)
        case .volume(let d, let v): return c(k(PE_CMD_VOLUME), d, v)
        case .eq(let d, let band, let v): return c(k(PE_CMD_EQ), d, arg: band.rawValue, v)
        case .filter(let d, let v): return c(k(PE_CMD_FILTER), d, v)
        case .pfl(let d, let on): return c(k(PE_CMD_PFL), d, arg: on ? 1 : 0)
        case .crossfader(let v): return c(k(PE_CMD_CROSSFADER), 0, v)
        case .masterVolume(let v): return c(k(PE_CMD_MASTER_VOLUME), 0, v)
        case .headphoneVolume(let v): return c(k(PE_CMD_HEADPHONE_VOLUME), 0, v)
        case .cueMix(let v): return c(k(PE_CMD_CUE_MIX), 0, v)
        case .headphoneMode(let m): return c(k(PE_CMD_HEADPHONE_MODE), 0, arg: m.rawValue)
        case .masterCue(let on): return c(k(PE_CMD_MASTER_CUE), 0, arg: on ? 1 : 0)
        case .hotcue(let d, let i, let a, let s):
            return c(k(PE_CMD_HOTCUE), d, arg: Int32(clamping: i), arg2: a.rawValue, s ?? .nan)
        case .loop(let d, let beats): return c(k(PE_CMD_LOOP), d, beats)
        case .eject(let d): return c(k(PE_CMD_EJECT), d)
        case .trim(let d, let db): return c(k(PE_CMD_TRIM), d, db)
        }
    }

    /// The JSON form (DESIGN.md), for logs and the "why" view.
    public var json: String {
        var o: [String: Any] = [:]
        func set(_ type: String, _ deck: Int? = nil) {
            o["type"] = type
            if let deck { o["deck"] = deck }
        }
        switch self {
        case .play(let d): set("play", d)
        case .pause(let d): set("pause", d)
        case .togglePlay(let d): set("toggle_play", d)
        case .cue(let d, let down): set("cue", d); o["down"] = down
        case .seek(let d, let s): set("seek", d); o["seconds"] = s
        case .jog(let d, let delta, let mode):
            set("jog", d); o["delta"] = delta; o["mode"] = ["scratch", "nudge", "seek"][Int(mode.rawValue)]
        case .jogTouch(let d, let down): set("jog_touch", d); o["down"] = down
        case .pitch(let d, let v): set("pitch", d); o["value"] = v
        case .pitchRange(let d, let p): set("pitch_range", d); o["percent"] = p
        case .keylock(let d, let on): set("keylock", d); o["on"] = on
        case .sync(let d): set("sync", d)
        case .volume(let d, let v): set("volume", d); o["value"] = v
        case .eq(let d, let band, let v):
            set("eq", d); o["band"] = ["low", "mid", "high"][Int(band.rawValue)]; o["value"] = v
        case .filter(let d, let v): set("filter", d); o["value"] = v
        case .pfl(let d, let on): set("pfl", d); o["on"] = on
        case .crossfader(let v): set("crossfader"); o["value"] = v
        case .masterVolume(let v): set("master_volume"); o["value"] = v
        case .headphoneVolume(let v): set("headphone_volume"); o["value"] = v
        case .cueMix(let v): set("cue_mix"); o["value"] = v
        case .headphoneMode(let m): set("headphone_mode"); o["mode"] = m == .blend ? "blend" : "split"
        case .masterCue(let on): set("master_cue"); o["on"] = on
        case .hotcue(let d, let i, let a, let s):
            set("hotcue", d); o["index"] = i; o["action"] = ["set", "trigger", "clear", "release"][Int(a.rawValue)]
            if let s { o["seconds"] = s }
        case .loop(let d, let beats): set("loop", d); o["beats"] = beats
        case .eject(let d): set("eject", d)
        case .trim(let d, let db): set("trim", d); o["db"] = db
        }
        let data = (try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }
}
