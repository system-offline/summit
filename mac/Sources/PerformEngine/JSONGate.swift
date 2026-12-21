import Foundation

/// [zerocopy] Decode-on-change for the engine's polled JSON (status, stems, lighting, fidelity, health): the bytes
/// are hashed (FNV-1a, ~1 µs per KB, no allocation) and decoded only when they differ from the last call with the
/// same key; otherwise the cached value comes back. A poll whose answer didn't change decodes nothing.
/// `decodes` counts real decodes process-wide (the "no JSON on a periodic path" gate reads it).
public enum JSONGate {
    nonisolated(unsafe) public private(set) static var decodes = 0
    /// Real decodes per key (diagnostics for the gate's failure message).
    nonisolated(unsafe) public private(set) static var byKey: [String: Int] = [:]
    /// `SUMMIT_ZEROCOPY_OFF=1`: decode every reply and read FX through JSON (the old paths), for before/after numbers.
    public static let bypass = ProcessInfo.processInfo.environment["SUMMIT_ZEROCOPY_OFF"] == "1"
    private static let lock = NSLock()
    nonisolated(unsafe) private static var cache: [String: (hash: UInt64, value: Any)] = [:]

    @inline(__always)
    static func hash(_ p: UnsafePointer<CChar>) -> UInt64 {
        var h: UInt64 = 0xcbf2_9ce4_8422_2325
        var q = UnsafeRawPointer(p).assumingMemoryBound(to: UInt8.self)
        while q.pointee != 0 {
            h = (h ^ UInt64(q.pointee)) &* 0x100_0000_01b3
            q += 1
        }
        return h
    }

    /// Decode `p` (a NUL-terminated JSON string; not freed here) as `T`, or return the cached value when the bytes
    /// are the same as last time for `key`. A failed decode returns nil and is not cached.
    public static func decode<T: Decodable>(_ key: String, _ p: UnsafePointer<CChar>, as t: T.Type,
                                            decoder: JSONDecoder? = nil) -> T? {
        let h = hash(p)
        lock.lock()
        if !bypass, let c = cache[key], c.hash == h, let v = c.value as? T { lock.unlock(); return v }
        lock.unlock()
        let v = try? (decoder ?? JSONDecoder()).decode(T.self, from: Data(bytes: p, count: strlen(p)))
        lock.lock()
        decodes &+= 1
        byKey[key, default: 0] += 1
        if let v { cache[key] = (h, v) }
        lock.unlock()
        return v
    }

    /// Count a decode done outside the gate (one-off paths that also run periodically somewhere).
    public static func countUngated(_ key: String) {
        lock.lock(); decodes &+= 1; byKey[key, default: 0] += 1; lock.unlock()
    }

    public static func snapshotCounts() -> (total: Int, byKey: [String: Int]) {
        lock.lock(); defer { lock.unlock() }
        return (decodes, byKey)
    }
}
