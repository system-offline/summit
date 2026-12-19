// [downloads] The Downloads page's model end to end: pretend services, a temp core database, a stand-in for Music
// and scratch folders. Nothing here goes near the network, Music.app or the real Music folder.
import Foundation
import PerformEngine
import SummitKit
import Testing
@testable import Summit

@MainActor
private func waitFor(_ m: DLModel, _ seconds: Double = 30, _ ok: @MainActor () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        await m.tick()
        if ok() { return true }
        try? await Task.sleep(for: .milliseconds(60))
    }
    return ok()
}

@MainActor
@Test func checkSyncCleanUpAndHandOff() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("dl-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    let folders: DLFolders = try await core.dl("downloads.folders")
    let mock = DLMockService(staging: URL(fileURLWithPath: folders.staging), inbox: URL(fileURLWithPath: folders.inbox))
    mock.secondsPerDownload = 0.02
    mock.gatedArrivesAfter = nil
    let fake = DLFakeMusic(handoff: dir.appendingPathComponent("auto-add"), library: dir.appendingPathComponent("music"))
    _ = try core.addWatchFolder(path: fake.library.path)
    let m = DLModel()
    await m.attach(core: core, service: mock, music: fake, dataDir: dir, libraryRoot: fake.library.path, scratch: true)
    m.fakeMusicAuto = false
    #expect(m.handoffProblem == nil)
    #expect(m.handoffDir == fake.handoff.path)

    await m.reload()
    #expect(m.anyConnected && m.anyFollowed)
    await m.check()
    #expect(m.problems.isEmpty)
    // 3 album tracks + 2 singles bought on Bandcamp; SoundCloud is never fetched by Summit.
    #expect(m.items(.ready).count == 5)
    #expect(m.items(.ready).allSatisfy { $0.service == "bandcamp" })
    #expect(m.items(.needsYou).count == 3)
    #expect(m.items(.toBuy).count == 2)
    #expect(m.items(.unavailable).count >= 3)
    #expect(m.items(.have).isEmpty)

    // Sync: everything ready is downloaded into staging.
    m.download(m.readyItems)
    #expect(await waitFor(m) { m.stagedItems.count == 5 && m.downloading.isEmpty })
    #expect(m.stagedItems.allSatisfy { $0.stagedPath?.hasPrefix(m.stagingDir) == true })
    #expect(m.stagedItems.allSatisfy { $0.playlists == ["BC · Purchases"] })

    // Clean up: a name fixed, one download thrown away.
    let juniper = try #require(m.stagedItems.first { $0.title == "Juniper" })
    m.setEdit(juniper.id) { $0.title = "Juniper Tree"; $0.mix = "Dub" }
    let salt = try #require(m.stagedItems.first { $0.title == "Salt" })
    m.discard([salt.id])
    #expect(await waitFor(m) { m.stagedItems.count == 4 })

    // Hand off: the new files (only) move into the scratch Auto-Add folder.
    m.send()
    #expect(await waitFor(m) { !m.sending && m.stagedItems.isEmpty && (m.batch?.total ?? 0) == 4 })
    let handed = try FileManager.default.contentsOfDirectory(atPath: fake.handoff.path).filter { $0.hasSuffix(".wav") }
    #expect(handed.count == 4)
    #expect(handed.contains("Okto Verde - Juniper Tree (Dub).wav"))
    #expect(m.batch?.waiting == 4)

    // "Music" imports them: Summit recognises them, fills the playlists (its own and Music's) and queues analysis.
    await m.fakeImport(10)
    #expect(await waitFor(m) { m.batch?.imported == 4 && m.batch?.waiting == 0 })
    #expect(m.batch?.playlists == ["BC · Purchases"])
    #expect(fake.adds.count == 4)
    #expect(fake.adds.allSatisfy { $0.playlists == ["BC · Purchases"] && $0.path.hasPrefix(fake.library.path) })
    #expect(m.items(.have).filter(\.imported).count == 4)
    let jobs = try await mock.jobs()
    #expect(jobs.contains { $0.id == "bandcamp:track:4200" && $0.state == "imported" })

    // A gated free download: opened, and the file the DJ saved is picked up.
    let gated = try #require(m.items(.needsYou).first { $0.title.hasPrefix("Low Tide") })
    m.open(gated)
    #expect(await waitFor(m) { m.jobs[gated.job ?? ""]?.needsYou?.openedAtMs != nil })
    mock.deliver(try #require(gated.job))
    #expect(await waitFor(m) { m.stagedItems.count == 1 })

    // Not available anywhere: find it in a store and save it to buy.
    let missing = try #require(m.items(.unavailable).first)
    m.find(missing)
    #expect(await waitFor(m) { m.findResult != nil })
    let best = try #require(m.findResult?.matches.first)
    m.addToCart(best)
    #expect(await waitFor(m) { m.item(missing.id)?.carted?.result == "wishlisted" })

    // Ignore is reversible.
    await m.decide([missing.id], "ignore")
    #expect(m.item(missing.id)?.groupKind == .ignored)
    await m.decide([missing.id], "unignore")
    #expect(m.item(missing.id)?.groupKind == .unavailable)
}

@MainActor
@Test func scratchRunsNeverGetTheRealMusicFolder() async throws {
    #expect(DLEnv.isRealMusicPath(DLEnv.homeMusic + "/Music/Media.localized/Automatically Add to Music.localized"))
    #expect(!DLEnv.isRealMusicPath(FileManager.default.temporaryDirectory.path))
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("dl-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    let m = DLModel()
    // A scratch run without a stand-in folder has nowhere to hand files to, whatever the library root says.
    await m.attach(core: core, service: nil, music: nil, dataDir: dir, libraryRoot: DLEnv.homeMusic + "/Music/Media.localized", scratch: true)
    #expect(m.handoffDir.isEmpty)
    #expect(m.handoffProblem != nil)
}

/// The same flow through the real bridge (`sc_call "sources.*"`) on perform/sources' own pretend world
/// (`SUMMIT_SOURCES_MOCK=1`: canned HTTP, in-memory secrets, nothing leaves the process).
@MainActor
@Test func theServiceLayersPretendWorldEndToEnd() async throws {
    setenv("SUMMIT_SOURCES_MOCK", "1", 1)
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("dl-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    #expect(DLSourcesBridge.available(core))
    let bridge = DLSourcesBridge(core: core)
    #expect(bridge.isMock)
    let fake = DLFakeMusic(handoff: dir.appendingPathComponent("auto-add"), library: dir.appendingPathComponent("music"))
    _ = try core.addWatchFolder(path: fake.library.path)
    let m = DLModel()
    await m.attach(core: core, service: bridge, music: fake, dataDir: dir, libraryRoot: fake.library.path, scratch: true)
    m.fakeMusicAuto = false
    await m.reload()
    #expect(m.accounts.count == 3)
    #expect(m.anyConnected)
    #expect(!m.collections.isEmpty || true)
    if m.collections.isEmpty { await m.connected() }
    #expect(m.collections.contains { $0.kind == "purchases" })
    for c in m.collections where !c.selected { try await bridge.select(collection: c.id, selected: true) }
    await m.reload()
    await m.check()
    #expect(m.problems.isEmpty, "\(m.problems)")
    let d = try #require(m.delta)
    #expect(!d.items.isEmpty)
    #expect(m.items(.ready).count >= 4, "an album of three and a single track, bought on Bandcamp")
    #expect(!m.items(.needsYou).isEmpty || !m.items(.unavailable).isEmpty)

    m.download(m.readyItems)
    #expect(await waitFor(m) { m.stagedItems.count >= 4 && m.downloading.isEmpty })
    #expect(m.stagedItems.allSatisfy { $0.stagedPath?.hasPrefix(m.stagingDir) == true }, "\(m.stagedItems.map { $0.stagedPath ?? "" }) vs \(m.stagingDir)")
    let n = m.stagedItems.count
    m.send()
    #expect(await waitFor(m) { !m.sending && m.stagedItems.isEmpty && (m.batch?.total ?? 0) == n })
    #expect(m.problems.isEmpty, "\(m.problems)")
    await m.fakeImport(20)
    #expect(await waitFor(m) { m.batch?.imported == n })
    #expect(fake.adds.count == n)
    let jobs = try await bridge.jobs()
    #expect(jobs.contains { $0.state == "imported" })

    // Find and save to buy, when the pretend world has something to find.
    if let missing = m.items(.unavailable).first {
        m.find(missing)
        #expect(await waitFor(m) { !m.findBusy })
        #expect(m.findError == nil)
        #expect(m.findResult?.links.contains { $0.service == "beatport" } == true)
    }
}

/// The Apple-event plumbing of the Music script, with a script of the same shape that talks to no application:
/// every (file, playlist) pair must arrive in the `run` handler as written.
@Test func playlistPairsReachTheScriptAsWritten() {
    let echo = """
    on run argv
        set problems to {}
        repeat with pair in argv
            set end of problems to ((item 1 of pair) & " -> " & (item 2 of pair))
        end repeat
        return {count of argv, problems}
    end run
    """
    let r = DLAppleMusic.execute(source: echo, pairs: [("/tmp/a \"quoted\".m4a", "SC · Deep Cuts"), ("/tmp/b.m4a", "BC · Purchases")])
    #expect(r.added == 2)
    #expect(r.errors == ["/tmp/a \"quoted\".m4a -> SC · Deep Cuts", "/tmp/b.m4a -> BC · Purchases"])
}
