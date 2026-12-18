import CoreGraphics
import Foundation
import ImageIO

/// Cover art: fetched from `/art/{id}?s=…`, decoded off the main thread at the size asked (ImageIO thumbnailing),
/// kept in memory (NSCache) and on disk under ~/summit/data/cache/mac-art. Concurrent requests for the same image
/// share one fetch. Missing art is remembered (no refetch storm while scrolling).
public final class ArtCache: @unchecked Sendable {
    public static let defaultDirectory: URL = {
        let root = ProcessInfo.processInfo.environment["SUMMIT_ROOT"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit")
        return root.appendingPathComponent("data/cache/mac-art", isDirectory: true)
    }()

    let api: APIClient
    let directory: URL
    private let memory = NSCache<NSString, CGImage>()
    private let lock = NSLock()
    private var inflight: [String: Task<CGImage?, Never>] = [:]
    private var missing = Set<String>()

    public init(api: APIClient, directory: URL = ArtCache.defaultDirectory, memoryLimitMB: Int = 192) {
        self.api = api
        self.directory = directory
        memory.totalCostLimit = memoryLimitMB * 1024 * 1024
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    /// Server sizes: art is fetched at the nearest of these, then downscaled to `pixels`.
    static func serverSize(_ pixels: Int) -> Int { pixels <= 64 ? 64 : pixels <= 128 ? 128 : pixels <= 256 ? 256 : 512 }

    private func key(_ id: String, _ pixels: Int) -> String { "\(id)@\(pixels)" }

    /// Synchronous memory-cache hit (for the first frame of a cell).
    public func cached(_ id: String, pixels: Int) -> CGImage? { memory.object(forKey: key(id, pixels) as NSString) }

    /// True if the server has no art for this track (asked before).
    public func isMissing(_ id: String) -> Bool { lock.withLock { missing.contains(id) } }

    /// The art for a track at `pixels` (longest side, in device pixels), or nil when it has none.
    public func image(_ id: String, pixels: Int) async -> CGImage? {
        let k = key(id, pixels)
        if let img = memory.object(forKey: k as NSString) { return img }
        let task: Task<CGImage?, Never> = lock.withLock {
            if missing.contains(id) { return Task { nil } }
            if let t = inflight[k] { return t }
            let t = Task.detached(priority: .utility) { [self] in await self.load(id, pixels) }
            inflight[k] = t
            return t
        }
        let img = await task.value
        lock.withLock { inflight[k] = nil }
        return img
    }

    private func load(_ id: String, _ pixels: Int) async -> CGImage? {
        let s = Self.serverSize(pixels)
        let file = directory.appendingPathComponent("\(id)_\(s).jpg")
        var data = try? Data(contentsOf: file)
        if data == nil {
            do {
                let d = try await api.data("/art/\(id)", query: ["s": String(s)], timeout: 20)
                try? d.write(to: file, options: .atomic)
                data = d
            } catch let e as SummitError {
                if case .http(404, _) = e { lock.withLock { _ = missing.insert(id) } }
                return nil
            } catch { return nil }
        }
        guard let data, let img = Self.decode(data, pixels: pixels) else { return nil }
        memory.setObject(img, forKey: key(id, pixels) as NSString, cost: img.bytesPerRow * img.height)
        return img
    }

    /// Decode + downscale off main; returns a fully decoded bitmap (no lazy decode on the main thread).
    static func decode(_ data: Data, pixels: Int) -> CGImage? {
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: max(pixels, 16),
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
    }

    /// Drop the memory cache (disk stays).
    public func purgeMemory() { memory.removeAllObjects(); lock.withLock { missing.removeAll() } }
}
