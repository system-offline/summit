package com.willlauer.summit.playback

import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import com.willlauer.summit.perform.Perform
import com.willlauer.summit.data.FakeContext
import org.junit.Assert.*
import org.junit.Test
import java.lang.reflect.Proxy

@OptIn(UnstableApi::class)
class PlaybackTest {
    private val calls = ArrayList<String>()
    private val exo = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(ExoPlayer::class.java)) { _, m, a ->
        calls += m.name + (a?.firstOrNull()?.let { "($it)" } ?: "")
        when (m.returnType) { Boolean::class.javaPrimitiveType -> false; Int::class.javaPrimitiveType -> 0; Long::class.javaPrimitiveType -> 0L; else -> null }
    } as ExoPlayer

    @Test fun nothingStartsThePlayerOverAMix() {  // D75, D184
        var mix = true
        val p: Player = MixGuard(exo) { mix }
        p.play(); p.playWhenReady = true
        assertEquals(emptyList<String>(), calls)
        p.pause()
        assertTrue(calls.any { it.startsWith("pause") || it == "setPlayWhenReady(false)" })
        mix = false; calls.clear()
        p.play()
        assertTrue(calls.any { it == "play" })
    }

    @Test fun aHeadsetButtonDoesNotWakeThePlayerOverAMix() {  // D75
        val r = PlayButtonReceiver()
        Perform.running.value = true
        try { assertFalse(r.shouldStartForegroundService(FakeContext(), android.content.Intent())) } finally { Perform.running.value = false }
        assertTrue(r.shouldStartForegroundService(FakeContext(), android.content.Intent()))
    }

    @Test fun aQueueWithMissingSongsStartsAtTheSameSong() {  // D188
        val has = { id: String -> id != "gone" && id != "gone2" }
        assertEquals(Triple(listOf("a", "b", "c"), 1, true), startAt(listOf("a", "gone", "b", "c"), 2, has))
        assertEquals(Triple(listOf("a", "b"), 1, false), startAt(listOf("a", "gone", "b"), 1, has))   // the song itself is gone: the next one, from its start
        assertEquals(Triple(listOf("a"), 0, false), startAt(listOf("a", "gone"), 1, has))
        assertEquals(Triple(emptyList<String>(), 0, false), startAt(listOf("gone"), 0, has))
    }

    @Test fun offlineDoesNotRunThroughTheQueue() {  // D189
        assertFalse(skipAfterError(network = true, nextHere = false, failures = 1))
        assertTrue(skipAfterError(network = true, nextHere = true, failures = 1))
        assertTrue(skipAfterError(network = false, nextHere = false, failures = 2))
        assertFalse(skipAfterError(network = false, nextHere = false, failures = 3))
    }

    @Test fun playNextUnderShuffle() {  // L61: positions 0..4 play as 3, 1, 4, 0, 2; song 1 is on
        val order = listOf(3, 1, 4, 0, 2)
        assertEquals(listOf(4, 1, 2, 5, 0, 3), shuffledWith(order, current = 1, at = 2, n = 1))       // the new one is at 2, right after 1
        assertEquals(listOf(3, 1, 4, 0, 2, 5), shuffledWith(order, current = 1, at = 5, n = 1))       // the end of the queue: last
        assertEquals((0..6).toList(), shuffledWith(order, current = 1, at = 2, n = 2).sorted())
    }

    @Test fun theSongPlayingKeepsItsQuality() {  // L64
        val ctx = FakeContext()
        Streaming.setQuality("high")
        Streaming.opened(setOf("now"))
        assertEquals("high", Streaming.qualityFor(ctx, "now")); assertEquals("high", Streaming.qualityFor(ctx, "later"))
        Streaming.setQuality("low")
        assertEquals("high", Streaming.qualityFor(ctx, "now")); assertEquals("low", Streaming.qualityFor(ctx, "later"))
        Streaming.opened(setOf("later"))
        assertEquals("low", Streaming.qualityFor(ctx, "now"))
    }
}
