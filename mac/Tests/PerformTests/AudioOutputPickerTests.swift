import AppKit
import Foundation
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// [audioout] The Audio output picker's model with a fake device list: picking a controller pre-fills its
/// pairs, auto-switch on plug-in (with Undo), the menu's items, the status line, the normal player's device.
/// No engine, no audio device: the model is never attached to one, and prefs are a scratch suite.
@MainActor @Suite(.serialized) struct AudioOutputPickerTests {
    static let mac = OutputDeviceEntry(uid: "BuiltInSpeakerDevice", name: "MacBook Pro Speakers", channels: 2, isDefault: true)
    static let flx = OutputDeviceEntry(uid: "AppleUSBAudioEngine:Pioneer:DDJ-FLX10:1", name: "DDJ-FLX10", channels: 4,
                                       controller: .init(master: 0, phones: 2))
    static let iface = OutputDeviceEntry(uid: "iface-8", name: "Studio Interface", channels: 8)

    static let suite = "summit.test.audioOutput"
    static func scratch() -> UserDefaults {
        let d = UserDefaults(suiteName: suite)!
        d.removePersistentDomain(forName: suite)
        return d
    }

    /// [audit] A dynamic track's gain goes past what its peaks allow: the trim's help and the ledger say by how much.
    @Test func gainLeaningOnTheLimiterIsSaid() throws {
        #expect(PerfS.trimHelp(0, lean: 0) == PerfS.trimHelp(0))
        #expect(PerfS.trimHelp(0, lean: 2.5).hasSuffix("2.5 dB of its gain leans on the limiter, which takes its loudest peaks."))
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        func deck(_ lean: String) throws -> FidelityDeck {
            try d.decode(FidelityDeck.self, from: Data(#"{"deck":0,"loaded":true,"level":"info","items":[],"file_rate":44100,"tp_10s":-3.0,"tp_60s":-2.0\#(lean)}"#.utf8))
        }
        #expect(FidS.channelPeak(try deck(#","lean_db":2.5"#)).hasSuffix("2.5 dB of this track's gain leans on the limiter"))
        #expect(!FidS.channelPeak(try deck(#","lean_db":0.0"#)).contains("limiter"))
        #expect(!FidS.channelPeak(try deck("")).contains("limiter"))
    }

    /// [audit] The picked controller's rate is kept with the pick (for a start before it is plugged in); a new engine
    /// is worth it only when it would run at the output's rate; the popover says when the sound is converted.
    @Test func outputRateIsRememberedAndConversionIsSaid() {
        let prefs = Self.scratch()
        let m = AudioOutputModel(prefs: prefs)
        #expect(m.rememberedRate == 0)
        var o = PerformOutputInfo(device: "DDJ-FLX10", sampleRate: 48000, deviceSampleRate: 44100, resampling: true, uid: Self.flx.uid)
        m.rememberRate(o)
        #expect(m.rememberedRate == 0, "the system default is picked: nothing to remember")
        m.choose(Self.flx)
        o.fallback = "DDJ-FLX10 isn't connected"; o.uid = Self.mac.uid
        m.rememberRate(o)
        #expect(m.rememberedRate == 0, "another device plays for it")
        o.fallback = nil; o.uid = Self.flx.uid
        m.rememberRate(o)
        #expect(m.rememberedRate == 44100)
        let again = AudioOutputModel(prefs: prefs)
        #expect(again.rememberedRate == 44100)
        again.choose(Self.iface)
        #expect(again.rememberedRate == 0)

        #expect(AudioOutputLogic.betterRate(engine: 48000, device: 44100, resampling: true, fallback: nil) == 44100)
        #expect(AudioOutputLogic.betterRate(engine: 48000, device: 48000, resampling: false, fallback: nil) == nil)
        #expect(AudioOutputLogic.betterRate(engine: 48000, device: 16000, resampling: true, fallback: nil) == nil, "the engine doesn't run at 16 kHz")
        #expect(AudioOutputLogic.betterRate(engine: 44100, device: 48000, resampling: true, fallback: "x") == nil, "the picked device is still missing")
        #expect(AudioOutS.converting(engine: 48000, device: 44100, soon: false) == "Summit runs at 48 kHz and this output at 44.1 kHz, so the sound is converted on the way out.")
        #expect(AudioOutS.converting(engine: 48000, device: 44100, soon: true).hasSuffix("It changes over by itself once the decks are empty and nothing is recording."))
    }

    /// [audit] A new engine in place of the running one when nothing is loaded: audio stays on, nothing is said.
    @Test func anIdleEngineIsSwappedQuietly() {
        guard PerformModel.nullOutput else { return }   // (never a real device)
        let m = PerformModel()
        defer { m.stopAudio(); AudioOutputModel.shared.engine = PerformModel.shared.engine }
        m.startAudio()
        guard let first = m.engine else { Issue.record("no engine"); return }
        #expect(m.idleForNewEngine)
        // Same rate, a missing pick, a rate the engine can't run at: left alone.
        m.matchOutputRateIfIdle(PerformOutputInfo(sampleRate: 48000, deviceSampleRate: 48000, resampling: false))
        m.matchOutputRateIfIdle(PerformOutputInfo(sampleRate: 48000, deviceSampleRate: 16000, resampling: true))
        #expect(m.engine === first)
        // A fader and a knob set before the first track are still there afterwards.
        _ = first.trySend(.volume(deck: 1, value: 0.25))
        _ = first.trySend(.eq(deck: 0, band: .low, value: 0.1))
        let t0 = Date()
        while first.snapshot().deck(1).volume != 0.25, Date().timeIntervalSince(t0) < 2 { RunLoop.current.run(until: Date().addingTimeInterval(0.01)) }
        let o = PerformOutputInfo(sampleRate: 48000, deviceSampleRate: 44100, resampling: true, uid: Self.flx.uid)
        m.matchOutputRateIfIdle(o)
        #expect(m.engine != nil && m.engine !== first && m.audioOn)
        if let e = m.engine {
            let t1 = Date()
            while e.snapshot().deck(1).volume != 0.25, Date().timeIntervalSince(t1) < 2 { RunLoop.current.run(until: Date().addingTimeInterval(0.01)) }
            #expect(e.snapshot().deck(1).volume == 0.25 && e.snapshot().deck(0).eqLow == 0.1)
        }
        // Once for each output and rate.
        let second = m.engine
        m.matchOutputRateIfIdle(o)
        #expect(m.engine === second)
    }

    func model() -> (AudioOutputModel, ToastCenter) {
        let m = AudioOutputModel(prefs: Self.scratch())
        let t = ToastCenter()
        m.toasts = t
        return (m, t)
    }

    /// Limiter and automatic gain: both on until turned off, separately, and remembered.
    @Test func levelSettingsAreOnByDefaultAndRemembered() {
        let prefs = Self.scratch()
        let m = AudioOutputModel(prefs: prefs)
        #expect(m.limiter && m.autoGain)
        m.limiter = false
        let again = AudioOutputModel(prefs: prefs)
        #expect(!again.limiter && again.autoGain)
        #expect(!again.eqIsolator, "EQ knobs leave a little in unless asked not to")
        again.eqIsolator = true
        again.filterShape.width = 0.3
        #expect(AudioOutputModel(prefs: prefs).filterShape == .init(resonance: 0.9, width: 0.3, drive: 0.5))
        // The old start was saved as it was: the new one takes its place. Any other setting stays.
        prefs.set([0.4, 1, 0.1], forKey: "filterShape")
        #expect(AudioOutputModel(prefs: prefs).filterShape == .init())
        prefs.set([0.4, 1, 0.2], forKey: "filterShape")
        #expect(AudioOutputModel(prefs: prefs).filterShape == .init(resonance: 0.4, width: 1, drive: 0.2))
        #expect(AudioOutputModel(prefs: prefs).eqIsolator)
        #expect(PerfS.eqDB(0, isolator: false) == "−26 dB" && PerfS.eqDB(0, isolator: true) == "kill")
    }

    /// [audit] Headroom pad, crossfader curve/lag/reverse/disable, channel fader curve, and TRIM −∞..+9 dB taper.
    @Test func mixerCurveHeadroomAndTrimSettings() {
        let prefs = Self.scratch()
        let m = AudioOutputModel(prefs: prefs)
        #expect(m.headroomDb == -6.0)
        #expect(m.crossfaderCurve == "constant" && m.crossfaderCutLag == 0.02 && !m.crossfaderReverse && !m.crossfaderDisable)
        #expect(m.faderCurve == "smooth")
        m.headroomDb = -3.0
        m.crossfaderCurve = "sharp"
        m.crossfaderCutLag = 0.03
        m.crossfaderReverse = true
        m.crossfaderDisable = true
        m.faderCurve = "fast"
        let again = AudioOutputModel(prefs: prefs)
        #expect(again.headroomDb == -3.0)
        #expect(again.crossfaderCurve == "sharp" && again.crossfaderCutLag == 0.03 && again.crossfaderReverse && again.crossfaderDisable)
        #expect(again.faderCurve == "fast")

        #expect(PerfS.trimFromKnob(0.5) == 0.0)
        #expect(PerfS.trimFromKnob(1.0) == 9.0)
        #expect(PerfS.trimFromKnob(0.0) == -60.0)
        #expect(PerfS.trimReadout(autoDb: 0.0, knob: 0.0) == "−∞")
        #expect(PerfS.trimReadout(autoDb: 0.0, knob: 1.0) == "+9.0 dB")
        for v in [0.0, 0.05, 0.1, 0.25, 0.5, 0.75, 1.0] {
            #expect(abs(PerfS.trimToKnob(PerfS.trimFromKnob(v)) - v) < 1e-6)
        }
    }

    /// The master line names the limiter while it works, in dB.
    @Test func masterLineShowsGainReduction() throws {
        let j = #"{"level":"info","items":[],"tp_10s":-1.2,"tp_60s":-1.2,"overs_60s":0,"lufs_m":-9,"lufs_s":-9.5,"limiter_events_60s":3,"gr_db":2.34,"gr_db_60s":3.1,"engine_rate":48000,"meters_on":true}"#
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        var m = try d.decode(FidelityMaster.self, from: Data(j.utf8))
        #expect(m.grDb60s == 3.1)
        #expect(FidS.masterLine(m).contains("limiter −2.3 dB"))
        m.grDb = 0
        #expect(!FidS.masterLine(m).contains("limiter"))
    }

    @Test func pickingAControllerPrefillsItsPairs() {
        let (m, _) = model()
        m.devicesChanged([Self.mac, Self.flx], initial: true)
        #expect(m.choice == AudioOutputChoice())
        m.choose(Self.flx)
        #expect(m.choice.uid == Self.flx.uid && m.choice.mode == .controller)
        #expect(m.choice.pairs?.master == 0 && m.choice.pairs?.phones == 2)
        m.choose(Self.iface)
        #expect(m.choice.pairs?.master == 0 && m.choice.pairs?.phones == 2, "an unknown interface with room for both: the room never gets the headphone mix")
        m.choose(Self.mac)
        #expect(m.choice.mode == .stereo && m.choice.pairs == nil, "two outputs: the headphone mix")
        m.setPairs(master: 4, phones: 6)
        #expect(m.choice.mode == .controller && m.choice.master == 4 && m.choice.phones == 6)
        m.choose(nil)
        #expect(m.choice.uid == nil && m.choice.pairs == nil)
    }

    @Test func choiceIsRemembered() {
        let a = AudioOutputModel(prefs: Self.scratch())
        a.choose(Self.flx)
        a.autoSwitch = false
        a.playerSetting = AudioOutputModel.playerFollowsPerform
        let b = AudioOutputModel(prefs: UserDefaults(suiteName: Self.suite)!)
        #expect(b.choice == a.choice && !b.autoSwitch && b.playerSetting == AudioOutputModel.playerFollowsPerform)
    }

    /// [sync] SYNC matches the tempo only unless the user picks tempo and beat; the choice is kept and the engine gets it.
    @Test func syncMatchesTempoOnlyByDefaultIsRememberedAndReachesTheEngine() throws {
        let a = AudioOutputModel(prefs: Self.scratch())
        #expect(!a.syncBeat && a.syncBeatInEngine == nil)
        let e = try Engine(.null)
        a.attach(engine: e)
        #expect(a.syncBeatInEngine == false, "the engine starts with tempo and beat: it is told at the start")
        a.syncBeat = true
        #expect(a.syncBeatInEngine == true)
        let b = AudioOutputModel(prefs: UserDefaults(suiteName: Self.suite)!)
        #expect(b.syncBeat)
        b.syncBeat = false
        #expect(!AudioOutputModel(prefs: UserDefaults(suiteName: Self.suite)!).syncBeat)
        #expect(PerfS.syncHelp(beat: false).contains("matches this deck's tempo to the master. It does not move the track."))
        #expect(PerfS.syncHelp(beat: true).contains("tempo and beats"))
        #expect(SettingsIndexModel.rows.contains { $0.row == "row.syncMatches" && $0.title == "Sync matches" })
    }

    @Test func pluggingInAControllerSwitchesWithUndo() {
        let (m, t) = model()
        m.devicesChanged([Self.mac], initial: true)
        m.devicesChanged([Self.mac, Self.flx])
        #expect(m.choice.uid == Self.flx.uid && m.choice.mode == .controller)
        #expect(t.current?.message.contains("DDJ-FLX10") == true && t.current?.actionTitle != nil)
        #expect(t.current?.message.contains("master 1–2 · phones 3–4") == true, "\(t.current?.message ?? "")")
        t.runAction()   // Undo
        #expect(m.choice == AudioOutputChoice())
        // Already there at launch: no switch. Unplug + replug with auto-switch off: no switch.
        let (n, nt) = model()
        n.devicesChanged([Self.mac, Self.flx], initial: true)
        #expect(n.choice.uid == nil && nt.current == nil)
        n.autoSwitch = false
        n.devicesChanged([Self.mac])
        n.devicesChanged([Self.mac, Self.flx])
        #expect(n.choice.uid == nil)
        // Not a known controller: no switch.
        #expect(AudioOutputLogic.autoSwitchTarget(old: [Self.mac], new: [Self.mac, Self.iface], choice: AudioOutputChoice()) == nil)
    }

    /// Picking the device that is ticked already keeps its layout and pairs (and doesn't restart the sound).
    @Test func pickingTheTickedDeviceKeepsItsPairs() {
        let (m, _) = model()
        m.devicesChanged([Self.mac, Self.flx], initial: true)
        m.choose(Self.flx)
        m.setPairs(master: 2, phones: 0)
        let was = m.choice
        m.choose(Self.flx)
        #expect(m.choice == was)
        m.choose(nil)
        #expect(m.choice == AudioOutputChoice(), "the system default is another pick")
    }

    @Test func menuListsDevicesLayoutAndPairs() {
        let (m, _) = model()
        m.devicesChanged([Self.mac, Self.flx], initial: true)
        var titles = AudioOutputMenu.make(m).items.map(\.title)
        #expect(titles.contains("System default (MacBook Pro Speakers)"))
        #expect(titles.contains { $0.hasPrefix("DDJ-FLX10") })
        #expect(!titles.contains { $0.hasPrefix("Master on") }, "a stereo system default has no layout section")
        m.choose(Self.flx)
        let menu = AudioOutputMenu.make(m)
        titles = menu.items.map(\.title)
        #expect(titles.contains("Master on 1–2") && titles.contains("Phones on 3–4"))
        #expect(menu.items.first { $0.title.hasPrefix("DDJ-FLX10") }?.state == .on)
        let phones = menu.items.first { $0.title.hasPrefix("Phones on") }?.submenu?.items.map(\.title)
        #expect(phones == ["1–2", "3–4"])
        // Unplugged pick: still listed (disabled), so you can see what you chose.
        m.devicesChanged([Self.mac])
        #expect(AudioOutputMenu.make(m).items.contains { $0.title == "DDJ-FLX10 (not connected)" && !$0.isEnabled })
        m.playerSetting = Self.flx.uid
        #expect(AudioOutputMenu.make(m, player: true).items.contains { $0.title == "\(Self.flx.uid) (not connected)" && !$0.isEnabled && $0.state == .on })
        m.playerSetting = AudioOutputModel.playerFollowsPerform
        #expect(!AudioOutputMenu.make(m, player: true).items.contains { $0.title.contains("(not connected)") })
    }

    @Test func statusLineSaysWhatsLive() {
        #expect(AudioOutputLogic.status(device: "DDJ-FLX10", masterPair: 0, phonesPair: 2, fallback: nil) == "DDJ-FLX10 · master 1–2 · phones 3–4")
        #expect(AudioOutputLogic.status(device: "MacBook Pro Speakers", masterPair: nil, phonesPair: 0, fallback: nil) == "MacBook Pro Speakers")
        #expect(AudioOutputLogic.status(device: "MacBook Pro Speakers", masterPair: nil, phonesPair: 0, fallback: "DDJ-FLX10 isn't connected")?
            .contains("missing") == true)
        #expect(AudioOutputLogic.status(device: "MacBook Pro Speakers", masterPair: nil, phonesPair: 0,
                                        fallback: "DDJ-FLX10 won't open: playing on MacBook Pro Speakers until it does") == "picked device won't open · MacBook Pro Speakers", "the warning first: the header cuts the end off")
        #expect(AudioOutputLogic.status(device: "null", masterPair: nil, phonesPair: nil, fallback: nil) == nil)
        #expect(AudioOutputLogic.pairs(channels: 4) == [0, 2] && AudioOutputLogic.pairs(channels: 2) == [0] && AudioOutputLogic.pairs(channels: 7) == [0, 2, 4])
    }

    @Test func fallbackToastsOnce() {
        let (m, t) = model()
        var o = PerformOutputInfo(device: "MacBook Pro Speakers")
        o.fallback = "DDJ-FLX10 isn't connected: playing on MacBook Pro Speakers until it's back"
        m.outputChanged(o)
        #expect(t.history.count == 1)
        m.outputChanged(o)
        #expect(t.history.count == 1)
    }

    /// [sw-bugs] The engine names a missing pick by its CoreAudio UID (it is handed the UID): the user sees the name.
    @Test func fallbackNamesTheDeviceNotItsUID() {
        let c = AudioOutputChoice.picking(Self.flx)
        let raw = "\(Self.flx.uid) isn't connected: playing on MacBook Pro Speakers until it's back"
        #expect(AudioOutputLogic.named(raw, choice: c) == "DDJ-FLX10 isn't connected: playing on MacBook Pro Speakers until it's back")
        #expect(AudioOutputLogic.named(nil, choice: c) == nil && AudioOutputLogic.named("x", choice: AudioOutputChoice()) == "x")
    }

    /// [sw-bugs] The normal player's device unplugged: the system default until it's back (it kept a dead device).
    @Test func normalPlayerLeavesAnUnpluggedDevice() {
        let (m, _) = model()
        let p = PlayerStore(api: APIClient(), library: LibraryStore(api: APIClient()))
        m.player = p
        m.autoSwitch = false
        m.playerSetting = Self.flx.uid
        #expect(p.outputDeviceUID == Self.flx.uid, "the list isn't read yet: the setting as it is")
        m.devicesChanged([Self.mac, Self.flx], initial: true)
        #expect(p.outputDeviceUID == Self.flx.uid)
        m.devicesChanged([Self.mac])
        #expect(p.outputDeviceUID == nil)
        m.devicesChanged([Self.mac, Self.flx])
        #expect(p.outputDeviceUID == Self.flx.uid && m.playerSetting == Self.flx.uid)
    }

    @Test func normalPlayerDevice() {
        var c = AudioOutputChoice.picking(Self.flx)
        #expect(AudioOutputLogic.playerUID(setting: "", choice: c) == nil)
        #expect(AudioOutputLogic.playerUID(setting: AudioOutputModel.playerFollowsPerform, choice: c) == Self.flx.uid)
        #expect(AudioOutputLogic.playerUID(setting: "BuiltInSpeakerDevice", choice: c) == "BuiltInSpeakerDevice")
        c = AudioOutputChoice()
        #expect(AudioOutputLogic.playerUID(setting: AudioOutputModel.playerFollowsPerform, choice: c) == nil)
    }
}
