package com.willlauer.summit.perform

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import com.willlauer.summit.SummitApp
import com.willlauer.summit.data.Card
import com.willlauer.summit.data.Message
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The latest engine state and when it was read (System.nanoTime), so positions can move on between polls. */
data class Snapshot(val s: PerformState, val atNanos: Long) {
    /** Where deck [i] is now, extrapolated from the poll with its rate. */
    fun position(i: Int, nowNanos: Long): Double {
        val d = s.deck(i)
        if (!d.playing) return d.position
        val p = d.position + (nowNanos - atNanos) / 1e9 * d.rate
        return d.loop?.takeIf { it.end > it.start && p >= it.end }?.let { it.start + (p - it.start) % (it.end - it.start) } ?: p.coerceAtMost(d.duration)
    }
}

/**
 * A Perform session: one engine (Rust, or the Kotlin stand-in), the controller link, state polling, the waveforms
 * and what's loaded where. Lives in the app process, kept alive by [PerformService], so leaving the screen or the
 * screen going off doesn't stop the mix; End stops it.
 */
object Perform {
    private lateinit var app: SummitApp
    var engine: Engine? = null; private set
    /** Why the stand-in is in use, or null with the Rust engine. */
    val engineNote = MutableStateFlow<String?>(null)
    val running = MutableStateFlow(false)
    val snap = MutableStateFlow(Snapshot(PerformState(), System.nanoTime()))
    val waveforms = MutableStateFlow<List<Waveform?>>(listOf(null, null))
    lateinit var midi: MidiLink; private set
    val pollMs = MutableStateFlow(0L)        // how long the last state read + parse took (shown in the controller panel)
    val lastError = MutableStateFlow<String?>(null)

    private var poller: Job? = null
    private val byPath = java.util.concurrent.ConcurrentHashMap<String, String>()  // a loaded file → its song
    private val waveKey = arrayOf("", "")
    private var focus: AudioFocusRequest? = null
    @Volatile var visible = false
    private var polls = 0L

    fun init(a: SummitApp) {
        if (::app.isInitialized) return
        app = a
        midi = MidiLink(a, onConnected = { c -> runCatching { engine?.midiConnected(c) } }) { bytes -> runCatching { engine?.midi(bytes) } }
        // Debug builds: play controller messages without the controller, e.g.
        // adb shell am broadcast -a com.willlauer.summit.PERFORM_MIDI --es hex "B0 00 7F"
        if (com.willlauer.summit.BuildConfig.DEBUG) a.registerReceiver(object : android.content.BroadcastReceiver() {
            override fun onReceive(c: Context, i: android.content.Intent) {
                val h = i.getStringExtra("hex") ?: return
                val b = h.split(' ', ',').filter { it.isNotBlank() }.mapNotNull { it.toIntOrNull(16)?.toByte() }.toByteArray()
                midi.inject(b)
            }
        }, android.content.IntentFilter("com.willlauer.summit.PERFORM_MIDI"), Context.RECEIVER_EXPORTED)
    }

    /** Start (or rejoin) the session: engine, audio focus (pauses Summit's player), polling, controller. */
    fun start(a: SummitApp) {
        init(a)
        debugCache = null
        if (engine == null) {
            val e = PerformEngine.create()
            engine = e ?: FakeEngine { path -> byPath[path]?.let { app.repo.lib.value?.get(it)?.dur?.toDouble() } }
            engineNote.value = if (e == null) PerformEngine.loadError ?: "Rust engine not available" else null
        }
        if (midi.connected) runCatching { engine?.midiConnected(true) }
        takeFocus()
        running.value = true  // PlaybackService pauses the normal player on this, and refuses to start it
        PerformService.start(app)
        if (poller?.isActive != true) poller = app.scope.launch(Dispatchers.Default) { poll() }
        midi.start()
    }

    /** End the session: controller LEDs off, engine closed, audio focus back. */
    fun end() {
        poller?.cancel(); poller = null
        if (::midi.isInitialized) midi.stop()
        engine?.close(); engine = null
        dropFocus()
        running.value = false
        PerformService.stop(app)
        snap.value = Snapshot(PerformState(), System.nanoTime())
        waveforms.value = listOf(null, null)
        waveKey.fill(""); byPath.clear()
    }

    private suspend fun poll() {
        while (kotlin.coroutines.coroutineContext.isActive) {
            val e = engine ?: break
            val t0 = System.nanoTime()
            polls++
            val s = try { parseState(e.state()) } catch (x: Exception) { lastError.value = "state: ${x.message}"; null }
            if (s != null) {
                val now = System.nanoTime()
                snap.value = Snapshot(s, now)
                pollMs.value = (now - t0) / 1_000_000
                refreshWaveforms(e, s)
            }
            // LED feedback the engine queued for the controller
            if (midi.connected) runCatching { e.midiOut() }.getOrNull()?.takeIf { it.isNotEmpty() }?.let { midi.send(it) }
            // 20 Hz on screen (frames interpolate between) or with the controller's lights to drive, else 2 Hz
            delay(if (visible || midi.connected) 50 else 500)
        }
    }

    private fun refreshWaveforms(e: Engine, s: PerformState) {
        for (i in 0..1) {
            val d = s.deck(i)
            val key = "${d.path}|${d.status}"
            // While loading, the engine may fill the waveform in as it decodes: re-read it every second.
            val loading = d.status == "loading" && (polls % 20 == 0L || waveKey[i] != key)
            if (key == waveKey[i] && !loading) continue
            waveKey[i] = key
            val w = if (d.path == null || d.status == "empty" || d.status == "error") null else runCatching { Waveform.parse(e.waveform(i)) }.getOrNull()
            waveforms.value = waveforms.value.toMutableList().also { it[i] = w }
        }
    }

    /** Commands reach the engine in the order they were given: a fader's last position is its last command. */
    private val lane = Dispatchers.Default.limitedParallelism(1)
    fun command(json: String) { val e = engine ?: return; app.scope.launch(lane) { runCatching { e.command(json) }.onFailure { lastError.value = "command: ${it.message}" } } }

    /** While a session runs, the normal player stays silent: true (and a line saying why) when it may not start. */
    fun refusesPlayer(repo: com.willlauer.summit.data.Repo): Boolean {
        if (!running.value) return false
        val mixing = snap.value.s.decks.any { it.playing }
        repo.say(when {
            mixing -> Message("A mix is playing in Perform, so songs can't play here. To stop it: Perform › Mixer › End session.")
            visible -> Message("Perform is open, so the normal player stays off. To end it: Mixer › End session.")
            else -> Message("Perform is still running, so songs can't play here.", "End Perform") { if (snap.value.s.decks.none { it.playing }) end() }
        })
        return true
    }

    /** The file to play for song [id]: on the card, or (stand-in engine only) a placeholder. */
    fun pathFor(id: String): String? {
        val t = app.repo.lib.value?.get(id) ?: return null
        Card.file(t.id)?.let { return it.absolutePath }
        // Debug builds: test files pushed to the app's own folder (an emulator has no card), named <track id>.<ext>
        if (com.willlauer.summit.BuildConfig.DEBUG) debugFiles()[t.id]?.let { return it }
        return if (engine?.native == false) "summit-track://${t.id}" else null
    }

    fun canLoad(id: String) = pathFor(id) != null

    /** Debug builds: <track id> → path of the test files in the app's perform folder, read once per session. */
    private var debugCache: Map<String, String>? = null
    private fun debugFiles(): Map<String, String> = debugCache ?: (app.getExternalFilesDir("perform")?.listFiles().orEmpty()
        .associate { it.nameWithoutExtension to it.absolutePath }).also { debugCache = it }

    /** Why song [id] can't go on [deck] right now, in plain words with what to do; null when it can. */
    fun refusal(deck: Int, id: String): String? {
        val t = app.repo.lib.value?.get(id) ?: return "That track isn't in the library any more."
        if (engine == null) return "Perform isn't running. Go back and open Perform again."
        val name = "AB"[deck]
        if (snap.value.s.deck(deck).playing) return "Deck $name is playing. Pause it first, or load into deck ${"AB"[1 - deck]}."
        if (pathFor(id) == null) return "“${t.name}” isn't on the player's card. Add it to a synced playlist in Summit on the Mac, then sync the card."
        return null
    }

    /** Load song [id] into [deck]. Returns an error message (plain words), or null. Never replaces a playing track. */
    suspend fun load(deck: Int, id: String): String? {
        refusal(deck, id)?.let { return it }
        val e = engine ?: return "Perform isn't running. Go back and open Perform again."
        val t = app.repo.lib.value?.get(id) ?: return "That track isn't in the library any more."
        val path = pathFor(id) ?: return "“${t.name}” isn't on the player's card."
        byPath[path] = id
        return withContext(Dispatchers.Default) {
            runCatching { e.load(deck, path, t.bpm?.toDouble()) }.exceptionOrNull()?.let { "Couldn't open “${t.name}”: ${it.message ?: "unknown error"}. Try another track." }
        }
    }

    /** The song deck [d] holds (null if it came from elsewhere). */
    fun trackOn(d: Int, s: PerformState): String? = s.deck(d).path?.let { byPath[it] }

    private fun takeFocus() {
        if (focus != null) return
        val am = app.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val r = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setOnAudioFocusChangeListener { }   // a DJ set doesn't duck or stop for notifications
            .build()
        am.requestAudioFocus(r)
        focus = r
    }

    private fun dropFocus() {
        val r = focus ?: return
        (app.getSystemService(Context.AUDIO_SERVICE) as AudioManager).abandonAudioFocusRequest(r)
        focus = null
    }
}
