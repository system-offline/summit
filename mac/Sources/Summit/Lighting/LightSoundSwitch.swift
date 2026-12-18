import Foundation
import PerformEngine
import SummitKit

/// Read-only view of the user's SoundSwitch project: which tracks it has a script for. Parses
/// `SoundSwitchTrackMap.bin` (same layout as `perform/lighting/src/soundswitch/ssfile.rs` `read_track_map`):
/// records of a 16-byte GUID, then (u32 1, u32 n, n UTF-16LE units) × title, artist, path. Never writes.
struct LightSSEntry: Sendable, Hashable {
    var guid: String
    var title: String
    var artist: String
    var path: String
}

enum LightSoundSwitch {
    /// The active SoundSwitch project folder (the engine's choice), nil when SoundSwitch isn't set up.
    static func projectPath() -> String? {
        Lighting.venues()?.soundswitch_project
    }

    /// Every TrackMap entry that has its `.ssfile` script in the project.
    static func scripted() -> [LightSSEntry] {
        guard let proj = projectPath(),
              let b = FileManager.default.contents(atPath: (proj as NSString).appendingPathComponent("SoundSwitchTrackMap.bin"))
        else { return [] }
        let files = Set((try? FileManager.default.contentsOfDirectory(atPath: proj)) ?? [])
        return parse([UInt8](b)).filter { files.contains("{\($0.guid)}.ssfile") }
    }

    static func parse(_ b: [UInt8]) -> [LightSSEntry] {
        func u32(_ o: Int) -> UInt32? {
            guard o >= 0, o + 4 <= b.count else { return nil }
            return UInt32(b[o]) | UInt32(b[o + 1]) << 8 | UInt32(b[o + 2]) << 16 | UInt32(b[o + 3]) << 24
        }
        func rd(_ o: Int) -> (String, Int)? {
            guard let f = u32(o), let n = u32(o + 4), f == 1, n <= 2000 else { return nil }
            let start = o + 8, end = start + 2 * Int(n)
            guard end <= b.count else { return nil }
            var units = [UInt16](); units.reserveCapacity(Int(n))
            var i = start
            while i < end { units.append(UInt16(b[i]) | UInt16(b[i + 1]) << 8); i += 2 }
            let s = String(decoding: units, as: UTF16.self).trimmingCharacters(in: CharacterSet(charactersIn: "\0"))
            return (s, end)
        }
        func guid(_ o: Int) -> String {
            // Microsoft GUID byte order: Data1..3 little-endian, Data4 as is.
            let g = Array(b[o..<o + 16])
            func hx(_ xs: [UInt8]) -> String { xs.map { String(format: "%02X", $0) }.joined() }
            return "\(hx(g[0..<4].reversed()))-\(hx(g[4..<6].reversed()))-\(hx(g[6..<8].reversed()))-\(hx(Array(g[8..<10])))-\(hx(Array(g[10..<16])))"
        }
        var out: [LightSSEntry] = []
        var i = 0
        while i + 60 < b.count {
            if let (title, e1) = rd(i + 16), let (artist, e2) = rd(e1), let (path, e3) = rd(e2), path.hasPrefix("/") {
                out.append(LightSSEntry(guid: guid(i), title: title, artist: artist, path: path))
                i = e3
                continue
            }
            i += 1
        }
        return out
    }

    /// Normalised "artist|title" key for matching library tracks to SoundSwitch's entries.
    static func key(artist: String, title: String) -> String {
        func n(_ s: String) -> String {
            s.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
                .unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.map(String.init).joined()
        }
        return n(artist) + "|" + n(title)
    }
}
