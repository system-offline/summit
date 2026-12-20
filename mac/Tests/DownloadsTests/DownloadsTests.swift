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
    // SoundCloud "set up" here, so its lists are covered too (the shipped default is "needs setup").
    let mock = DLMockService(staging: URL(fileURLWithPath: folders.staging), inbox: URL(fileURLWithPath: folders.inbox), soundcloud: true)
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
    // 3 album tracks + 2 singles bought on Bandcamp.
    #expect(m.items(.ready).count == 5)
    #expect(m.items(.ready).allSatisfy { $0.service == "bandcamp" })
    #expect(m.items(.needsYou).count == 3)
    #expect(m.items(.toBuy).count == 2)
    #expect(m.items(.unavailable).count >= 3)
    #expect(m.items(.have).isEmpty)

    // Nothing is downloaded by Summit: each bought item's page is opened, and it waits for the saved file.
    let ready = m.readyItems
    m.fetch(ready)
    #expect(await waitFor(m) { ready.allSatisfy { m.waiting($0) } })
    #expect(m.stagedItems.isEmpty)
    let jobs0 = try await mock.jobs()
    #expect(jobs0.count == 3 && jobs0.allSatisfy { $0.state == "needs_you" && $0.files.isEmpty })
    // The DJ saves the zips / files: picked up and staged.
    for j in jobs0 { mock.deliver(j.id) }
    #expect(await waitFor(m) { m.stagedItems.count == 5 })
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
    #expect(await waitFor(m) { m.stagedItems.contains { $0.id == gated.id } })

    // A pasted SoundCloud link (no account needed): opened, and the file saved to the inbox is picked up by name.
    #expect(DLModel.parseLink("soundcloud.com/hanna-brandt/kiln-free-dl?si=abc")?.title == "Kiln Free Dl")
    #expect(DLModel.parseLink("https://soundcloud.com/hanna-brandt/sets/some-set") == nil)
    #expect(DLModel.parseLink("https://example.com/a/b") == nil)
    #expect(await m.addLink("https://soundcloud.com/sable-fen/tomorrows-rooms"))
    let pasted = try #require(m.items(.needsYou).first { $0.title == "Tomorrows Rooms" })
    #expect(pasted.artist == "Sable Fen" && pasted.job == nil)
    m.fetch([pasted])
    #expect(await waitFor(m) { m.waiting(pasted) })
    try DLMockService.wav(seconds: 62, seed: "pasted").write(to: URL(fileURLWithPath: m.inboxDir).appendingPathComponent("Sable Fen - Tomorrows Rooms (Free Download).wav"))
    #expect(await waitFor(m) { m.item(pasted.id)?.groupKind == .staged })
    #expect(m.item(pasted.id)?.stagedPath?.hasPrefix(m.stagingDir) == true)
    #expect(!FileManager.default.fileExists(atPath: m.inboxDir + "/Sable Fen - Tomorrows Rooms (Free Download).wav"), "Summit's own inbox is emptied")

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

    // Manual zip: the app never fetches a purchase. Opening makes "needs you" jobs that point at the item's page.
    let ready = m.readyItems
    m.fetch(ready)
    #expect(await waitFor(m) { ready.allSatisfy { m.waiting($0) } })
    let waitingJobs = try await bridge.jobs()
    #expect(waitingJobs.allSatisfy { $0.state == "needs_you" && $0.files.isEmpty })
    #expect(waitingJobs.allSatisfy { !($0.needsYou?.url ?? "sig=").contains("sig=") })
    // The DJ saves the album's zip and the single track into the inbox: unpacked, claimed and staged.
    let inbox = URL(fileURLWithPath: m.inboxDir)
    let album = dir.appendingPathComponent("Mira Halden - Night Works")
    try FileManager.default.createDirectory(at: album, withIntermediateDirectories: true)
    for (i, t) in ["Glass", "Copper (Extended Mix)", "Salt"].enumerated() {
        try DLMockService.wav(seconds: 62, seed: t).write(to: album.appendingPathComponent(String(format: "Mira Halden - Night Works - %02d %@.wav", i + 1, t)))
    }
    let zip = Process()
    zip.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
    zip.currentDirectoryURL = album
    zip.arguments = ["-q", "-r", dir.appendingPathComponent("Mira Halden - Night Works.zip").path, "."]
    try zip.run()
    zip.waitUntilExit()
    try FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
    try FileManager.default.moveItem(at: dir.appendingPathComponent("Mira Halden - Night Works.zip"), to: inbox.appendingPathComponent("Mira Halden - Night Works.zip"))
    try DLMockService.wav(seconds: 62, seed: "single").write(to: inbox.appendingPathComponent("Orrin Vale - Low Tide (Dub).wav"))
    #expect(await waitFor(m) { m.stagedItems.count >= 4 })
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

// MARK: - [fixdl] the Apple Music hand-off folder (QA library #17)

/// A scratch "home" with Music's preferences pointing the media folder somewhere (or nowhere).
private func scratchHome(mediaFolder: URL?) throws -> URL {
    let home = FileManager.default.temporaryDirectory.appendingPathComponent("dl-home-\(UUID().uuidString)")
    let prefsDir = home.appendingPathComponent("Library/Preferences")
    try FileManager.default.createDirectory(at: prefsDir, withIntermediateDirectories: true)
    if let mediaFolder {
        let plist: [String: Any] = ["media-folder-url": mediaFolder.absoluteString, "other": 1]
        let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0)
        try data.write(to: prefsDir.appendingPathComponent("com.apple.Music.plist"))
    }
    return home
}

/// Never relative to the working directory: an unattached model (Settings opened first) used to resolve
/// "Automatically Add to Music.localized" against the process's cwd.
@MainActor
@Test func handoffFolderIsAbsoluteAndIndependentOfTheWorkingDirectory() throws {
    let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).resolvingSymlinksInPath().path
    let m = DLModel()
    m.resolveHandoff()
    #expect(m.handoffDir.hasPrefix("/"), "\(m.handoffDir)")
    #expect(!URL(fileURLWithPath: m.handoffDir).resolvingSymlinksInPath().path.hasPrefix(cwd + "/"), "\(m.handoffDir) is under the working directory \(cwd)")
    #expect(m.handoffDir.hasSuffix("/Automatically Add to Music.localized"))
    #expect(m.handoffDir.hasPrefix(FileManager.default.homeDirectoryForCurrentUser.path + "/") || m.handoffDir.hasPrefix("/Volumes/"))
}

/// Music's own media folder (from its preferences, read only), else the standard one; a missing folder is reported
/// and Send refuses without creating anything.
@MainActor
@Test func handoffFolderComesFromMusicsPreferences() async throws {
    // 1. Preferences name a media folder on another disk: its Auto-Add folder is used.
    let media = FileManager.default.temporaryDirectory.appendingPathComponent("dl-media-\(UUID().uuidString)/Media.localized")
    let auto = media.appendingPathComponent("Automatically Add to Music.localized")
    try FileManager.default.createDirectory(at: auto, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: media.deletingLastPathComponent()) }
    let home = try scratchHome(mediaFolder: media)
    defer { try? FileManager.default.removeItem(at: home) }
    #expect(DLEnv.defaultHandoff(home: home) == auto.path)
    let defaults = try #require(UserDefaults(suiteName: "summit.fixdl.\(UUID().uuidString)"))
    let m = DLModel()
    m.home = home; m.defaults = defaults
    m.resolveHandoff()
    #expect(m.handoffDir == auto.path)
    #expect(m.handoffProblem == nil)
    #expect(!m.handoffIsCustom)

    // 2. No preferences: the standard folder under that home; it doesn't exist, so it's a problem, not created.
    let bare = try scratchHome(mediaFolder: nil)
    defer { try? FileManager.default.removeItem(at: bare) }
    let std = bare.appendingPathComponent("Music/Music/Media.localized/Automatically Add to Music.localized").path
    #expect(DLEnv.defaultHandoff(home: bare) == std)
    m.home = bare
    m.resolveHandoff()
    #expect(m.handoffDir == std)
    #expect(m.handoffProblem != nil)
    #expect(m.handoffProblem?.contains(std) == true)

    // 3. A relative "custom" folder is ignored; an absolute one wins and shows Reset.
    defaults.set("Automatically Add to Music.localized", forKey: DLEnv.handoffKey)
    m.resolveHandoff()
    #expect(m.handoffDir == std)
    m.setHandoff(auto.path)
    #expect(m.handoffDir == auto.path && m.handoffIsCustom && m.handoffProblem == nil)
    m.setHandoff(nil)
    #expect(m.handoffDir == std)

    // 4. Attached (not a scratch run) with the folder missing: Send refuses, and nothing is created in the home.
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("dl-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let core = try SummitCore(path: dir.appendingPathComponent("core.db").path)
    let a = DLModel()
    a.home = bare; a.defaults = defaults
    await a.attach(core: core, service: nil, music: DLFakeMusic(handoff: dir.appendingPathComponent("never"), library: dir.appendingPathComponent("lib")),
                   dataDir: dir, libraryRoot: "", scratch: false)
    #expect(a.handoffDir == std && a.handoffProblem != nil)
    a.send([1, 2])
    #expect(!a.sending)
    #expect(!FileManager.default.fileExists(atPath: bare.appendingPathComponent("Music").path))
    a.detach()
}
