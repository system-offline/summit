import Foundation

/// Localized text for SummitKit's own messages (toasts, undo names). SummitKit can't see the app's string table
/// (SummitUI's `L`), so the app installs it at launch: `KitText.localize = { L($0, en: $1, ja: $2, $3) }`.
/// Without it, English with `{name}` placeholders filled.
public enum KitText {
    @MainActor public static var localize: (_ key: String, _ en: String, _ ja: String?, _ vars: [String: String]) -> String = { _, en, _, vars in
        fill(en, vars)
    }

    public static func fill(_ s: String, _ vars: [String: String]) -> String {
        var out = s
        for (k, v) in vars { out = out.replacingOccurrences(of: "{\(k)}", with: v) }
        return out
    }
}

/// `T("pl.created", "Created “{name}”", "「{name}」を作成しました", ["name": n])`
@MainActor func T(_ key: String, _ en: String, _ ja: String?, _ vars: [String: String] = [:]) -> String {
    KitText.localize(key, en, ja, vars)
}
