import Foundation
import SwiftUI

/// Namespace for string tables. `Strings.web` is the table carried over from the retired web UI (Strings+Web.swift).
/// Screens put their own strings in `Strings+<Screen>.swift` as computed properties:
///
///     extension Strings {
///         static var performSync: String { L("perform.sync", en: "Sync") }
///     }
///
/// Summit is English only (the user dropped Japanese on 2026-12-19; mac/scripts/strip-japanese.py did the removal).
/// The keys stay: they name each string for grep and for tests.
public enum Strings {}

/// A string from the web's table, filling `{name}` placeholders: `L("libTodo", ["n": 12])`.
/// Unknown keys come back as the key itself (visible in screenshots, easy to spot).
@MainActor
public func L(_ key: String, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    fill(Strings.web[key] ?? key, vars)
}

/// An inline string (for keys the web never had): `L("perform.sync", en: "Sync")`. The key is documentation/grep-ability.
@MainActor
public func L(_ key: String, en: String, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    fill(en, vars)
}

func fill(_ s: String, _ vars: [String: CustomStringConvertible]) -> String {
    guard !vars.isEmpty else { return s }
    var out = s
    // [swshell] "1 tracks" → "1 track", wherever a number stands right before its noun ("{n} tracks").
    for (k, v) in vars where v.description == "1" { out = singular(out, after: "{\(k)}") }
    // [r34] One pass (a string search per placeholder was a tenth of a deck's refresh).
    var r = "", i = out.startIndex
    r.reserveCapacity(out.utf8.count + 16)
    while let open = out[i...].utf8.firstIndex(of: UInt8(ascii: "{")) {
        r += out[i..<open]
        let name = out.utf8.index(after: open)
        if let close = out[name...].utf8.firstIndex(of: UInt8(ascii: "}")), let v = vars[String(out[name..<close])] {
            r += v.description
            i = out.utf8.index(after: close)
        } else { r += "{"; i = name }
    }
    r += out[i...]
    return r
}

private let plurals: [String: String] = [
    "tracks": "track", "songs": "song", "albums": "album", "artists": "artist", "playlists": "playlist", "shows": "show", "cues": "cue",
    "files": "file", "days": "day", "hours": "hour", "minutes": "minute", "seconds": "second", "beats": "beat", "bars": "bar", "tags": "tag",
    "folders": "folder", "sections": "section", "accents": "accent", "problems": "problem", "things": "thing", "changes": "change", "copies": "copy",
    "loops": "loop", "times": "time", "devices": "device", "phones": "phone", "keys": "key", "lights": "light", "fixtures": "fixture", "matches": "match",
]
func singular(_ s: String, after token: String) -> String {
    var out = s, from = out.startIndex
    while let r = out.range(of: token + " ", range: from..<out.endIndex) {
        let word = out[r.upperBound...].prefix { $0.isLetter }
        if let one = plurals[String(word)] {
            let at = out.distance(from: out.startIndex, to: r.upperBound)
            out.replaceSubrange(word.startIndex..<word.endIndex, with: one)
            from = out.index(out.startIndex, offsetBy: at)
        } else { from = r.upperBound }
    }
    return out
}

public extension Text {
    /// `Text(L: "library")`: a string from the web table.
    @MainActor init(L key: String, _ vars: [String: CustomStringConvertible] = [:]) { self.init(verbatim: SummitUI.L(key, vars)) }
}
