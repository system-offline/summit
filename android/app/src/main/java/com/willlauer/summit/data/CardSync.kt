package com.willlauer.summit.data

import android.content.Context
import android.os.StatFs
import com.willlauer.summit.SummitApp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.text.Normalizer
import java.util.Locale
import java.util.concurrent.TimeUnit

/** Files on the card waiting for an answer: remove them, or keep them. [mine]: Summit put them there, but there are so
 *  many that the selection on the Mac may be wrong; otherwise Summit has no record of putting them there. */
data class CardAsk(val files: List<String>, val mine: Boolean)
/** The answer to a [CardAsk]: it covers exactly the files that were listed. */
data class CardAnswer(val files: Set<String>, val remove: Boolean)

/** What a card sync gets from the Mac. */
interface CardSource {
    suspend fun manifest(): CardManifest
    suspend fun library(): String
    /** Write the song [card] to [to]; throws when the Mac can't be read or the file can't be written. */
    fun song(card: String, to: File)
    /** Write a cover to [to]; false when the song has none. */
    fun art(id: String, to: File): Boolean
    /** Does the Mac still answer? */
    fun alive(): Boolean
}

/**
 * The FiiO card over Wi-Fi (the Mac's side: perform/server devsync.rs): makes this player's microSD card what the Mac's
 * cable sync makes it. The selection picked in Sync › FiiO on the Mac, as the original files (lossless) under Music/,
 * compared by path and size like the cable sync; each picked playlist as Documents/<name>.m3u8; Summit/art/; and
 * Summit/library.json, which the app plays the card from (data/Card.kt).
 *
 * Download only. Nothing on the card goes back to the Mac: Summit playlist and like edits travel through Lan.push, and
 * rekordbox's playlists only ever come down.
 *
 * - It removes only what Summit put on the card. Summit/wifi_files.json is the record of that; anything else that isn't
 *   in the selection (a card filled before the record existed) is listed in the app, and goes only after a yes.
 * - It copies first and removes last, and library.json never lists a song that isn't there, so a sync cut short at any
 *   point leaves a card that plays. Only when the new songs don't fit beside the old ones do some old ones go first.
 * - A file that can't be copied is skipped and reported; the rest goes on.
 */
object CardSync {
    /** The Mac's AUDIO_EXTS and SKIP_TOPLEVEL: what counts as the card's music, and folders never entered. */
    private val AUDIO = setOf("mp3", "m4a", "wav", "aiff", "aif", "flac", "ogg", "opus", "aac", "alac")
    private val SKIP = setOf("PIONEER", "Contents", ".Spotlight-V100", ".fseventsd", ".TemporaryItems", "LOST.DIR")
    /** A sync that would delete more than this many files, and more than a quarter of the card's music, asks first. */
    private const val ASK_ABOVE = 50
    /** Room left free on the card. */
    private const val SPARE = 8L shl 20
    private val json = Json { ignoreUnknownKeys = true }

    /** What Summit has put on the card (paths from its root), and what's the user's: files they said to keep, and songs
     *  that were there before Summit wanted them. asked: files a sync asked about that nobody has answered for yet. */
    @Serializable
    internal data class Record(val version: Int = 1, val files: Set<String> = emptySet(), val kept: Set<String> = emptySet(), val asked: Set<String> = emptySet())

    /** ok: the card matches the Mac's selection (errors: files that didn't make it). ask: files waiting for an answer. */
    data class Outcome(val ok: Boolean, val note: String, val ask: CardAsk? = null, val errors: Int = 0)

    /** The card to sync: one that already holds a Summit library, or with [setup] any removable card. */
    fun root(ctx: Context, setup: Boolean): File? = Card.libraryFile(ctx)?.parentFile?.parentFile ?: if (setup) Card.removable(ctx) else null

    fun human(n: Long): String {
        var v = n.toDouble(); var i = 0
        val u = listOf("B", "KB", "MB", "GB", "TB")
        while (v >= 1000 && i < u.size - 1) { v /= 1000; i++ }
        return if (i == 0) "$n B" else String.format(Locale.ROOT, if (v < 10) "%.1f %s" else "%.0f %s", v, u[i])
    }

    /** A path as the card may spell it: without capitals, accents composed. */
    private fun key(rel: String) = Normalizer.normalize(rel, Normalizer.Form.NFC).lowercase(Locale.ROOT)
    private fun isPlaylist(f: File) = f.isFile && !f.name.startsWith("._") && f.extension.lowercase(Locale.ROOT).let { it == "m3u" || it == "m3u8" }

    /** [f], or an exception when it isn't inside [dir]: the card's own folders are all this ever touches. */
    private fun inside(dir: File, f: File): File {
        val d = dir.canonicalPath
        val c = f.canonicalPath
        if (c != d && !c.startsWith(d + File.separator)) throw IOException("refusing to touch ${f.path}: outside ${dir.path}")
        return f
    }
    private fun same(a: File, b: File) = runCatching { Files.isSameFile(a.toPath(), b.toPath()) }.getOrDefault(false)

    /** Write [dst] through a .part file, so it's always whole: the old one or the new one. */
    private fun whole(dst: File, write: (File) -> Unit) {
        val part = File(dst.path + ".part")
        dst.parentFile?.mkdirs()
        try { write(part); Files.move(part.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING) }
        catch (e: Exception) { part.delete(); throw e }
    }
    private fun text(dst: File, s: String) = whole(dst) { p -> p.outputStream().use { it.write(s.toByteArray()); it.fd.sync() } }

    private fun songs(lib: JsonObject?) = (lib?.get("card") as? JsonObject)?.get("files") as? JsonObject
    /** [lib] with only the songs on the card whose path passes [keep]. */
    private fun listing(lib: JsonObject, keep: (String) -> Boolean): JsonObject {
        val files = songs(lib) ?: return lib
        val card = lib["card"]!!.jsonObject
        return JsonObject(lib + ("card" to JsonObject(card + ("files" to JsonObject(files.filterValues { v -> (v as? JsonPrimitive)?.contentOrNull?.let(keep) == true })))))
    }

    /** One card sync; null when this device has no Summit card (a phone). [setup]: fill a removable card that Summit
     *  hasn't synced yet. [answer]: what to do with the files an earlier run asked about. */
    suspend fun run(app: SummitApp, api: Api, setup: Boolean, answer: CardAnswer?, progress: (note: String, done: Int, total: Int) -> Unit): Outcome? = withContext(Dispatchers.IO) {
        val root = root(app, setup) ?: return@withContext null
        if (!Card.hasAccess()) return@withContext Outcome(false, "Allow All files access (Settings › Card) to sync the card")
        sync(root, mac(app, api), answer, { StatFs(root.path).availableBytes }, progress) { report ->
            val st = StatFs(root.path)
            runCatching { api.cardReport(JsonObject(report + buildJsonObject { put("free", st.availableBytes); put("capacity", st.totalBytes) })) }
        }
    }

    private fun mac(app: SummitApp, api: Api) = object : CardSource {
        private val client = app.http.newBuilder().readTimeout(120, TimeUnit.SECONDS).build()
        private val quick = app.http.newBuilder().connectTimeout(3, TimeUnit.SECONDS).readTimeout(5, TimeUnit.SECONDS).build()
        private fun get(url: String, to: File): Boolean = client.newCall(Request.Builder().url(url).build()).execute().use { r ->
            if (r.code == 404) return false
            if (!r.isSuccessful) throw IOException("HTTP ${r.code} from the Mac")
            r.body.byteStream().use { input -> to.outputStream().use { out -> input.copyTo(out, 1 shl 18) } }
            true
        }
        override suspend fun manifest() = api.cardManifest()
        override suspend fun library() = api.cardLibraryRaw()
        override fun song(card: String, to: File) { if (!get(api.cardFileUrl(card), to)) throw IOException("the Mac doesn't have it any more") }
        override fun art(id: String, to: File) = get("${api.base}/art/$id?s=256", to)
        // The first try can meet the network just as it comes back.
        override fun alive() = (1..2).any { runCatching { quick.newCall(Request.Builder().url("${api.base}/api/version").build()).execute().use { it.isSuccessful } }.getOrDefault(false) }
    }

    /** The sync itself, on any folder ([root]). */
    internal suspend fun sync(root: File, mac: CardSource, answer: CardAnswer?, free: () -> Long, progress: (note: String, done: Int, total: Int) -> Unit,
                              report: suspend (JsonObject) -> Unit = {}): Outcome {
        val music = File(root, "Music")
        val docs = File(root, "Documents")
        val appDir = File(root, "Summit")
        val artDir = File(appDir, "art")
        val libFile = File(appDir, "library.json")
        val recFile = File(appDir, "wifi_files.json")
        fun rel(f: File) = f.relativeTo(root).invariantSeparatorsPath
        fun at(rel: String) = File(root, rel)

        // Everything the Mac knows comes first: from here on only the songs and covers need the Wi-Fi.
        progress("Asking the Mac what the card should hold…", 0, 0)
        val m = mac.manifest()
        val newLib = json.parseToJsonElement(mac.library()).jsonObject

        val oldRec = if (recFile.isFile) runCatching { json.decodeFromString(Record.serializer(), recFile.readText()) }.getOrNull() else null
        val oldLib = if (libFile.isFile) runCatching { json.parseToJsonElement(libFile.readText()).jsonObject }.getOrNull() else null
        // A library from the time of the record says so. If the record is lost then, the list proves nothing (it may also
        // name the user's own songs): everything on the card counts as theirs.
        val before = oldLib != null && ((oldLib["card"] as? JsonObject)?.get("recorded") as? JsonPrimitive)?.contentOrNull != "true"
        val listed = songs(oldLib).takeIf { before }?.values?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }.orEmpty().map(::key).toSet()
        val ours = oldRec?.files.orEmpty().toMutableSet()
        if (answer?.remove == false) ours -= answer.files  // to keep: the user's from now on
        val oursKey = ours.map(::key).toMutableSet()
        val kept = oldRec?.kept.orEmpty().toMutableSet()
        if (answer?.remove == false) kept += answer.files
        val keptKey = kept.map(::key).toMutableSet()
        fun yoursToKeep(f: File) { val r = rel(f); if (keptKey.add(key(r))) kept += r }
        fun claim(f: File) { val r = rel(f); if (oursKey.add(key(r))) ours += r }
        fun mine(f: File) = key(rel(f)) in oursKey
        val asked = oldRec?.asked.orEmpty().map(::key).toSet()
        val unknown = ArrayList<File>()  // not known to be Summit's, so only removed after a yes
        fun save() = text(recFile, json.encodeToString(Record.serializer(), Record(files = ours, kept = kept, asked = unknown.map(::rel).toSet())))
        // The cable sync leaves no record, but it does list its songs in library.json.
        fun placed(f: File) = mine(f) || key(rel(f)).let { it in listed && it !in keptKey }

        // On the card now: its music as the cable sync counts it. What an interrupted copy of ours left behind goes.
        val have = HashMap<String, File>()
        if (music.isDirectory) music.walkTopDown().onEnter { it == music || it.name !in SKIP }.forEach { f ->
            if (!f.isFile || f.name.startsWith("._")) return@forEach
            if (f.name.endsWith(".part")) { if (key(rel(f).removeSuffix(".part")) in oursKey) inside(music, f).delete(); return@forEach }
            if (f.extension.lowercase(Locale.ROOT) in AUDIO) have[key(f.relativeTo(music).path)] = f
        }
        val want = m.files.map { key(it.card) }.toSet()
        val keep = m.keep.map(::key).toSet()

        // What to copy. A song that's there under other capitals is there; where capitals matter, it's renamed.
        val add = ArrayList<CardFile>(); val rename = ArrayList<Pair<File, File>>(); val yours = ArrayList<String>()
        for (f in m.files) {
            val dst = inside(music, File(music, f.card))
            val now = dst.takeIf { it.isFile } ?: have[key(f.card)]
            when {
                now == null -> add += f
                now.length() == f.size -> if (dst.isFile) { if (placed(now)) claim(now) else yoursToKeep(now) } else if (placed(now)) rename += now to dst else add += f
                placed(now) -> add += f
                else -> yours += f.card  // the user's own file, with this name
            }
        }
        // What to remove: ours without asking, unless it's a large part of the card; the rest only after a yes.
        val extra = have.filterKeys { it !in want && it !in keep }.values
        val del = extra.filter(::mine).toMutableList()
        if (oldRec != null || oldLib != null) unknown += extra.filter { !mine(it) && (oldRec == null || key(rel(it)).let { k -> k in listed || k in asked }) }
        val names = m.playlists.map { key(it.file) }.toSet()
        (docs.listFiles().orEmpty().filter { isPlaylist(it) && key(it.name) !in names } + music.listFiles().orEmpty().filter { isPlaylist(it) }).forEach {
            if (mine(it)) del += it else if (oldRec == null && oldLib != null || key(rel(it)) in asked) unknown += it
        }
        if (answer?.remove == true) { val yes = unknown.filter { rel(it) in answer.files }; del += yes; unknown -= yes.toSet() }
        unknown.removeAll { key(rel(it)) in keptKey }
        val large = del.filter { rel(it) !in answer?.files.orEmpty() || answer?.remove != true }
        if (large.size > ASK_ABOVE && large.size * 4 > have.size)
            return Outcome(false, "This sync would remove ${large.size} of the ${have.size} files on the card. " +
                "If that's not what you picked in Sync › FiiO on the Mac, fix it there; otherwise confirm.", CardAsk(large.map(::rel).sorted(), mine = true))

        var errors = 0; var removed = 0
        val failed = ArrayList<String>()
        fun remove(f: File) {
            if (!f.exists()) return
            if (!inside(root, f).delete()) { errors++; failed += f.name; return }
            removed++
            ours.removeAll { key(it) == key(rel(f)) }; oursKey -= key(rel(f))
            var d = f.parentFile  // folders it leaves empty
            while (d != null && d != music && d != docs && d != root && d.list()?.isEmpty() == true) { val up = d.parentFile; d.delete(); d = up }
        }

        // Room: the new songs beside the old ones. If they don't fit, as many old ones as it takes go first, off the
        // library before off the card.
        fun old(f: CardFile) = (File(music, f.card).takeIf { it.isFile } ?: have[key(f.card)])?.length() ?: 0L
        val need = add.sumOf { (it.size - old(it)).coerceAtLeast(0) } + (add.maxOfOrNull { old(it) } ?: 0L) + SPARE
        val room = free()
        val first = ArrayList<File>()
        if (add.isNotEmpty() && need > room) {
            var got = room
            for (f in del) { if (got >= need) break; first += f; got += f.length() }
            if (got < need) return Outcome(false, "Not enough space on the card: it needs ${human(need - del.sumOf { it.length() })} and has ${human(room)} free",
                unknown.takeIf { it.isNotEmpty() }?.let { CardAsk(it.map(::rel).sorted(), mine = false) })
        }

        // The record before the files: whatever happens next, Summit knows these are its own.
        add.forEach { claim(File(music, it.card)) }
        rename.forEach { claim(it.second) }
        // A playlist file that's there and not known as ours is the user's, whatever its name. On a card filled before
        // the record, the ones with these names are the cable sync's.
        val lists = m.playlists.filter { p ->
            val f = File(docs, p.file)
            when {
                f.parentFile?.canonicalPath != docs.canonicalPath -> false
                !f.exists() || mine(f) || (oldRec == null && before) || runCatching { f.readText() }.getOrNull() == p.text -> { claim(f); true }
                else -> { yours += p.file; false }
            }
        }
        appDir.mkdirs()
        save()
        if (first.isNotEmpty()) {
            if (oldLib != null) { val gone = first.map { key(rel(it)) }.toSet(); text(libFile, listing(oldLib) { key(it) !in gone }.toString()) }
            first.forEachIndexed { k, f -> progress("Making room: removing songs no longer picked", k, first.size); remove(f) }
            del -= first.toSet()
            save()
        }

        var copied = 0
        var missing = 0
        var copiedBytes = 0L
        var stopped: String? = null
        val total = add.sumOf { it.size }
        for ((k, f) in add.withIndex()) {
            progress("Copying lossless files: ${human(copiedBytes)} of ${human(total)}", k, add.size)
            val dst = File(music, f.card)
            val other = if (dst.exists()) null else have[key(f.card)]
            try {
                whole(dst) { part -> mac.song(f.card, part); if (part.length() != f.size) throw IOException("came in with the wrong size") }
                // the old copy under other capitals, where the card tells them apart
                if (other != null && placed(other) && other.exists() && !same(other, dst)) inside(music, other).delete()
                copied++; copiedBytes += f.size
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errors++; missing++; failed += f.card.substringAfterLast('/')
                stopped = when {
                    !root.isDirectory || !appDir.isDirectory -> "The card was taken out"
                    !mac.alive() -> "Lost the Mac"
                    free() < SPARE -> "The card is full"
                    else -> null  // only this file: go on
                }
                if (stopped != null) break
            }
        }
        if (stopped != null) return Outcome(false, "$stopped after $copied of ${add.size} files. Everything the card lists still plays; the next sync carries on from here.", errors = errors)

        for ((from, to) in rename) try { to.parentFile?.mkdirs(); Files.move(inside(music, from).toPath(), to.toPath()) } catch (e: IOException) { errors++; missing++; failed += to.name }
        progress("Writing playlists", 0, 0)
        docs.mkdirs()
        for (p in lists) try { text(File(docs, p.file), p.text) } catch (e: IOException) { errors++; failed += p.file }

        val haveArt = artDir.list().orEmpty().toSet()
        val todoArt = m.art.filter { "$it.jpg" !in haveArt }
        for ((k, sid) in todoArt.withIndex()) {
            progress("Cover art", k, todoArt.size)
            try { whole(inside(artDir, File(artDir, "$sid.jpg"))) { part -> if (!mac.art(sid, part)) throw NoArt() } }
            catch (e: NoArt) { } catch (e: IOException) { if (!mac.alive()) break }  // covers can wait for the next sync
        }

        progress("Writing the card's library", 0, 0)
        text(libFile, listing(newLib) { at(it).isFile }.toString())
        save()
        // Last: nothing lists these any more.
        del.forEachIndexed { k, f -> progress("Removing songs no longer picked", k, del.size); remove(f) }
        val artIds = m.art.toSet()
        haveArt.filter { it.endsWith(".jpg") && it.removeSuffix(".jpg") !in artIds }.forEach { inside(artDir, File(artDir, it)).delete() }
        save()

        val ask = unknown.takeIf { it.isNotEmpty() }?.let { CardAsk(it.map(::rel).sorted(), mine = false) }
        fun some(l: List<String>) = l.take(3).joinToString(", ") + if (l.size > 3) "…" else ""
        val note = (if (copied == 0 && removed == 0 && errors == 0) "${m.files.size} tracks on the card, up to date"
            else "${m.files.size - missing} tracks on the card · copied $copied (${human(copiedBytes)}), removed $removed") +
            (if (errors > 0) " · $errors didn't make it (${some(failed)}); the next sync tries again" else "") +
            (if (yours.isNotEmpty()) " · left ${yours.size} of your own files that have the same name as a synced one (${some(yours)})" else "")
        report(buildJsonObject {
            put("status", if (errors == 0) "ok" else "partial"); put("note", note)
            put("added", copied); put("added_bytes", copiedBytes); put("deleted", removed); put("playlists", m.playlists.size)
            put("errors", errors); put("tracks", m.files.size); put("pending_delete", ask?.files?.size ?: 0)
        })
        return Outcome(true, note, ask, errors)
    }

    private class NoArt : IOException()
}
