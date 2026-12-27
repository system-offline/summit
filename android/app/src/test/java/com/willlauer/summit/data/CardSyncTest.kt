package com.willlauer.summit.data

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.io.IOException

/** The card sync on a scratch folder: it removes only its own files, copies first, and can be cut short anywhere. */
class CardSyncTest {
    private val root = tempDir()
    private val lib = File(root, "Summit/library.json")

    private inner class Mac(var songs: Map<String, String>, var playlists: Map<String, String> = emptyMap()) : CardSource {
        var fail: (String) -> Boolean = { false }
        var online = true
        val asked = ArrayList<String>()
        override suspend fun manifest(): CardManifest { if (!online) throw IOException("no Mac"); return CardManifest(files = songs.map { CardFile(it.key, it.value.length.toLong()) }, playlists = playlists.map { CardPlaylistFile(it.key, it.value) }, art = listOf("s1")) }
        override suspend fun library() = library(songs.keys)
        override fun song(card: String, to: File) {
            asked += card
            if (!online) throw IOException("no connection")
            if (fail(card)) { to.writeText("x"); throw IOException("bad file") }
            to.writeText(songs.getValue(card))
        }
        override fun art(id: String, to: File): Boolean { to.writeText("jpg"); return true }
        override fun alive() = online
    }
    private fun library(songs: Collection<String>) = """{"tracks":[],"card":{"files":{${songs.joinToString(",") { "\"id-$it\":\"Music/$it\"" }}}}}"""
    private fun put(rel: String, text: String) = File(root, rel).also { it.parentFile!!.mkdirs(); it.writeText(text) }
    private fun card() = root.walkTopDown().filter { it.isFile && !it.path.startsWith(File(root, "Summit").path) }.map { it.relativeTo(root).path }.toSet()
    private fun listed() = Regex("\"(Music/[^\"]+)\"").findAll(lib.readText()).map { it.groupValues[1] }.toSet()
    private fun sync(mac: CardSource, answer: CardAnswer? = null, free: () -> Long = { 1L shl 40 }) = runBlocking { CardSync.sync(root, mac, answer, free, { _, _, _ -> }) }
    /** Whatever happened: everything the card's library lists is there. */
    private fun assertPlays() = listed().forEach { assertTrue("$it is listed but not there", File(root, it).isFile) }

    @Test fun fillsAFreshCardAndLeavesWhatWasOnIt() {  // D128, D133
        put("Music/mine.mp3", "my own"); put("Documents/my list.m3u8", "mine.mp3")
        val r = sync(Mac(mapOf("A/one.mp3" to "11", "A/two.mp3" to "222"), mapOf("Gig.m3u8" to "A/one.mp3")))
        assertTrue(r.note, r.ok); assertNull(r.ask); assertEquals(0, r.errors)
        assertEquals(setOf("Music/mine.mp3", "Documents/my list.m3u8", "Music/A/one.mp3", "Music/A/two.mp3", "Documents/Gig.m3u8"), card())
        assertEquals(setOf("Music/A/one.mp3", "Music/A/two.mp3"), listed())
        // no longer picked: Summit's own go, the user's stay
        val s = sync(Mac(mapOf("A/one.mp3" to "11")))
        assertTrue(s.ok); assertNull(s.ask)
        assertEquals(setOf("Music/mine.mp3", "Documents/my list.m3u8", "Music/A/one.mp3"), card())
    }

    @Test fun anOlderCardIsAskedAbout() {  // D128: filled before there was a record
        put("Summit/library.json", library(listOf("A/one.mp3", "A/old.mp3")))
        put("Music/A/one.mp3", "11"); put("Music/A/old.mp3", "oo"); put("Music/mine.mp3", "my own"); put("Documents/my list.m3u8", "x")
        val mac = Mac(mapOf("A/one.mp3" to "11", "A/new.mp3" to "nnn"))
        val r = sync(mac)
        assertTrue(r.ok)
        assertEquals(listOf("Documents/my list.m3u8", "Music/A/old.mp3", "Music/mine.mp3"), r.ask!!.files); assertFalse(r.ask.mine)
        assertTrue(File(root, "Music/mine.mp3").isFile); assertTrue(File(root, "Music/A/new.mp3").isFile)
        // keep: remembered
        val k = sync(mac, CardAnswer(r.ask!!.files.toSet(), remove = false))
        assertNull(k.ask); assertNull(sync(mac).ask)
        assertTrue(File(root, "Music/mine.mp3").isFile)
    }

    @Test fun aYesRemovesOnlyWhatWasListed() {
        put("Summit/library.json", library(listOf("A/old.mp3"))); put("Music/A/old.mp3", "oo")
        val mac = Mac(mapOf("A/one.mp3" to "11"))
        val r = sync(mac)
        assertEquals(listOf("Music/A/old.mp3"), r.ask!!.files)
        put("Music/later.mp3", "put there since")
        val s = sync(mac, CardAnswer(r.ask!!.files.toSet(), remove = true))
        assertTrue(s.ok); assertNull(s.ask)
        assertEquals(setOf("Music/A/one.mp3", "Music/later.mp3"), card())
    }

    @Test fun aFileOfTheUsersInTheWayIsLeftAndReported() {
        put("Music/A/one.mp3", "my own version"); put("Documents/Gig.m3u8", "my own list")
        val r = sync(Mac(mapOf("A/one.mp3" to "11", "A/two.mp3" to "222"), mapOf("Gig.m3u8" to "A/two.mp3")))
        assertEquals("my own version", File(root, "Music/A/one.mp3").readText()); assertEquals("my own list", File(root, "Documents/Gig.m3u8").readText())
        assertTrue(r.note, "left 2 of your own" in r.note)
    }

    /** The Mac's list also names the user's own songs: without the record nothing on the card is Summit's to replace. */
    @Test fun aLostRecordClaimsNothing() {
        val songs = mapOf("A/one.mp3" to "11", "A/two.mp3" to "222"); val lists = mapOf("Gig.m3u8" to "A/two.mp3")
        for (rec in listOf(null, "{ damaged")) {
            put("Summit/library.json", library(songs.keys).replace("\"card\":{", "\"card\":{\"recorded\":true,"))
            put("Music/A/one.mp3", "my own version"); put("Music/A/two.mp3", "222"); put("Documents/Gig.m3u8", "my own list"); put("Music/B/mine.mp3", "m")
            File(root, "Summit/wifi_files.json").let { if (rec == null) it.delete() else it.writeText(rec) }
            val was = card()
            sync(Mac(songs, lists)); sync(Mac(emptyMap()))
            assertTrue(card().containsAll(was))
            assertEquals("my own version", File(root, "Music/A/one.mp3").readText()); assertEquals("my own list", File(root, "Documents/Gig.m3u8").readText())
        }
    }

    @Test fun losingTheWifiAnywhereLeavesACardThatPlays() {  // D127
        val old = (1..6).associate { "A/$it.mp3" to "o$it" }; val new = (4..9).associate { "A/$it.mp3" to "o$it" }
        for (at in 0..3) {
            root.listFiles()!!.forEach { it.deleteRecursively() }
            sync(Mac(old))
            val mac = Mac(new)
            var n = 0
            mac.fail = { if (n++ == at) mac.online = false; !mac.online }
            val r = sync(mac)
            assertEquals(at == 3, r.ok)
            assertPlays()
            if (at < 3) old.keys.forEach { assertTrue("$it went before the new ones were there", File(root, "Music/$it").isFile) }
            mac.online = true; mac.fail = { false }
            assertTrue(sync(mac).ok); assertPlays()
            assertEquals(new.keys.map { "Music/$it" }.toSet(), card())
        }
    }

    @Test fun aNearlyFullCardMakesJustEnoughRoom() {  // D127
        val mb = 1 shl 20
        val old = (1..4).associate { "A/$it.mp3" to "o".repeat(mb) }
        sync(Mac(old))
        val room = 10L * mb  // for 2 new songs beside the 8 MB kept free, not for 3
        val free = { room + 4L * mb - root.walkTopDown().filter { it.extension == "mp3" }.sumOf { it.length() } }
        val mac = Mac(mapOf("A/1.mp3" to "o".repeat(mb)) + (5..7).associate { "A/$it.mp3" to "n".repeat(mb) })
        mac.fail = { mac.online = false; true }  // and then the Wi-Fi goes
        assertFalse(sync(mac, free = free).ok)
        assertPlays()
        assertEquals(3, card().size)  // one song went for room, not three
        mac.online = true; mac.fail = { false }
        assertTrue(sync(mac, free = free).ok); assertPlays()
        assertEquals(mac.songs.keys.map { "Music/$it" }.toSet(), card())
        // not enough even without them: nothing is touched
        val before = card()
        val r = sync(Mac((10..40).associate { "A/$it.mp3" to "n".repeat(mb) }), free = free)
        assertFalse(r.ok); assertTrue(r.note, r.note.startsWith("Not enough space")); assertEquals(before, card()); assertPlays()
    }

    @Test fun oneBadFileIsSkippedAndReported() {  // L47
        val mac = Mac(mapOf("A/1.mp3" to "11", "A/bad.mp3" to "22", "A/3.mp3" to "33")); mac.fail = { "bad" in it }
        val r = sync(mac)
        assertTrue(r.ok); assertEquals(1, r.errors); assertTrue(r.note, "bad.mp3" in r.note)
        assertEquals(setOf("Music/A/1.mp3", "Music/A/3.mp3"), card()); assertEquals(card(), listed())
    }

    @Test fun aChangeOfCapitalsLosesNothing() {  // L46
        sync(Mac(mapOf("the band/One.mp3" to "11")))
        val mac = Mac(mapOf("The Band/One.mp3" to "11"))
        assertTrue(sync(mac).ok)
        assertEquals("11", File(root, "Music/The Band/One.mp3").readText()); assertPlays()
        assertEquals("nothing to copy", emptyList<String>(), mac.asked)
        // a new version under the other capitals
        assertTrue(sync(Mac(mapOf("THE BAND/one.mp3" to "newer"))).ok)
        assertEquals("newer", File(root, "Music/THE BAND/one.mp3").readText()); assertPlays()
        assertEquals(1, card().size)
    }

    @Test fun aLargeRemovalAsksFirst() {
        val all = (1..80).associate { "A/$it.mp3" to "x" }
        sync(Mac(all))
        val few = Mac(mapOf("A/1.mp3" to "x"))
        val r = sync(few)
        assertFalse(r.ok); assertEquals(79, r.ask!!.files.size); assertTrue(r.ask.mine); assertEquals(80, card().size)
        val kept = sync(few, CardAnswer(r.ask!!.files.toSet(), remove = false))
        assertTrue(kept.ok); assertNull(kept.ask); assertEquals(80, card().size)
    }

    @Test fun aLargeRemovalGoesAheadAfterAYes() {
        sync(Mac((1..80).associate { "A/$it.mp3" to "x" }))
        val few = Mac(mapOf("A/1.mp3" to "x"))
        val r = sync(few)
        assertTrue(sync(few, CardAnswer(r.ask!!.files.toSet(), remove = true)).ok)
        assertEquals(setOf("Music/A/1.mp3"), card())
    }
}
