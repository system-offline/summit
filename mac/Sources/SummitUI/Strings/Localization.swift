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
    for (k, v) in vars { out = out.replacingOccurrences(of: "{\(k)}", with: v.description) }
    return out
}

public extension Text {
    /// `Text(L: "library")`: a string from the web table.
    @MainActor init(L key: String, _ vars: [String: CustomStringConvertible] = [:]) { self.init(verbatim: SummitUI.L(key, vars)) }
}
