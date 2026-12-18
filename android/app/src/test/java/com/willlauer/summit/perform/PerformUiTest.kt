package com.willlauer.summit.perform

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import org.junit.Assert.*
import org.junit.Test

class PerformUiTest {
    @Test fun hitTestPicksTheSmallestTargetUnderTheFinger() {
        val t = mapOf<DropTarget, Rect>(
            DropTarget.Deck(0) to Rect(0f, 0f, 480f, 60f),
            DropTarget.Deck(1) to Rect(0f, 60f, 480f, 120f),
            DropTarget.Playlist(7) to Rect(0f, 200f, 480f, 800f),          // an open playlist
            DropTarget.Playlist(3, tray = true) to Rect(10f, 700f, 150f, 740f),   // a tray chip over it
        )
        assertEquals(DropTarget.Deck(0), hitTest(t, Offset(100f, 30f)))
        assertEquals(DropTarget.Deck(1), hitTest(t, Offset(100f, 61f)))
        assertEquals(DropTarget.Playlist(3, tray = true), hitTest(t, Offset(20f, 720f)))
        assertEquals(DropTarget.Playlist(7), hitTest(t, Offset(300f, 720f)))
        assertNull(hitTest(t, Offset(100f, 150f)))
    }

    @Test fun quantizeSnapsToTheNearestBeat() {
        // 120 BPM = a beat every 0.5 s, first beat at 0.1 s
        assertEquals(10.1, quantize(10.2, 120.0, .1), 1e-9)
        assertEquals(10.6, quantize(10.4, 120.0, .1), 1e-9)
        assertEquals(0.0, quantize(0.01, 120.0, .3), 1e-9)       // never before the start
        assertEquals(10.2, quantize(10.2, null, .1), 1e-9)       // no grid: unchanged
        assertEquals(10.2, quantize(10.2, 120.0, null), 1e-9)
    }

    @Test fun freshNames() {
        assertEquals("New playlist", freshName(listOf("Disco")))
        assertEquals("New playlist 2", freshName(listOf("new playlist")))
        assertEquals("New playlist 3", freshName(listOf("New playlist", "New playlist 2")))
    }

    @Test fun reinsertForUndo() {
        assertEquals(listOf("a", "x", "b"), reinsert(listOf("a", "b"), "x", 1))
        assertEquals(listOf("a", "b", "x"), reinsert(listOf("a", "b"), "x", 9))
        assertEquals(listOf("a", "x"), reinsert(listOf("a", "x"), "x", 0))   // already back: unchanged
    }

    @Test fun editableSkipsReadOnlyAndSortsRecentFirst() {
        val ps = listOf(
            com.willlauer.summit.data.Playlist(1, "old", ids = emptyList(), updated = 1.0),
            com.willlauer.summit.data.Playlist(-5, "rekordbox", ids = emptyList(), updated = 9.0),
            com.willlauer.summit.data.Playlist(2, "new", ids = emptyList(), updated = 5.0),
        )
        assertEquals(listOf(2, 1), editable(ps).map { it.id })
    }

    @Test fun recentPlaylistsComeFirst() {
        assertEquals(listOf(9, 3, 1, 2, 4), recentFirst(listOf(1, 2, 3, 4, 9), listOf(9, 3, 77)) { it })
        assertEquals(listOf(1, 2), recentFirst(listOf(1, 2), emptyList<Int>()) { it })
    }
}
