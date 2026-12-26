package com.willlauer.summit.data

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import java.io.File

/** Edits kept on the player: what's changed while a sync is sending them must survive it. */
class PendingTest {
    private val base = Playlist(7, "Gig", ids = listOf("a", "b", "c"), version = 3)
    private fun fresh(): FakeContext = FakeContext().also { Lan.init(it) }
    private fun saved(ids: List<String>, v: Int, name: String = "Gig", id: Int = 7) =
        """{"id":$id,"name":"$name","kind":"playlist","ids":[${ids.joinToString(",") { "\"$it\"" }}],"version":$v}"""

    @Test fun anEditMadeDuringThePushIsKept() = runBlocking {  // D83
        fresh()
        Lan.updatePending { it.edit(base, ids = listOf("a", "b", "c", "d")) }
        Lan.push(fakeApi { _, _ ->
            Lan.updatePending { it.edit(base.copy(ids = listOf("a", "b", "c", "d")), ids = listOf("a", "b", "c", "d", "e")) }  // while the Mac answers
            200 to saved(listOf("a", "b", "c", "d"), 4)
        }) {}
        val e = Lan.pending.edits.getValue(7)
        assertEquals(listOf("a", "b", "c", "d", "e"), e.ids)
        assertEquals(4, e.base)
        Lan.push(fakeApi { _, body -> assertTrue(body.contains("\"base\":4")); 200 to saved(listOf("a", "b", "c", "d", "e"), 5) }) {}
        assertEquals(0, Lan.pending.count)
    }

    @Test fun songsAddedToANewPlaylistDuringThePushAreKept() = runBlocking {  // D129, D85
        val ctx = fresh()
        val temp = Lan.pending.nextTemp(7)
        Lan.updatePending { it.copy(created = listOf(PendingNew(temp, "New", listOf("a"), null))) }
        runCatching { Lan.push(fakeApi { what, _ ->
            if (what.startsWith("PUT")) null else {  // the Wi-Fi goes right after the playlist arrived
                Lan.updatePending { it.edit(Playlist(temp, "New", ids = listOf("a"), version = 0), ids = listOf("a", "b")) }
                200 to """{"id":12,"version":1}"""
            }
        }) {} }
        assertEquals(emptyList<PendingNew>(), Lan.pending.created)
        assertEquals(listOf("a", "b"), Lan.pending.edits.getValue(12).ids)
        // the screen still open on it finds it under the Mac's number, also after a restart
        Lan.init(ctx)
        val now = listOf(Playlist(12, "New", ids = listOf("a"), version = 1))
        assertEquals(12, now.named(temp)?.id)
        // and an edit made there goes to the Mac's playlist
        assertEquals(listOf("z"), Lan.pending.edit(now[0].copy(id = temp), ids = listOf("z")).edits.getValue(12).ids)
        assertNotEquals(temp, Lan.pending.nextTemp(0))
    }

    @Test fun aNewPlaylistDeletedDuringThePushIsDeletedOnTheMac() = runBlocking {
        fresh()
        val temp = Lan.pending.nextTemp(0)
        Lan.updatePending { it.copy(created = listOf(PendingNew(temp, "New", listOf("a"), null))) }
        val calls = ArrayList<String>()
        Lan.push(fakeApi { what, _ -> calls += what; if (what.startsWith("POST")) { Lan.updatePending { it.delete(temp) }; 200 to """{"id":12,"version":1}""" } else 200 to "{}" }) {}
        assertEquals(listOf("POST /api/playlists", "DELETE /api/playlists/12"), calls)
        assertEquals(0, Lan.pending.count)
    }

    @Test fun aDeleteThatDidNotArriveStaysWaiting() = runBlocking {  // D84
        fresh()
        Lan.updatePending { it.delete(7) }
        runCatching { Lan.push(fakeApi { _, _ -> null }) {} }
        assertEquals(setOf(7), Lan.pending.deleted.toSet())
        runCatching { Lan.push(fakeApi { _, _ -> 500 to "x" }) {} }
        assertEquals(setOf(7), Lan.pending.deleted.toSet())
        Lan.push(fakeApi { _, _ -> 404 to "x" }) {}  // gone there already
        assertEquals(0, Lan.pending.count)
    }

    @Test fun aFullDiskKeepsTheEditsWrittenBefore() {  // D84
        val ctx = fresh()
        assertTrue(Lan.updatePending { it.delete(7) })
        val part = File(ctx.filesDir, "pending.json.part")
        part.mkdir()  // nothing can be written any more
        assertFalse(Lan.updatePending { it.delete(8) })
        assertEquals(setOf(7, 8), Lan.pending.deleted.toSet())  // still sent if the app stays open
        Lan.init(ctx)
        assertEquals(setOf(7), Lan.pending.deleted.toSet())
        part.delete()
    }

    @Test fun anUnreadableFileIsKeptAside() {
        val ctx = fresh()
        File(ctx.filesDir, "pending.json").writeText("{\"edits\":{\"7\"")
        Lan.init(ctx)
        assertEquals(0, Lan.pending.count)
        assertEquals("{\"edits\":{\"7\"", File(ctx.filesDir, "pending.bad.json").readText())
    }

    @Test fun aSongRemovedHereDoesNotComeBack() = runBlocking {  // D130
        fresh()
        Lan.updatePending { it.edit(base, ids = listOf("c", "a")) }  // b removed, c moved up
        var sent = ""
        Lan.push(fakeApi { _, body ->
            if (body.contains("\"base\":3")) 409 to """{"conflict":true,"playlist":${saved(listOf("a", "b", "c", "x"), 5)}}"""  // the Mac added x
            else { sent = body; 200 to saved(listOf("c", "a", "x"), 6) }
        }) {}
        assertTrue(sent, sent.contains("""["c","a","x"]"""))
        assertEquals(0, Lan.pending.count)
    }

    @Test fun merging() {
        assertEquals(listOf("c", "a", "x"), mergeSongs(listOf("a", "b", "c"), listOf("c", "a"), listOf("a", "b", "c", "x")))
        assertEquals(listOf("a", "n"), mergeSongs(listOf("a", "b"), listOf("a", "b", "n"), listOf("a")))       // b removed on the Mac
        assertEquals(listOf("a", "b"), mergeSongs(null, listOf("a"), listOf("a", "b")))                        // an older version's edit
    }
}
