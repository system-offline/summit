package com.willlauer.summit.perform

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/**
 * Stand-in for the Rust engine while libperform_jni.so isn't in the build: the same calls and JSON, decks that run on
 * the clock, a made-up waveform, and the DJControl MIX map from DESIGN.md, so the screen, the browser and the
 * controller's "why" view can be built and checked. It makes no sound and reads no files. [duration] gives a track's
 * length (from Summit's library) since nothing is decoded.
 */
class FakeEngine(private val duration: (String) -> Double?) : Engine {
    override val native = false
    private val t0 = System.nanoTime()
    private fun now() = (System.nanoTime() - t0) / 1e9

    private class Deck {
        var path: String? = null; var status = "empty"; var duration = 0.0
        var pos = 0.0; var at = 0.0; var playing = false
        var bpm: Double? = null; var pitch = 0.0; var range = 8.0; var keylock = true; var synced = false
        var volume = 1.0; var low = .5; var mid = .5; var high = .5; var filter = .5; var pfl = false
        var cue = 0.0; val hotcues = arrayOfNulls<Double>(8); var loop: Pair<Double, Double>? = null
        var seed = 0; var pitchMsb = 64; var preview = false
        val rate get() = 1.0 + pitch * range / 100.0
        fun position(t: Double): Double {
            if (!playing) return pos
            var p = pos + (t - at) * rate
            loop?.let { (a, b) -> if (p >= b && b > a) p = a + (p - a) % (b - a) }
            return p.coerceAtMost(duration)
        }
        fun settle(t: Double) { pos = position(t); at = t; if (pos >= duration && duration > 0) playing = false }
    }

    private val decks = arrayOf(Deck(), Deck())
    private var crossfader = .5; private var master = .8; private var phones = .8; private var cueMix = .5
    private var mode = "blend"; private var shift = false; private var seq = 0L
    private val recent = ArrayDeque<JsonObject>()

    @Synchronized override fun load(deck: Int, path: String, bpm: Double?) {
        val d = decks.getOrNull(deck) ?: return
        d.settle(now())
        d.path = path; d.status = "loading"; d.playing = false; d.pos = 0.0; d.cue = 0.0; d.loop = null
        d.hotcues.fill(null); d.bpm = bpm; d.seed = path.hashCode()
        d.duration = duration(path) ?: 0.0
        d.status = if (d.duration > 0) "ready" else "error"
    }

    @Synchronized override fun command(json: String) {
        val o = runCatching { Json.parseToJsonElement(json).jsonObject }.getOrNull() ?: return
        apply(o)
    }

    private fun num(o: JsonObject, k: String, def: Double = 0.0) = (o[k] as? JsonPrimitive)?.let { runCatching { it.double }.getOrNull() } ?: def
    private fun flag(o: JsonObject, k: String) = (o[k] as? JsonPrimitive)?.let { runCatching { it.boolean }.getOrNull() } ?: false

    private fun apply(o: JsonObject) {
        val t = now()
        seq++
        val type = o["type"]?.jsonPrimitive?.content ?: return
        val d = (o["deck"] as? JsonPrimitive)?.let { runCatching { it.int }.getOrNull() }?.let { decks.getOrNull(it) }
        d?.settle(t)
        when (type) {
            "play" -> d?.let { if (it.ready()) it.playing = true }
            "pause" -> d?.playing = false
            "toggle_play" -> d?.let { if (it.ready()) it.playing = !it.playing }
            // CDJ cue: playing → back to the cue point; stopped at it → preview while held; stopped elsewhere → set it
            "cue" -> d?.let { if (flag(o, "down")) { when {
                    it.playing -> { it.playing = false; it.pos = it.cue }
                    abs(it.pos - it.cue) < .05 -> { if (it.ready()) { it.playing = true; it.preview = true } }
                    else -> it.cue = it.pos } }
                else if (it.preview) { it.preview = false; it.playing = false; it.pos = it.cue } }
            "seek" -> d?.let { it.pos = num(o, "seconds").coerceIn(0.0, it.duration) }
            "jog" -> d?.let { val k = when (o["mode"]?.jsonPrimitive?.content) { "seek" -> .5; "scratch" -> .02; else -> .005 }; it.pos = (it.pos + num(o, "delta") * k).coerceIn(0.0, it.duration) }
            "pitch" -> d?.let { it.pitch = num(o, "value").coerceIn(-1.0, 1.0); it.synced = false }
            "pitch_range" -> d?.let { it.range = num(o, "percent", 8.0); it.synced = false }
            "keylock" -> d?.keylock = flag(o, "on")
            "sync" -> d?.let { me -> val other = decks[1 - decks.indexOf(me)]; val a = me.bpm; val b = other.bpm
                if (a != null && b != null && a > 0) { me.pitch = ((b * other.rate / a - 1.0) * 100.0 / me.range).coerceIn(-1.0, 1.0); me.synced = true } }
            "volume" -> d?.volume = num(o, "value")
            "eq" -> d?.let { val v = num(o, "value", .5); when (o["band"]?.jsonPrimitive?.content) { "low" -> it.low = v; "mid" -> it.mid = v; "high" -> it.high = v } }
            "filter" -> d?.filter = num(o, "value", .5)
            "pfl" -> d?.pfl = flag(o, "on")
            "crossfader" -> crossfader = num(o, "value", .5)
            "master_volume" -> master = num(o, "value")
            "headphone_volume" -> phones = num(o, "value")
            "cue_mix" -> cueMix = num(o, "value")
            "headphone_mode" -> mode = o["mode"]?.jsonPrimitive?.content ?: "blend"
            "hotcue" -> d?.let { val i = num(o, "index").toInt().coerceIn(0, 7)
                when (o["action"]?.jsonPrimitive?.content) { "set" -> it.hotcues[i] = it.pos; "clear" -> it.hotcues[i] = null
                    else -> it.hotcues[i]?.let { p -> it.pos = p } ?: run { it.hotcues[i] = it.pos } } }
            "loop" -> d?.let { val beats = num(o, "beats"); val bpm = it.bpm
                it.loop = if (beats <= 0 || bpm == null) null else it.pos to (it.pos + beats * 60.0 / bpm) }
            "eject" -> d?.let { if (!it.playing) { it.path = null; it.status = "empty"; it.duration = 0.0; it.pos = 0.0 } }
        }
    }

    private fun Deck.ready() = status == "ready"

    // ---- DJControl MIX (DESIGN.md table), enough to drive the "why" view ----
    @Synchronized override fun midi(bytes: ByteArray) {
        var i = 0
        while (i < bytes.size) {
            val st = bytes[i].toInt() and 0xFF
            if (st < 0x80 || i + 2 >= bytes.size) { i++; continue }
            val d1 = bytes[i + 1].toInt() and 0x7F
            val d2 = bytes[i + 2].toInt() and 0x7F
            val cmd = map(st, d1, d2)
            cmd?.let { command(it) }
            recent.addLast(buildJsonObject {
                putJsonArray("bytes") { add(st); add(d1); add(d2) }
                if (cmd != null) put("command", Json.parseToJsonElement(cmd)) else put("command", "unmapped")
                put("time", now())
            })
            while (recent.size > 16) recent.removeFirst()
            i += 3
        }
    }

    private fun map(st: Int, n: Int, v: Int): String? {
        val on = v >= 0x40
        val knob = v / 127.0
        fun deckOf(s: Int) = when (s and 0x0F) { 1, 4 -> 0; 2, 5 -> 1; else -> -1 }
        return when (st and 0xF0) {
            0x90, 0x80 -> {
                val down = (st and 0xF0) == 0x90 && on
                when {
                    st == 0x90 && n == 0x03 -> { shift = down; null }
                    (st == 0x91 || st == 0x92) -> { val d = deckOf(st); when (n) {
                        0x07 -> if (down) Cmd.of("toggle_play", d) else null
                        0x06 -> Cmd.of("cue", d, "down" to down)
                        0x05 -> if (down) Cmd.of("sync", d) else null
                        0x0C -> if (down) Cmd.of("pfl", d, "on" to !decks[d].pfl) else null
                        0x08 -> Cmd.of("jog_touch", d, "down" to down)
                        else -> null } }
                    (st == 0x94 || st == 0x95) && n == 0x0C && down -> Cmd.of("headphone_mode", null, "mode" to if (mode == "blend") "split" else "blend")
                    (st == 0x96 || st == 0x97) && down -> { val d = st - 0x96; when (n) {
                        in 0x00..0x03 -> Cmd.of("hotcue", d, "index" to n, "action" to "trigger")
                        in 0x08..0x0B -> Cmd.of("hotcue", d, "index" to n - 8, "action" to "clear")
                        in 0x30..0x33 -> Cmd.of("loop", d, "beats" to (1 shl (n - 0x30 + 1)))
                        else -> null } }
                    else -> null
                }
            }
            0xB0 -> {
                if (st == 0xB0) return when (n) {
                    0x00 -> Cmd.of("crossfader", null, "value" to knob)
                    0x03 -> Cmd.of("master_volume", null, "value" to knob)
                    0x04 -> Cmd.of("headphone_volume", null, "value" to knob)
                    else -> null
                }
                val d = deckOf(st)
                if (d < 0) return null
                val rel = if (v >= 0x40) v - 0x80 else v
                when (n) {
                    0x00 -> Cmd.of("volume", d, "value" to knob)
                    0x01 -> Cmd.of("filter", d, "value" to knob)
                    0x02 -> Cmd.of("eq", d, "band" to "low", "value" to knob)
                    0x08 -> { decks[d].pitchMsb = v; Cmd.of("pitch", d, "value" to (v - 64) / 64.0) }
                    0x0A -> Cmd.of("jog", d, "delta" to rel, "mode" to if (st >= 0xB4) "seek" else "scratch")
                    0x09 -> Cmd.of("jog", d, "delta" to rel, "mode" to "nudge")
                    else -> null
                }
            }
            else -> null
        }
    }

    @Synchronized override fun state(): String {
        val t = now()
        val lv = decks.mapIndexed { i, d -> if (!d.playing || d.duration <= 0) 0.0 else {
            val w = wave(d, d.position(t)); val xf = if (i == 0) min(1.0, 2 * (1 - crossfader)) else min(1.0, 2 * crossfader)
            (w * d.volume * xf).coerceIn(0.0, 1.0) } }
        val m = min(1.0, (lv[0] + lv[1]) * master)
        val c = min(1.0, decks.indices.sumOf { if (decks[it].pfl) lv[it] else 0.0 })
        return buildJsonObject {
            put("sample_rate", 48000)
            putJsonArray("decks") {
                for (d in decks) add(buildJsonObject {
                    put("path", d.path?.let { JsonPrimitive(it) } ?: JsonNull)
                    put("status", d.status)
                    put("duration", d.duration)
                    put("position", d.position(t))
                    put("playing", d.playing)
                    put("bpm", d.bpm?.let { JsonPrimitive(it) } ?: JsonNull)
                    put("rate", d.rate)
                    put("effective_bpm", d.bpm?.let { JsonPrimitive(it * d.rate) } ?: JsonNull)
                    put("keylock", d.keylock); put("synced", d.synced); put("pitch_range", d.range); put("volume", d.volume)
                    putJsonObject("eq") { put("low", d.low); put("mid", d.mid); put("high", d.high) }
                    put("filter", d.filter); put("pfl", d.pfl); put("cue_point", d.cue)
                    putJsonArray("hotcues") { d.hotcues.forEach { add(it?.let { JsonPrimitive(it) } ?: JsonNull) } }
                    put("loop", d.loop?.let { (a, b) -> buildJsonObject { put("start", a); put("end", b) } } ?: JsonNull)
                    put("beat_offset", if (d.bpm != null) JsonPrimitive((d.seed and 0xFF) / 255.0 * 60.0 / d.bpm!!) else JsonNull)
                })
            }
            put("crossfader", crossfader); put("master_volume", master); put("headphone_volume", phones); put("cue_mix", cueMix)
            put("headphone_mode", mode)
            putJsonObject("levels") { putJsonArray("master") { add(m); add(m * .96) }; putJsonArray("cue") { add(c); add(c * .96) } }
            putJsonObject("midi") { put("connected", false); put("port", JsonNull); putJsonArray("recent") { recent.forEach { add(it) } } }
            put("seq", seq); put("time", t)
        }.toString()
    }

    /** Loudness-ish 0..1 at [p] seconds, from the made-up waveform. */
    private fun wave(d: Deck, p: Double): Double {
        val b = bands(d, p)
        return (b[0] * .5 + b[1] * .35 + b[2] * .15) / 255.0
    }

    private fun bands(d: Deck, p: Double): IntArray {
        val bpm = d.bpm ?: 120.0
        val beat = p * bpm / 60.0
        val phase = beat - kotlin.math.floor(beat)
        val bar = (beat / 32).toInt()
        val section = ((d.seed ushr (bar % 16)) and 3)                 // 0 breakdown, 1..3 busier
        val intro = min(1.0, p / 16.0) * min(1.0, (d.duration - p) / 16.0)
        val kick = if (section == 0) 0.0 else exp(-phase * 9) * 235
        val bass = 40 + 50 * section * (.5 + .5 * sin(beat * Math.PI))
        val mid = 50 + 45 * section + 30 * sin(p * 1.7 + d.seed)
        val hat = if (section >= 2) exp(-abs(phase - .5) * 22) * 170 else 25.0
        return intArrayOf(
            (max(kick, bass) * intro).toInt().coerceIn(0, 255),
            (mid * (.4 + .6 * intro)).toInt().coerceIn(0, 255),
            ((hat + 20) * intro).toInt().coerceIn(0, 255),
        )
    }

    @Synchronized override fun waveform(deck: Int): ByteArray {
        val d = decks.getOrNull(deck) ?: return ByteArray(0)
        if (d.status != "ready") return ByteArray(0)
        val bps = 60
        val n = (d.duration * bps).toInt()
        val out = ByteArray(4 + n * 3)
        out[0] = bps.toByte()
        for (i in 0 until n) {
            val b = bands(d, i.toDouble() / bps)
            out[4 + i * 3] = b[0].toByte(); out[5 + i * 3] = b[1].toByte(); out[6 + i * 3] = b[2].toByte()
        }
        return out
    }

    private var out = ByteArray(0)
    @Synchronized override fun midiConnected(connected: Boolean) { out = if (connected) byteArrayOf(0xB0.toByte(), 0x7F, 0x7F) else ByteArray(0) }
    @Synchronized override fun midiOut(): ByteArray = out.also { out = ByteArray(0) }

    override fun close() {}
}
