import Foundation
import Observation
import SwiftUI

/// Interface language. English by default; Japanese from Settings. Library data (titles, artists) is never translated.
public enum Lang: String, CaseIterable, Sendable {
    case en, ja
    public var label: String { self == .en ? "EN" : "日本語" }
}

/// The current language (UserDefaults "summit.lang"). Views that call `L(…)` in their body re-render when it changes
/// (Observation tracks the read), so switching is live.
@MainActor @Observable
public final class Localizer {
    public static let shared = Localizer()
    public var lang: Lang {
        didSet { if persist { UserDefaults.standard.set(lang.rawValue, forKey: "summit.lang") } }
    }
    @ObservationIgnored private var persist = true
    /// Snapshots / tests: switch without saving the user's setting.
    public func setTemporarily(_ l: Lang) { persist = false; lang = l; persist = true }
    init() { lang = Lang(rawValue: UserDefaults.standard.string(forKey: "summit.lang") ?? "en") ?? .en }
}

/// Namespace for string tables. `Strings.web` is generated from i18n.js (Strings+Web.swift).
/// Screens put their own strings in `Strings+<Screen>.swift` as computed properties:
///
///     extension Strings {
///         static var performSync: String { L("perform.sync", en: "Sync", ja: "同期") }
///     }
public enum Strings {}

/// Translate a key from the web's i18n table, filling `{name}` placeholders: `L("libTodo", ["n": 12])`.
/// Unknown keys come back as the key itself (visible in screenshots, easy to spot).
@MainActor
public func L(_ key: String, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    let lang = Localizer.shared.lang
    let s = Strings.web[key].map { lang == .ja ? $0.1 : $0.0 } ?? key
    return fill(s, vars)
}

/// An inline string with both languages (for keys the web never had): `L("perform.sync", en: "Sync", ja: "同期")`.
/// The key is only documentation/grep-ability; English is used when `ja` is nil.
@MainActor
public func L(_ key: String, en: String, ja: String? = nil, _ vars: [String: CustomStringConvertible] = [:]) -> String {
    fill(Localizer.shared.lang == .ja ? (ja ?? en) : en, vars)
}

func fill(_ s: String, _ vars: [String: CustomStringConvertible]) -> String {
    guard !vars.isEmpty else { return s }
    var out = s
    for (k, v) in vars { out = out.replacingOccurrences(of: "{\(k)}", with: v.description) }
    return out
}

public extension Text {
    /// `Text(L: "library")`: a translated string from the web table.
    @MainActor init(L key: String, _ vars: [String: CustomStringConvertible] = [:]) { self.init(verbatim: SummitUI.L(key, vars)) }
}
