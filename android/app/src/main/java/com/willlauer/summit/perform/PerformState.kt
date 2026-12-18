package com.willlauer.summit.perform

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put
import kotlin.math.abs

// The engine's state JSON (perform/DESIGN.md, "Interface contract"). Unknown keys are ignored and every field has a
// default, so the UI keeps working while the engine grows.

@Serializable
data class Eq(val low: Double = .5, val mid: Double = .5, val high: Double = .5)

@Serializable
data class LoopRange(val start: Double = 0.0, val end: Double = 0.0)

@Serializable
data class DeckState(
    val path: String? = null,
    val status: String = "empty",           // empty | loading | ready | error
    val error: String? = null,
    val duration: Double = 0.0,
    val position: Double = 0.0,
    val playing: Boolean = false,
    val bpm: Double? = null,
    val rate: Double = 1.0,
    @SerialName("effective_bpm") val effectiveBpm: Double? = null,
    val keylock: Boolean = false,
    @SerialName("pitch_range") val pitchRange: Double = 8.0,
    val volume: Double = 1.0,
    val eq: Eq = Eq(),
    val filter: Double = .5,
    val pfl: Boolean = false,
    @SerialName("cue_point") val cuePoint: Double? = null,
    val hotcues: List<Double?> = emptyList(),
    val loop: LoopRange? = null,
    @SerialName("beat_offset") val beatOffset: Double? = null,
    val synced: Boolean = false,
) {
    val ready get() = status == "ready"
    /** Pitch as a percentage (+2.5 = 2.5 % faster). */
    val pitchPercent get() = (rate - 1.0) * 100.0
}

@Serializable
data class Levels(val master: List<Double> = listOf(0.0, 0.0), val cue: List<Double> = listOf(0.0, 0.0))

/** One controller message as the engine saw it: the bytes and what it did with them (the "why" view). */
data class MidiEvent(val bytes: String, val command: String, val time: Double? = null, val note: String? = null)

@Serializable
data class MidiInfo(
    val connected: Boolean = false,
    val port: String? = null,
    val shift: Boolean = false,
    /** Free-form in the contract: each item is shown through [events]. */
    val recent: List<JsonElement> = emptyList(),
) {
    val events: List<MidiEvent> get() = recent.map { midiEvent(it) }
}

/** The audio output (engine extra): device, buffer, callback load (render time / buffer time). */
@Serializable
data class OutputInfo(
    val device: String? = null,
    @SerialName("buffer_frames") val bufferFrames: Int? = null,
    val error: String? = null,
    val load: Double = 0.0,
    @SerialName("load_max") val loadMax: Double = 0.0,
)

@Serializable
data class PerformState(
    @SerialName("sample_rate") val sampleRate: Int = 0,
    val decks: List<DeckState> = listOf(DeckState(), DeckState()),
    val crossfader: Double = .5,
    @SerialName("master_volume") val masterVolume: Double = 1.0,
    @SerialName("headphone_volume") val headphoneVolume: Double = 1.0,
    @SerialName("cue_mix") val cueMix: Double = .5,
    @SerialName("headphone_mode") val headphoneMode: String = "blend",
    val levels: Levels = Levels(),
    val midi: MidiInfo = MidiInfo(),
    val output: OutputInfo = OutputInfo(),
    val seq: Long = 0,
    val time: Double = 0.0,
) {
    fun deck(i: Int) = decks.getOrNull(i) ?: DeckState()
}

private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true; isLenient = true; explicitNulls = false }

fun parseState(s: String): PerformState = json.decodeFromString(PerformState.serializer(), s)

/** A recent-MIDI item: {"bytes": "B1 0A 01" | [177,10,1], "command": {...} | "..."} or anything else (shown as is). */
fun midiEvent(e: JsonElement): MidiEvent {
    val o = e as? JsonObject ?: return MidiEvent("", e.toString())
    val raw = o["bytes"] ?: o["msg"] ?: o["midi"] ?: o["in"]
    val bytes = when (raw) {
        is JsonArray -> raw.mapNotNull { (it as? JsonPrimitive)?.intOrNull }.joinToString(" ") { "%02X".format(it and 0xFF) }
        is JsonPrimitive -> raw.contentOrNull ?: ""
        else -> ""
    }
    val cmd = o["command"] ?: o["cmd"] ?: o["out"]
    val command = when (cmd) {
        null, is kotlinx.serialization.json.JsonNull -> "(no command)"
        is JsonPrimitive -> cmd.contentOrNull ?: "(none)"
        else -> cmd.toString()
    }
    return MidiEvent(bytes, command, (o["time"] as? JsonPrimitive)?.doubleOrNull ?: (o["t"] as? JsonPrimitive)?.doubleOrNull,
        (o["note"] as? JsonPrimitive)?.contentOrNull)
}

fun hex(b: ByteArray, off: Int = 0, n: Int = b.size): String = (off until off + n).joinToString(" ") { "%02X".format(b[it].toInt() and 0xFF) }

/** Whole-track waveform: per bin, peak of the low, mid and high bands (0..255). */
class Waveform(val binsPerSecond: Int, private val data: ByteArray) {
    val bins = data.size / 3
    fun low(i: Int) = data[i * 3].toInt() and 0xFF
    fun mid(i: Int) = data[i * 3 + 1].toInt() and 0xFF
    fun high(i: Int) = data[i * 3 + 2].toInt() and 0xFF

    companion object {
        /** Header u32 LE bins_per_second, then 3 × u8 per bin. Null when there's nothing usable (not loaded yet). */
        fun parse(b: ByteArray): Waveform? {
            if (b.size < 4) return null
            val bps = (b[0].toInt() and 0xFF) or ((b[1].toInt() and 0xFF) shl 8) or ((b[2].toInt() and 0xFF) shl 16) or ((b[3].toInt() and 0xFF) shl 24)
            if (bps <= 0) return null
            val n = (b.size - 4) / 3
            return Waveform(bps, b.copyOfRange(4, 4 + n * 3))
        }
    }
}

/** Commands (DESIGN.md: `{"type": ..., "deck": 0|1, ...}`). */
object Cmd {
    fun of(type: String, deck: Int? = null, vararg f: Pair<String, Any>): String = buildJsonObject {
        put("type", type)
        if (deck != null) put("deck", deck)
        for ((k, v) in f) when (v) {
            is Boolean -> put(k, v)
            is Number -> put(k, v)
            else -> put(k, v.toString())
        }
    }.toString()
}

/** Camelot wheel: "8A" → (8, minor). Accepts Camelot ("8A", "08a") and musical names ("Am", "A minor", "F#", "Dbm"). */
data class Camelot(val n: Int, val minor: Boolean) {
    override fun toString() = "$n${if (minor) "A" else "B"}"

    /** Same key, ±1 on the wheel (same letter), or the relative major / minor. */
    fun compatible(o: Camelot): Boolean {
        if (minor == o.minor) {
            val d = ((n - o.n) % 12 + 12) % 12
            return d == 0 || d == 1 || d == 11
        }
        return n == o.n
    }

    companion object {
        private val CAM = Regex("^0?(1[0-2]|[1-9])\\s*([ABab])$")
        // pitch class → Camelot number, major (B) and minor (A)
        private val MAJOR = intArrayOf(8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1)
        private val MINOR = intArrayOf(5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10)
        private val NOTES = mapOf('C' to 0, 'D' to 2, 'E' to 4, 'F' to 5, 'G' to 7, 'A' to 9, 'B' to 11)

        fun parse(s: String?): Camelot? {
            val k = s?.trim() ?: return null
            if (k.isEmpty()) return null
            CAM.find(k)?.let { return Camelot(it.groupValues[1].toInt(), it.groupValues[2].equals("A", true)) }
            val note = NOTES[k[0].uppercaseChar()] ?: return null
            var i = 1
            var pc = note
            if (i < k.length && (k[i] == '#' || k[i] == '♯')) { pc++; i++ } else if (i < k.length && (k[i] == 'b' || k[i] == '♭')) { pc--; i++ }
            val rest = k.substring(i).trim().lowercase()
            val minor = rest.startsWith("m") && !rest.startsWith("maj") || rest.startsWith("min")
            pc = (pc % 12 + 12) % 12
            return Camelot(if (minor) MINOR[pc] else MAJOR[pc], minor)
        }

        fun compatible(a: String?, b: String?): Boolean {
            val x = parse(a) ?: return false
            val y = parse(b) ?: return false
            return x.compatible(y)
        }
    }
}

/** Within ±[tolerance] (6 % = what a ±8 % pitch fader reaches comfortably) of [target]. */
fun bpmMatch(bpm: Double?, target: Double?, tolerance: Double = .06): Boolean {
    if (bpm == null || target == null || bpm <= 0 || target <= 0) return false
    return abs(bpm / target - 1.0) <= tolerance
}

fun fmtTime(s: Double): String {
    val t = s.coerceAtLeast(0.0).toInt()
    return "%d:%02d".format(t / 60, t % 60)
}
