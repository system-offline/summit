package com.willlauer.summit.perform

import kotlin.concurrent.read
import kotlin.concurrent.write

/**
 * What the Perform screen talks to: the Rust engine (libperform_jni.so, [PerformEngine]) or, while that isn't built
 * into the app, [FakeEngine] (same calls, no sound). Commands and state are the JSON in perform/DESIGN.md.
 */
interface Engine {
    /** True for the real engine. */
    val native: Boolean
    fun load(deck: Int, path: String, bpm: Double?)
    fun command(json: String)
    fun state(): String
    /** Raw MIDI bytes from the controller (one or more complete messages). */
    fun midi(bytes: ByteArray)
    fun waveform(deck: Int): ByteArray
    /** The controller (re)connected or went away: the engine then queues its hello (B0 7F 7F) and a full LED refresh. */
    fun midiConnected(connected: Boolean)
    /** Bytes for the controller (LED feedback), drained on each call. */
    fun midiOut(): ByteArray
    fun close()
}

/**
 * The JNI side of perform/android (crate perform_jni). Exact signatures from DESIGN.md's interface contract; one
 * native engine per handle, which owns the audio thread (AAudio through cpal).
 */
class PerformEngine private constructor() : Engine {
    private external fun nativeCreate(): Long
    private external fun nativeLoad(h: Long, deck: Int, path: String, bpm: Double)
    private external fun nativeCommand(h: Long, json: String)
    private external fun nativeState(h: Long): String
    private external fun nativeMidi(h: Long, bytes: ByteArray)
    private external fun nativeWaveform(h: Long, deck: Int): ByteArray
    private external fun nativeDestroy(h: Long)
    // Additive to DESIGN.md's list (perform/android/src/lib.rs): LED feedback for the controller Kotlin owns.
    private external fun nativeMidiConnected(h: Long, connected: Boolean)
    private external fun nativeMidiOut(h: Long): ByteArray

    @Volatile private var h = 0L
    // Calls come from the UI, the poller and the MIDI thread; close() waits for them, so no call uses a freed handle.
    private val lock = java.util.concurrent.locks.ReentrantReadWriteLock()
    private inline fun <T> use(none: T, f: (Long) -> T): T = lock.read { val x = h; if (x != 0L) f(x) else none }

    override val native = true
    // bpm: NaN when Summit has none. load and command throw RuntimeException on bad input (the caller shows it).
    override fun load(deck: Int, path: String, bpm: Double?) = use(Unit) { nativeLoad(it, deck, path, bpm ?: Double.NaN) }
    override fun command(json: String) = use(Unit) { nativeCommand(it, json) }
    override fun state(): String = use("{}") { nativeState(it) }
    override fun midi(bytes: ByteArray) = use(Unit) { nativeMidi(it, bytes) }
    override fun waveform(deck: Int): ByteArray = use(ByteArray(0)) { nativeWaveform(it, deck) }
    override fun midiConnected(connected: Boolean) = use(Unit) { nativeMidiConnected(it, connected) }
    override fun midiOut(): ByteArray = use(ByteArray(0)) { nativeMidiOut(it) }
    override fun close() = lock.write { val x = h; h = 0L; if (x != 0L) nativeDestroy(x) }

    companion object {
        /** Why the native engine isn't in use (null when it loaded). */
        @Volatile var loadError: String? = null; private set
        private val libLoaded: Boolean by lazy {
            try { System.loadLibrary("perform_jni"); true }
            catch (e: Throwable) { loadError = "libperform_jni.so not in this build (${e.javaClass.simpleName})"; false }
        }

        /** The Rust engine, or null (see [loadError]). */
        fun create(): PerformEngine? {
            if (!libLoaded) return null
            return try {
                PerformEngine().also { e -> e.h = e.nativeCreate(); if (e.h == 0L) error("nativeCreate returned 0 (no audio output?)") }
            } catch (e: Throwable) { loadError = "Engine didn't start: ${e.message ?: e.javaClass.simpleName}"; null }
        }
    }
}
