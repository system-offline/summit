import Foundation

// [tagpanel] The tag panel's checkboxes: one tag's state across the selected tracks, and what a click does.
// Same data path as the right-click menu and ⌘T (TagStore.batch): one batch per click, one undo step.

/// A tag's checkbox across a selection: every track has it, some do (the mixed dash), or none.
public enum TagCheck: Equatable, Sendable {
    case on, mixed, off

    /// `n` of `total` selected tracks have the tag.
    public init(_ n: Int, of total: Int) {
        self = total <= 0 || n <= 0 ? .off : n >= total ? .on : .mixed
    }

    /// A click on a checked box removes the tag from all; on a mixed or empty box adds it to all.
    public var clickAdds: Bool { self != .on }
}

extension TagStore {
    /// Each tag's checkbox for these tracks.
    public func checks(_ ids: [String]) -> [Int: TagCheck] {
        let m = Set(ids).count
        return coverage(ids).mapValues { TagCheck($0, of: m) }
    }

    /// One click on a tag's checkbox: add it to every track (mixed / empty) or remove it from every track (checked).
    /// Returns how many tracks changed; one undo step.
    @discardableResult
    public func toggle(_ tag: Int, for ids: [String], actionName: String? = nil) -> Int {
        let state = TagCheck(coverage(ids)[tag] ?? 0, of: Set(ids).count)
        return state.clickAdds ? add(tag, to: ids, actionName: actionName) : remove(tag, from: ids, actionName: actionName)
    }

    /// Create a tag in a category named `categoryName` (the core makes the category when it's new).
    public func create(name: String, categoryName: String) async -> Int? {
        if let c = category(named: categoryName) { return await create(name: name, category: c.id) }
        let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cat = categoryName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !n.isEmpty, !cat.isEmpty else { return nil }
        struct R: Decodable, Sendable { var id: Int; var created: Bool }
        do {
            let r: R = try await api.post("/api/tags/create", ["category": .string(cat), "name": .string(n)])
            await reloadCatalog()
            return r.id
        } catch { onError?(error); return nil }
    }
}
