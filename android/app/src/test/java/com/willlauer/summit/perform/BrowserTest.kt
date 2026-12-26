package com.willlauer.summit.perform

import org.junit.Assert.*
import org.junit.Test

class BrowserTest {
    // index → (bpm, key)
    private val t = listOf(120.0 to "8A", 126.0 to "9A", 140.0 to "8A", null to "8B", 124.0 to "3A", 131.0 to "8B")
    private fun rank(ref: Reference?, m: Match, keep: Boolean = false) = rankTracks(t.indices.toList(), { t[it].first }, { t[it].second }, ref, m, keep)
    private val ref = Reference(0, 124.0, "8A")

    @Test fun nearestTempoFirstWithAReference() = assertEquals(listOf(4, 1, 0, 5, 2, 3), rank(ref, Match.All))

    @Test fun byBpmWithoutOne() = assertEquals(listOf(0, 4, 1, 5, 2, 3), rank(null, Match.All))

    @Test fun filters() {
        assertEquals(listOf(4, 1, 0, 5), rank(ref, Match.Tempo))           // 116.6..131.4
        assertEquals(listOf(1, 0, 5, 2, 3), rank(ref, Match.Key))          // 8A, 9A, 8B
        assertEquals(listOf(1, 0, 5), rank(ref, Match.Both))
        assertEquals(emptyList<Int>(), rank(null, Match.Both))             // nothing to match against
    }

    @Test fun keepsSearchOrder() = assertEquals(listOf(0, 1, 2, 3, 4, 5), rank(ref, Match.All, keep = true))

    @Test fun limit() = assertEquals(2, rankTracks(t.indices.toList(), { t[it].first }, { t[it].second }, null, Match.All, false, limit = 2).size)

    @Test fun referenceIsTheOtherDeck() {
        val s = parseState("""{"decks":[{"path":"a","status":"ready","bpm":120,"rate":1.05,"effective_bpm":126},{"path":null}]}""")
        val r = reference(1, s) { "8A" }!!
        assertEquals(0, r.deck); assertEquals(126.0, r.bpm!!, 1e-9)
        assertNull(reference(0, s) { null })
        assertEquals(1, loadTarget(s))
    }

    @Test fun overviewColumnsPeak() {
        val w = Waveform.parse(byteArrayOf(2, 0, 0, 0, 10, 20, 0, 255.toByte(), 0, 0, 0, 51, 0, 0, 0, 0))!!
        val c = overviewColumns(w, 2)
        assertEquals(1f, c[0], 1e-6f); assertEquals(.2f, c[1], 1e-6f)
        assertEquals(0, overviewColumns(w, 0).size)
    }
}
