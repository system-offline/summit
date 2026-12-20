import Foundation

// [library] Smart playlist rules: the model the rule editor edits, its JSON (summit_core::smart), and the
// sentence it reads as ("House AND (vocal OR acapella) AND NOT played tonight").

/// What a rule looks at. Raw values are the core's field names.
public enum SmartField: String, CaseIterable, Sendable, Codable {
    case tag, genre, artist, title, album, label, comment, bpm, key, year, added, liked, plays
    case lastPlayed = "last_played", playedTonight = "played_tonight", hasStems = "has_stems", hasShow = "has_show"
    case inPair = "in_pair", fileType = "file_type", lossless

    public enum Shape: Sendable { case tag, text, range, keys, days, flag, types, pair, lastPlayed, hours }

    public var shape: Shape {
        switch self {
        case .tag: return .tag
        case .genre, .artist, .title, .album, .label, .comment: return .text
        case .bpm, .year, .plays: return .range
        case .key: return .keys
        case .added: return .days
        case .liked, .hasStems, .hasShow, .lossless: return .flag
        case .fileType: return .types
        case .inPair: return .pair
        case .lastPlayed: return .lastPlayed
        case .playedTonight: return .hours
        }
    }

    /// The menu's groups, in order (taxonomy first; Summit has no star rating, Liked stands in).
    public static let menu: [[SmartField]] = [
        [.tag, .genre],
        [.bpm, .key, .year],
        [.added, .plays, .lastPlayed, .playedTonight, .liked],
        [.hasStems, .hasShow, .inPair],
        [.fileType, .lossless],
        [.artist, .title, .album, .label, .comment],
    ]

    @MainActor public var label: String {
        switch self {
        case .tag: return T("sm.f.tag", "Tag")
        case .genre: return T("sm.f.genre", "Genre (file)")
        case .artist: return T("sm.f.artist", "Artist")
        case .title: return T("sm.f.title", "Title")
        case .album: return T("sm.f.album", "Album")
        case .label: return T("sm.f.label", "Label")
        case .comment: return T("sm.f.comment", "Comment")
        case .bpm: return "BPM"
        case .key: return T("sm.f.key", "Key")
        case .year: return T("sm.f.year", "Year")
        case .added: return T("sm.f.added", "Date added")
        case .liked: return T("sm.f.liked", "Liked")
        case .plays: return T("sm.f.plays", "Play count")
        case .lastPlayed: return T("sm.f.lastPlayed", "Last played")
        case .playedTonight: return T("sm.f.tonight", "Played tonight")
        case .hasStems: return T("sm.f.stems", "Has stems")
        case .hasShow: return T("sm.f.show", "Has a light show")
        case .inPair: return T("sm.f.pair", "In a pair")
        case .fileType: return T("sm.f.type", "File type")
        case .lossless: return T("sm.f.lossless", "Lossless")
        }
    }
}

/// One line of the editor: a group (all / any of its children) or a rule. Any node can be negated.
public struct SmartNode: Hashable, Sendable, Identifiable {
    public var id = UUID()
    public var isGroup: Bool
    public var any = false
    public var not = false
    public var children: [SmartNode] = []
    // rule
    public var field: SmartField = .tag
    /// Text rules: "contains" | "is".
    public var op: String = "contains"
    /// Tag ("Category:Name"), text, or a track uid (In a pair with).
    public var value: String = ""
    /// Keys / file types.
    public var values: [String] = []
    public var min: Double?
    public var max: Double?
    /// Date added / last played: within this many days. Played tonight: hours.
    public var days: Double?
    public var never = false

    public static func group(any: Bool = false, not: Bool = false, _ children: [SmartNode] = []) -> SmartNode {
        SmartNode(isGroup: true, any: any, not: not, children: children)
    }
    public static func rule(_ field: SmartField, not: Bool = false) -> SmartNode {
        var n = SmartNode(isGroup: false, not: not)
        n.field = field
        switch field.shape {
        case .days: n.days = 30
        case .lastPlayed: n.days = 30
        case .hours: n.days = 12
        default: break
        }
        return n
    }

    /// Ids are the editor's own; equality for "did the rules change" ignores them.
    public func sameRules(_ o: SmartNode) -> Bool { json == o.json }

    // MARK: JSON (summit_core::smart)

    public var json: JSONValue {
        var o: [String: JSONValue] = [:]
        if not { o["not"] = true }
        if isGroup {
            o["op"] = .string(any ? "or" : "and")
            o["rules"] = .array(children.map(\.json))
            return .object(o)
        }
        o["field"] = .string(field.rawValue)
        switch field.shape {
        case .tag: o["value"] = .string(value)
        case .text: o["op"] = .string(op); o["value"] = .string(value)
        case .range: if let min { o["min"] = .number(min) }; if let max { o["max"] = .number(max) }
        case .keys, .types: o["values"] = .array(values.map(JSONValue.string))
        case .days: o["days"] = .number(days ?? 30)
        case .lastPlayed: if never { o["never"] = true } else { o["days"] = .number(days ?? 30) }
        case .hours: if let days, days != 12 { o["hours"] = .number(days) }
        case .pair: if !value.isEmpty { o["value"] = .string(value) }
        case .flag: break
        }
        return .object(o)
    }

    /// The stored form: {"v": 1, "root": …}.
    public var stored: JSONValue { ["v": 1, "root": json] }

    public init(isGroup: Bool, any: Bool = false, not: Bool = false, children: [SmartNode] = []) {
        self.isGroup = isGroup; self.any = any; self.not = not; self.children = children
    }

    /// From the stored form or a bare node. Unknown fields come back as an empty tag rule (never crash on a
    /// newer database).
    public init(json v: JSONValue?) {
        let n = v?["root"] ?? v ?? .null
        self.init(isGroup: n["op"] != nil && n["rules"] != nil)
        not = n["not"]?.bool ?? false
        if isGroup {
            any = ["or", "any"].contains(n["op"]?.string ?? "and")
            children = (n["rules"]?.array ?? []).map { SmartNode(json: $0) }
            return
        }
        guard n.object != nil else { self = .group(); return }
        field = SmartField(rawValue: n["field"]?.string ?? "") ?? .tag
        op = n["op"]?.string ?? "contains"
        value = n["value"]?.string ?? ""
        values = n["values"]?.array?.compactMap(\.string) ?? []
        min = n["min"]?.double
        max = n["max"]?.double
        days = n["days"]?.double ?? n["hours"]?.double
        never = n["never"]?.bool ?? false
        if field == .playedTonight, days == nil { days = 12 }
    }

    // MARK: editing by path (indices from the root)

    public subscript(path: [Int]) -> SmartNode? {
        get {
            var n = self
            for i in path { guard n.children.indices.contains(i) else { return nil }; n = n.children[i] }
            return n
        }
    }

    public mutating func update(_ path: [Int], _ f: (inout SmartNode) -> Void) {
        guard let i = path.first else { f(&self); return }
        guard children.indices.contains(i) else { return }
        children[i].update(Array(path.dropFirst()), f)
    }

    /// Remove the node at `path` (not the root). A group left empty stays (it matches everything).
    public mutating func remove(_ path: [Int]) {
        guard let last = path.last else { return }
        update(Array(path.dropLast())) { g in if g.children.indices.contains(last) { g.children.remove(at: last) } }
    }

    /// Add a child to the group at `path` (or after the rule at `path`, in its group). Returns the new path.
    @discardableResult
    public mutating func add(_ node: SmartNode, at path: [Int]) -> [Int] {
        if self[path]?.isGroup == true {
            var n = 0
            update(path) { g in g.children.append(node); n = g.children.count - 1 }
            return path + [n]
        }
        guard let last = path.last else { return path }
        let parent = Array(path.dropLast())
        update(parent) { g in g.children.insert(node, at: Swift.min(last + 1, g.children.count)) }
        return parent + [last + 1]
    }

    /// Every line in display order with its depth (the editor's rows; ✓/✗ from `explain` line up with these).
    public func lines(_ path: [Int] = [], depth: Int = 0) -> [(path: [Int], depth: Int, node: SmartNode)] {
        var out = [(path: path, depth: depth, node: self)]
        if isGroup {
            for (i, c) in children.enumerated() { out += c.lines(path + [i], depth: depth + 1) }
        }
        return out
    }

    // MARK: sentence

    /// "House AND (vocal OR acapella) AND NOT played tonight". `title(uid)` names a paired track.
    @MainActor public func sentence(title: (String) -> String? = { _ in nil }) -> String {
        let s = phrase(top: true, title: title)
        return s.isEmpty ? T("sm.all", "All tracks") : s
    }

    @MainActor func phrase(top: Bool, title: (String) -> String?) -> String {
        var s: String
        if isGroup {
            let parts = children.map { $0.phrase(top: false, title: title) }.filter { !$0.isEmpty }
            if parts.isEmpty { s = "" } else {
                let j = any ? T("sm.or", " OR ") : T("sm.and", " AND ")
                s = parts.joined(separator: j)
                if !top && parts.count > 1 || not && parts.count > 1 { s = "(\(s))" }
            }
            if s.isEmpty { return not ? T("sm.nothing", "nothing") : "" }
        } else {
            s = rulePhrase(title: title)
        }
        return not ? T("sm.not", "NOT {x}", ["x": s]) : s
    }

    static func n(_ d: Double) -> String { d.rounded() == d ? String(Int(d)) : String(format: "%.1f", d) }

    @MainActor func rulePhrase(title: (String) -> String?) -> String {
        func range(_ unit: String) -> String {
            switch (min, max) {
            case let (a?, b?): return a == b ? "\(unit) \(Self.n(a))" : "\(unit) \(Self.n(a))–\(Self.n(b))"
            case let (a?, nil): return "\(unit) ≥ \(Self.n(a))"
            case let (nil, b?): return "\(unit) ≤ \(Self.n(b))"
            default: return T("sm.anyX", "any {x}", ["x": unit])
            }
        }
        switch field.shape {
        case .tag:
            let name = value.split(separator: ":", maxSplits: 1).last.map(String.init) ?? value
            return name.isEmpty ? T("sm.pickTag", "(pick a tag)") : name
        case .text:
            let f = field.label.lowercased()
            if value.isEmpty { return T("sm.hasX", "has {f}", ["f": f]) }
            return op == "is" ? T("sm.is", "{f} is “{v}”", ["f": f, "v": value])
                              : T("sm.contains", "{f} contains “{v}”", ["f": f, "v": value])
        case .range:
            switch field {
            case .plays:
                switch (min, max) {
                case let (a?, b?) where a == b: return T("sm.playsEq", "played {n}×", ["n": Self.n(a)])
                case let (a?, nil): return T("sm.playsMin", "played ≥ {n}×", ["n": Self.n(a)])
                case let (nil, b?): return T("sm.playsMax", "played ≤ {n}×", ["n": Self.n(b)])
                default: return range(T("sm.playsWord", "plays"))
                }
            case .year: return range(T("sm.yearWord", "year"))
            default: return range("BPM")
            }
        case .keys:
            return values.isEmpty ? T("sm.pickKey", "(pick keys)") : T("sm.keyIs", "key {k}", ["k": values.joined(separator: "/")])
        case .types:
            return values.isEmpty ? T("sm.pickType", "(pick file types)")
                                  : T("sm.typeIs", "{t} file", ["t": values.map { $0.uppercased() }.joined(separator: "/")])
        case .days:
            return T("sm.addedIn", "added in the last {n} days", ["n": Self.n(days ?? 30)])
        case .lastPlayed:
            return never ? T("sm.never", "never played") : T("sm.playedIn", "played in the last {n} days", ["n": Self.n(days ?? 30)])
        case .hours:
            let h = days ?? 12
            return h == 12 ? T("sm.tonight", "played tonight") : T("sm.playedHours", "played in the last {n} h", ["n": Self.n(h)])
        case .pair:
            if value.isEmpty { return T("sm.inPair", "in a pair") }
            return T("sm.pairsWith", "pairs with “{t}”", ["t": title(value) ?? value])
        case .flag:
            switch field {
            case .liked: return T("sm.liked", "liked")
            case .hasStems: return T("sm.stems", "has stems")
            case .hasShow: return T("sm.show", "has a light show")
            default: return T("sm.lossless", "lossless")
            }
        }
    }
}

/// What the editor offers (`/api/smart/fields`).
public struct SmartFields: Decodable, Sendable, Hashable {
    public struct Tag: Decodable, Sendable, Hashable { public var name: String; public var parent: String?; public var count: Int }
    public struct Category: Decodable, Sendable, Hashable { public var name: String; public var column: String; public var tags: [Tag] }
    public struct Count: Decodable, Sendable, Hashable { public var name: String; public var count: Int }
    public var categories: [Category]
    public var keys: [String]
    public var types: [Count]
    public var year: [Int?]
    public var bpm: [Double?]
    public init(categories: [Category] = [], keys: [String] = [], types: [Count] = [], year: [Int?] = [], bpm: [Double?] = []) {
        self.categories = categories; self.keys = keys; self.types = types; self.year = year; self.bpm = bpm
    }
}

/// `/api/smart/preview`: what the rules match now.
public struct SmartPreview: Decodable, Sendable, Hashable {
    public var count: Int
    public var ids: [String]
    public var ms: Double
}

public extension Playlist {
    /// [library] A smart playlist: its tracks are whatever its rules match now.
    var isSmart: Bool { kind == "smart" }
    var smartRules: SmartNode { SmartNode(json: data?["rules"]) }
}

public extension APIClient {
    func smartFields() async throws -> SmartFields { try await get("/api/smart/fields") }
    func smartPreview(_ rules: SmartNode) async throws -> SmartPreview { try await post("/api/smart/preview", ["rules": rules.stored]) }
    /// ✓/✗ per editor line for one track (`SmartNode.lines()` order).
    func smartExplain(_ rules: SmartNode, track: String) async throws -> [Bool] {
        struct R: Decodable, Sendable { var hits: [Bool] }
        let r: R = try await post("/api/smart/explain", ["rules": rules.stored, "id": .string(track)])
        return r.hits
    }
}
