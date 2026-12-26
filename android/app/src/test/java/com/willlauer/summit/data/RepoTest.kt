package com.willlauer.summit.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.delay
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import org.junit.Assert.*
import org.junit.Test

/** The phone without a card: every change goes to the Mac at once, and says so only when it got there. */
class RepoTest {
    private class Mac(var ids: List<String> = listOf("a", "b", "c", "d"), var version: Int = 1, var up: Boolean = true, var wait: Long = 0) {
        val puts = java.util.Collections.synchronizedList(ArrayList<List<String>>())
        val api = fakeApi { what, body ->
            if (!up) null else {
                if (wait > 0) Thread.sleep(wait)
                if (what.startsWith("PUT")) {
                    val base = Regex("\"base\":(\\d+)").find(body)!!.groupValues[1].toInt()
                    val want = Regex("\"ids\":\\[(.*?)]").find(body)?.groupValues?.get(1)?.split(',')?.map { it.trim('"') }
                    if (base != version) 409 to """{"conflict":true,"playlist":${json()}}"""
                    else { if (want != null) { ids = want; puts += want }; version++; 200 to json() }
                } else 200 to "{}"
            }
        }
        fun json() = """{"id":7,"name":"Gig","ids":[${ids.joinToString(",") { "\"$it\"" }}],"version":$version}"""
    }
    private fun repo(mac: Mac, scope: CoroutineScope): Pair<Repo, ArrayList<String>> {
        Lan.init(FakeContext())
        val r = Repo(FakeContext(), mac.api, scope)
        r.api.base = "http://mac.test"
        r.playlists.value = listOf(Playlist(7, "Gig", ids = mac.ids, version = mac.version))
        r.status.value = Status.Ready
        return r to ArrayList()
    }
    private fun lib(vararg ids: String) = Library(LibraryPayload(ids.map { Track(it, artist = "A & A", title = it) }))

    @Test fun aFailedSaveSaysSo() = runBlocking {  // D82
        val mac = Mac(up = false); val (r, _) = repo(mac, this)
        assertNull(r.add(7, listOf("x")))
        assertFalse(r.rename(7, "Other")); assertFalse(r.delete(7)); assertFalse(r.remove(7, "a")); assertFalse(r.move(7, 2))
        assertNull(r.create("New"))
        assertEquals("Gig" to listOf("a", "b", "c", "d"), r.playlists.value.single().let { it.name to it.ids })
        mac.up = true
        assertEquals(1, r.add(7, listOf("x", "a")))
        assertEquals(listOf("a", "b", "c", "d", "x"), r.playlist(7)!!.ids)
    }

    @Test fun twoQuickReordersBothCount() = runBlocking {  // D88
        val mac = Mac(wait = 60); val (r, _) = repo(mac, this)
        val one = async(start = CoroutineStart.UNDISPATCHED) { r.reorder(7, listOf("b", "a", "c", "d")) }
        assertEquals(listOf("b", "a", "c", "d"), r.playlist(7)!!.ids)  // shown at once
        delay(20)
        val two = async(start = CoroutineStart.UNDISPATCHED) { r.reorder(7, listOf("b", "a", "d", "c")) }
        assertTrue(one.await()); assertTrue(two.await())
        assertEquals(listOf("b", "a", "d", "c"), mac.ids)
        assertEquals(listOf("b", "a", "d", "c"), r.playlist(7)!!.ids)
        assertEquals(mac.version, r.playlist(7)!!.version)
    }

    @Test fun aFailedReorderIsPutBack() = runBlocking {  // D88
        val mac = Mac(up = false); val (r, _) = repo(mac, this)
        assertFalse(r.reorder(7, listOf("d", "c", "b", "a")))
        assertEquals(listOf("a", "b", "c", "d"), r.playlist(7)!!.ids)
    }

    @Test fun anAddDuringAReorderKeepsBoth() = runBlocking {
        val mac = Mac(wait = 60); val (r, _) = repo(mac, this)
        val one = async(start = CoroutineStart.UNDISPATCHED) { r.reorder(7, listOf("b", "a", "c", "d")) }
        val two = async(start = CoroutineStart.UNDISPATCHED) { r.add(7, listOf("x")) }
        assertTrue(one.await()); assertEquals(1, two.await())
        assertEquals(listOf("b", "a", "c", "d", "x"), mac.ids)
        assertEquals(mac.ids, r.playlist(7)!!.ids)
    }

    @Test fun leavingAScreenIsNoFailure() = runBlocking {  // D191
        val mac = Mac(wait = 200); val (r, said) = repo(mac, this)
        r.lib.value = lib("a", "b")
        val listen = launch(start = CoroutineStart.UNDISPATCHED) { r.messages.collect { said += it.text } }
        val asking = launch(start = CoroutineStart.UNDISPATCHED) { r.neighbors("a") }
        delay(30); asking.cancel(); asking.join(); delay(250)
        listen.cancel()
        assertEquals(emptyList<String>(), said)
    }

    @Test fun similarSongsAreIdsWhateverTheLibraryDoes() = runBlocking {  // D134, D78
        val old = lib("a", "b", "c"); val new = lib("0", "a", "b", "c")
        val ids = Json.parseToJsonElement("""["b","c"]""") as JsonArray
        assertEquals(listOf("b", "c"), trackIds(ids, new))
        assertEquals(listOf("b", "c"), trackIds(Json.parseToJsonElement("[1,2]") as JsonArray, old))  // a Mac that sends positions
        assertEquals("a", new["a"]!!.id); assertNull(new["zz"]); assertNull(new[null])
        assertEquals(listOf("0", "a", "b", "c"), new.byTitle)
        assertEquals(listOf("0", "a", "b", "c"), new.artists.single().tracks)  // "A & A": once each
    }

    @Test fun oneCopyOfASong() {  // L60, D187
        val ids = listOf("a", "b", "a", "c")
        assertEquals(listOf("a#0", "b#0", "a#1", "c#0"), slots(ids).map { it.key })
        assertEquals(listOf("a", "b", "c"), without(ids, "a", 1))
        assertEquals(listOf("b", "c"), without(ids, "a", null))
        // "gone" isn't in this library, so the screen doesn't show it: it keeps its place
        val held = listOf("a", "gone", "b", "c"); val known = { id: String -> id != "gone" }
        assertEquals(held, reordered(held, listOf("a", "b", "c"), known))
        assertEquals(listOf("c", "gone", "a", "b"), reordered(held, listOf("c", "a", "b"), known))
    }

    @Test fun noInstallOverMusic() {  // D131
        assertNotNull(installRefusal(mix = true, playing = false))
        assertNotNull(installRefusal(mix = false, playing = true))
        assertNull(installRefusal(mix = false, playing = false))
    }
}
