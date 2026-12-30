import AVFoundation
import Foundation
import MediaPlayer
import Observation

/// Playback position, split from PlayerStore so only the scrubber / time labels re-render ~10×/s.
@MainActor @Observable
public final class PlayerClock {
    /// Seconds into the current track.
    public internal(set) var time: Double = 0
    /// Seconds buffered/loaded (for streamed files); equals duration for local files.
    public internal(set) var duration: Double = 0
    public var progress: Double { duration > 0 ? min(max(time / duration, 0), 1) : 0 }
    public init() {}
}

/// The app's own music player for normal listening (not Perform). Plays the library's files directly from disk
/// (read only) and falls back to the service's `/audio/{id}`. Queue, next/previous, seek, volume, likes, play counts
/// reported to `/api/plays` (30 s heard, or half a short track, like the web app), media keys / Now Playing.
@MainActor @Observable
public final class PlayerStore {
    public private(set) var queue: [String] = []
    /// Position in `queue` of the current track.
    public private(set) var position: Int?
    public private(set) var isPlaying = false
    /// True while a track is opening / buffering.
    public private(set) var isLoading = false
    /// Where the current track is played from (a file path or the server URL), for the "why" view.
    public private(set) var source: String?
    public private(set) var lastError: String?
    /// Where the queue came from ("Liked", "Shuffled · Gig", "Audition"), shown in the player bar.
    public private(set) var queueLabel: String?
    public var volume: Double = PlayerStore.prefs.object(forKey: "player.volume") as? Double
        ?? UserDefaults.standard.object(forKey: "player.volume") as? Double ?? 0.8 {
        didSet {
            applyVolume()
            PlayerStore.prefs.set(volume, forKey: "player.volume")
        }
    }
    /// Matches Perform's headroom pad and -11 LUFS auto-gain so Library and Perform play at the same level.
    @ObservationIgnored public var headroomDb: Double = -6.0 { didSet { if headroomDb != oldValue { applyVolume() } } }
    @ObservationIgnored public var autoGain: Bool = true { didSet { if autoGain != oldValue { applyVolume() } } }
    @ObservationIgnored private var trackGainDb: Double = 0.0
    @ObservationIgnored private var lufsCache: [String: Double] = [:]

    private func applyVolume() {
        let clamped = min(max(volume, 0), 1)
        let taper = clamped * clamped
        let db = headroomDb + (autoGain ? trackGainDb : 0.0)
        let gain = taper * pow(10.0, db / 20.0)
        player.volume = Float(min(max(gain, 0.0), 1.0))
    }

    private static func autoGainDb(lufs: Double?, truePeakDb: Double?) -> Double {
        guard let lufs, lufs.isFinite else { return 0.0 }
        var db = min(max(-11.0 - lufs, -12.0), 6.0)
        if let peak = truePeakDb, peak.isFinite, peak + db > -1.0 {
            db = min(db, -1.0 - peak)
        }
        return db
    }
    /// [akshell] The volume is written on every fader step: the FastPrefs suite, not `UserDefaults.standard` (a
    /// standard write re-evaluates every @AppStorage view in the app). The old standard value is read once.
    nonisolated(unsafe) static let prefs = UserDefaults(suiteName: (Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName) + ".fastprefs") ?? .standard
    public let clock = PlayerClock()

    @ObservationIgnored let api: APIClient
    @ObservationIgnored let library: LibraryStore
    @ObservationIgnored let toasts: ToastCenter?
    @ObservationIgnored let player = AVPlayer()
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var endObserver: NSObjectProtocol?
    @ObservationIgnored private var brokeObserver: NSObjectProtocol?
    /// Songs in a row that didn't play: after a few (an unplugged drive) the player stops instead of running through the queue.
    @ObservationIgnored private var failedInRow = 0
    @ObservationIgnored private var statusObservation: NSKeyValueObservation?
    @ObservationIgnored private var paths: [String: String] = [:]
    @ObservationIgnored private var heard = (id: "", secs: 0.0, last: 0.0, sent: false)
    @ObservationIgnored private var loadToken = 0
    /// [sw-bugs] The track being loaded starts when it's ready; Pause or Stop meanwhile takes that back.
    @ObservationIgnored private var playWhenLoaded = false
    /// Set false in tests / snapshots to keep the system Now Playing untouched.
    @ObservationIgnored public var publishesNowPlaying = true
    /// Silences the output without touching the saved volume (UI tests).
    public var outputMuted: Bool {
        get { player.isMuted }
        set { player.isMuted = newValue }
    }

    /// [audioout] The CoreAudio device the player plays on (nil = the system default). AVPlayer plays
    /// stereo on the device's channels 1–2 only (no channel map). UI tests keep the default.
    @ObservationIgnored public private(set) var outputDeviceUID: String?
    public func setOutputDevice(uid: String?) {
        guard uid != outputDeviceUID else { return }
        outputDeviceUID = uid
        if Self.simulated { return }
        player.audioOutputDeviceUniqueID = uid
    }

    public init(api: APIClient, library: LibraryStore, toasts: ToastCenter? = nil) {
        self.api = api
        self.library = library
        self.toasts = toasts
        applyVolume()
        // [int] UI QA (hidden test windows) never makes a sound: the normal player is muted for the whole process.
        if ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil { player.isMuted = true }
        player.automaticallyWaitsToMinimizeStalling = false
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 10), queue: .main) { [weak self] t in
            MainActor.assumeIsolated { self?.tick(t.seconds) }
        }
        endObserver = NotificationCenter.default.addObserver(forName: AVPlayerItem.didPlayToEndTimeNotification, object: nil, queue: .main) { [weak self] n in
            let obj = n.object.map { ObjectIdentifier($0 as AnyObject) }
            MainActor.assumeIsolated {
                guard let self, let cur = self.player.currentItem, obj == ObjectIdentifier(cur) else { return }
                self.next(auto: true)
            }
        }
        brokeObserver = NotificationCenter.default.addObserver(forName: AVPlayerItem.failedToPlayToEndTimeNotification, object: nil, queue: .main) { [weak self] n in
            let obj = n.object.map { ObjectIdentifier($0 as AnyObject) }
            MainActor.assumeIsolated {
                guard let self, let cur = self.player.currentItem, obj == ObjectIdentifier(cur) else { return }
                self.couldntPlay()
            }
        }
        statusObservation = player.observe(\.timeControlStatus, options: [.new]) { [weak self] p, _ in
            let status = p.timeControlStatus
            Task { @MainActor in
                guard let self else { return }
                if !Self.simulated { self.isPlaying = status != .paused }   // UI tests: simulated state (hwPlay / hwPause)
                self.isLoading = status == .waitingToPlayAtSpecifiedRate
                self.updateNowPlaying()
            }
        }
    }

    // MARK: state

    public var currentID: String? { position.flatMap { queue.indices.contains($0) ? queue[$0] : nil } }
    public var current: Track? { currentID.flatMap { library.track(id: $0) } }
    public var hasNext: Bool { (position ?? -1) + 1 < queue.count }
    public var hasPrevious: Bool { (position ?? 0) > 0 }
    /// Upcoming track ids after the current one.
    public var upNext: [String] { position.map { Array(queue.dropFirst($0 + 1)) } ?? queue }

    // MARK: control

    /// Play `ids` as the queue, starting at `start`. `label` names the list; `shuffle` plays a shuffled copy.
    public func play(ids: [String], startAt start: Int = 0, label: String? = nil, shuffle: Bool = false) {
        guard !ids.isEmpty else { return }
        if shuffle {
            queue = ids.shuffled()
            queueLabel = label.map { "Shuffled · \($0)" } ?? "Shuffled"
            load(at: 0, autoplay: true)
            return
        }
        queue = ids
        queueLabel = label
        load(at: min(max(start, 0), ids.count - 1), autoplay: true)
    }

    /// Audition: play one track from its `audition` point (the interesting part), as a one-track queue.
    public func audition(_ id: String) {
        queue = [id]
        queueLabel = "Audition"
        load(at: 0, autoplay: true, from: library.track(id: id)?.audition ?? 0)
    }

    /// Play one track; keeps the queue if it's in it, else plays it alone.
    public func play(id: String) {
        if let k = queue.firstIndex(of: id) { load(at: k, autoplay: true) } else { play(ids: [id], label: nil) }
    }

    /// Insert after the current track.
    public func playNext(_ ids: [String]) {
        let at = (position ?? -1) + 1
        queue.insert(contentsOf: ids, at: min(at, queue.count))
        if position == nil { load(at: 0, autoplay: true) }
    }

    /// Append to the end of the queue.
    public func addToQueue(_ ids: [String]) {
        queue.append(contentsOf: ids)
        if position == nil { load(at: 0, autoplay: true) }
    }

    public func removeFromQueue(at offsets: IndexSet) {
        guard let p = position else { for k in offsets.sorted(by: >) where queue.indices.contains(k) { queue.remove(at: k) }; return }
        let before = offsets.filter { $0 < p }.count
        let removingCurrent = offsets.contains(p)
        for k in offsets.sorted(by: >) where queue.indices.contains(k) { queue.remove(at: k) }
        position = queue.isEmpty ? nil : min(p - before, queue.count - 1)
        if removingCurrent, let np = position { load(at: np, autoplay: isPlaying) } else if queue.isEmpty { stop() }
    }

    public func toggle() {
        if position == nil { if !queue.isEmpty { load(at: 0, autoplay: true) }; return }
        if !isPlaying { hwPlay() } else { hwPause() }
    }
    public func pause() { hwPause() }
    public func resume() { if position != nil { hwPlay() } }

    /// UI tests (SUMMIT_UIQA) never start the audio hardware: even a muted AVPlayer opens the output device, and
    /// opening or closing it can pop on the user's speakers. Playback state is simulated there instead.
    static let simulated = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil
    /// Asked before every start of the sound. True: something else has the speakers (Perform's decks), stay quiet.
    /// (Pausing after the start let a moment of the track into the mix.)
    @ObservationIgnored public var heldBack: () -> Bool = { false }
    private func hwPlay() {
        guard !heldBack() else { playWhenLoaded = false; isLoading = false; return }
        playWhenLoaded = true; if Self.simulated { isPlaying = true } else { player.play() }
    }
    private func hwPause() { playWhenLoaded = false; player.pause(); if Self.simulated { isPlaying = false } }

    public func stop() {
        hwPause()
        loadToken += 1   // [sw-bugs] a load under way must not start playing with nothing in the queue
        isLoading = false
        player.replaceCurrentItem(with: nil)
        position = nil
        clock.time = 0; clock.duration = 0
        updateNowPlaying()
    }

    public func next(auto: Bool = false) {
        guard let p = position else { return }
        if p + 1 < queue.count { load(at: p + 1, autoplay: true) } else if auto { hwPause(); seek(to: 0) }
    }

    /// Restart the track if more than 3 s in, else go to the previous one.
    public func previous() {
        guard let p = position else { return }
        if clock.time > 3 || p == 0 { seek(to: 0) } else { load(at: p - 1, autoplay: true) }
    }

    public func seek(to seconds: Double) {
        let t = max(0, min(seconds, clock.duration > 0 ? clock.duration - 0.05 : seconds))
        clock.time = t
        heard.last = t
        player.seek(to: CMTime(seconds: t, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        updateNowPlaying()
    }

    public func seek(fraction: Double) { seek(to: fraction * clock.duration) }
    public func skip(_ seconds: Double) { seek(to: clock.time + seconds) }

    // MARK: loading

    private func load(at index: Int, autoplay: Bool, from offset: Double = 0) {
        guard queue.indices.contains(index) else { return }
        position = index
        let id = queue[index]
        loadToken += 1
        let token = loadToken
        isLoading = true
        playWhenLoaded = autoplay
        lastError = nil
        clock.time = 0
        clock.duration = Double(library.track(id: id)?.dur ?? 0)
        heard = (id, 0, 0, false)
        trackGainDb = lufsCache[id] ?? 0.0
        applyVolume()
        Task {
            if lufsCache[id] == nil, let info = try? await api.performTrack(id) {
                let db = Self.autoGainDb(lufs: info.lufs, truePeakDb: info.truePeakDb)
                lufsCache[id] = db
                if token == self.loadToken {
                    self.trackGainDb = db
                    self.applyVolume()
                }
            }
            let url = await resolve(id)
            guard token == self.loadToken else { return }
            self.source = url.isFileURL ? url.path : url.absoluteString
            let asset = AVURLAsset(url: url)
            if !Self.simulated, (try? await asset.load(.isPlayable)) != true {
                if token == self.loadToken { self.couldntPlay() }
                return
            }
            guard token == self.loadToken else { return }
            let item = AVPlayerItem(asset: asset)
            self.player.replaceCurrentItem(with: item)
            if offset > 0 {
                await self.player.seek(to: CMTime(seconds: offset, preferredTimescale: 600))
                guard token == self.loadToken else { return }   // [sw-bugs] another track was picked meanwhile
                self.clock.time = offset
                self.heard.last = offset
            }
            if self.playWhenLoaded { self.hwPlay() } else { self.isLoading = false }
            self.updateNowPlaying()
            if let d = try? await item.asset.load(.duration), token == self.loadToken, d.seconds.isFinite, d.seconds > 0 {
                self.clock.duration = d.seconds
                self.updateNowPlaying()
            }
        }
    }

    /// The current song is missing or can't be read: say so and go on with the next one.
    private func couldntPlay() {
        guard let p = position, let id = currentID else { return }
        let name = library.track(id: id)?.title ?? id
        let missing = paths[id].map { !FileManager.default.fileExists(atPath: $0) } ?? true
        let m = missing ? T("player.missing", "“{t}” can’t play: its file isn’t there (moved, deleted, or its drive isn’t connected).", ["t": name])
                        : T("player.unreadable", "“{t}” can’t play: its file can’t be read.", ["t": name])
        failedInRow += 1
        let wanted = playWhenLoaded || isPlaying
        let goOn = wanted && failedInRow < 3 && p + 1 < queue.count
        if !goOn {
            hwPause()
            player.replaceCurrentItem(with: nil)
            isLoading = false
            updateNowPlaying()
        }
        lastError = m
        toasts?.error(goOn || failedInRow < 3 ? m : m + " " + T("player.stopped", "Playback stopped after 3 songs in a row."))
        if goOn { load(at: p + 1, autoplay: true); lastError = m } else { failedInRow = 0 }
    }

    /// UI tests: play `path` for track `id` (no server lookup).
    public func useFileForTesting(_ path: String, id: String) { paths[id] = path }

    /// The local file when it's readable (fast, no server), else the service's /audio stream.
    func resolve(_ id: String) async -> URL {
        if let p = paths[id], FileManager.default.isReadableFile(atPath: p) { return URL(fileURLWithPath: p) }
        if let k = library.index(of: id), let info = try? await api.trackInfo(index: k), let f = info.track.file {
            paths[id] = f
            if FileManager.default.isReadableFile(atPath: f) { return URL(fileURLWithPath: f) }
        }
        return api.audioURL(id)
    }

    private func tick(_ t: Double) {
        guard t.isFinite else { return }
        clock.time = t
        if isPlaying, t > 0 { failedInRow = 0 }
        // A play counts once 30 s have been heard (half a shorter track); seeking doesn't add up.
        let d = t - heard.last
        heard.last = t
        guard isPlaying, !heard.sent, d > 0, d <= 1.5, let id = currentID, id == heard.id else { return }
        heard.secs += d
        let need = min(30, (clock.duration > 0 ? clock.duration : 60) / 2)
        if heard.secs >= need {
            heard.sent = true
            let secs = heard.secs
            Task { [api] in try? await api.reportPlay(id: id, secs: secs) }
        }
    }

    // MARK: Now Playing & media keys

    @ObservationIgnored private var remoteReady = false

    private func updateNowPlaying() {
        guard publishesNowPlaying else { return }
        if !remoteReady { setupRemote() }
        let center = MPNowPlayingInfoCenter.default()
        guard let t = current else { center.nowPlayingInfo = nil; center.playbackState = .stopped; return }
        center.nowPlayingInfo = [
            MPMediaItemPropertyTitle: t.title, MPMediaItemPropertyArtist: t.artist, MPMediaItemPropertyAlbumTitle: t.album,
            MPMediaItemPropertyPlaybackDuration: clock.duration, MPNowPlayingInfoPropertyElapsedPlaybackTime: clock.time,
            MPNowPlayingInfoPropertyPlaybackRate: isPlaying ? 1.0 : 0.0,
        ]
        center.playbackState = isPlaying ? .playing : .paused
    }

    private func setupRemote() {
        remoteReady = true
        let c = MPRemoteCommandCenter.shared()
        func on(_ cmd: MPRemoteCommand, _ f: @escaping @MainActor (PlayerStore) -> Void) {
            cmd.addTarget { [weak self] _ in
                MainActor.assumeIsolated { if let self { f(self) } }
                return .success
            }
        }
        on(c.togglePlayPauseCommand) { $0.toggle() }
        on(c.playCommand) { $0.resume() }
        on(c.pauseCommand) { $0.pause() }
        on(c.nextTrackCommand) { $0.next() }
        on(c.previousTrackCommand) { $0.previous() }
        c.changePlaybackPositionCommand.addTarget { [weak self] e in
            guard let e = e as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            let t = e.positionTime
            MainActor.assumeIsolated { self?.seek(to: t) }
            return .success
        }
    }
}
