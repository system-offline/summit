package com.willlauer.summit.data

import android.content.Context
import android.os.StatFs
import com.willlauer.summit.SummitApp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.text.Normalizer
import java.util.Locale
import java.util.concurrent.TimeUnit

/**
 * The FiiO card over Wi-Fi (src/summit/sync/wifi.py): makes this player's microSD card what the Mac's cable sync
 * (src/summit/sync/fiio.py) makes it. The selection picked in Sync › FiiO on the Mac, as the original files (lossless)
 * under Music/, compared by path and size like the cable sync; each picked playlist as Documents/<name>.m3u8;
 * Summit/art/; and last Summit/library.json, which the app plays the card from (data/Card.kt).
 *
 * Download only. Nothing on the card goes back to the Mac: Summit playlist and like edits travel through Lan.push, and
 * rekordbox's playlists only ever come down. It writes and deletes only inside the card's Music/, Documents/ (.m3u8)
 * and Summit/ folders, and a sync that would delete a large part of the card's music stops and asks first.
 */
object CardSync {
    /** The Mac's rekordbox_sd.AUDIO_EXTS and SKIP_TOPLEVEL: what counts as the card's music, and folders never entered. */
    private val AUDIO = setOf("mp3", "m4a", "wav", "aiff", "aif", "flac", "ogg", "opus", "aac", "alac")
    private val SKIP = setOf("PIONEER", "Contents", ".Spotlight-V100", ".fseventsd", ".TemporaryItems", "LOST.DIR")
    /** A sync that would delete more than this many files, and more than a quarter of the card's music, asks first. */
    private const val ASK_ABOVE = 50

    /** ok: the card matches the Mac's selection (errors: files that didn't make it). confirm: deletions waiting for an OK. */
    data class Outcome(val ok: Boolean, val note: String, val confirm: Int = 0, val errors: Int = 0)

    /** The card to sync: one that already holds a Summit library, or with [setup] any removable card. */
    fun root(ctx: Context, setup: Boolean): File? = Card.libraryFile(ctx)?.parentFile?.parentFile ?: if (setup) Card.removable(ctx) else null

    fun human(n: Long): String {
        var v = n.toDouble(); var i = 0
        val u = listOf("B", "KB", "MB", "GB", "TB")
        while (v >= 1000 && i < u.size - 1) { v /= 1000; i++ }
        return if (i == 0) "$n B" else String.format(Locale.ROOT, if (v < 10) "%.1f %s" else "%.0f %s", v, u[i])
    }

    private fun key(rel: String) = Normalizer.normalize(rel, Normalizer.Form.NFC).lowercase(Locale.ROOT)
    private fun isPlaylist(f: File) = f.isFile && !f.name.startsWith("._") && f.extension.lowercase(Locale.ROOT).let { it == "m3u" || it == "m3u8" }

    /** [f], or an exception when it isn't inside [dir]: the card's own folders are all this ever touches. */
    private fun inside(dir: File, f: File): File {
        val d = dir.canonicalPath
        val c = f.canonicalPath
        if (c != d && !c.startsWith(d + File.separator)) throw IOException("refusing to touch ${f.path}: outside ${dir.path}")
        return f
    }

    private fun replace(part: File, dst: File) { Files.move(part.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING) }

    /** Write [dst] from a GET of [url] through a .part file; false when the Mac says it's not there (404). */
    private fun fetch(app: SummitApp, url: String, dst: File, size: Long? = null): Boolean {
        val part = File(dst.path + ".part")
        dst.parentFile?.mkdirs()
        val client = app.http.newBuilder().readTimeout(120, TimeUnit.SECONDS).build()
        try {
            client.newCall(Request.Builder().url(url).build()).execute().use { r ->
                if (r.code == 404) return false
                if (!r.isSuccessful) throw IOException("HTTP ${r.code} from the Mac")
                r.body.byteStream().use { input -> part.outputStream().use { out -> input.copyTo(out, 1 shl 18) } }
            }
            if (size != null && part.length() != size) { part.delete(); return false }
            replace(part, dst)
            return true
        } catch (e: IOException) {
            part.delete()
            throw e  // the Wi-Fi went, or the Mac stopped: end this sync; the next one carries on from here
        }
    }

    /**
     * One card sync; null when this device has no Summit card (a phone). [setup]: fill a removable card that Summit
     * hasn't synced yet. [confirmDeletes]: go ahead with a large deletion that an earlier run asked about.
     */
    suspend fun run(app: SummitApp, api: Api, setup: Boolean, confirmDeletes: Boolean,
                    progress: (note: String, done: Int, total: Int) -> Unit): Outcome? = withContext(Dispatchers.IO) {
        val root = root(app, setup) ?: return@withContext null
        if (!Card.hasAccess()) return@withContext Outcome(false, "Allow All files access (Settings › Card) to sync the card")
        val music = File(root, "Music")
        val docs = File(root, "Documents")
        val appDir = File(root, "Summit")
        val artDir = File(appDir, "art")
        progress("Asking the Mac what the card should hold…", 0, 0)
        val m = api.cardManifest()

        // On the card now: its music as the cable sync counts it; leftovers of an interrupted sync go.
        val have = HashMap<String, File>()
        if (music.isDirectory) music.walkTopDown().onEnter { it == music || it.name !in SKIP }.forEach { f ->
            if (!f.isFile) return@forEach
            if (f.name.endsWith(".part")) { inside(music, f).delete(); return@forEach }
            if (!f.name.startsWith("._") && f.extension.lowercase(Locale.ROOT) in AUDIO) have[key(f.relativeTo(music).path)] = f
        }
        val want = m.files.associateBy { key(it.card) }
        val keep = m.keep.map(::key).toSet()
        val add = m.files.filter { have[key(it.card)]?.length() != it.size }
        val del = have.filterKeys { it !in want && it !in keep }.values.toList()
        if (del.size > ASK_ABOVE && del.size * 4 > have.size && !confirmDeletes)
            return@withContext Outcome(false, "This sync would remove ${del.size} of the ${have.size} files on the card. " +
                "If that's not what you picked in Sync › FiiO on the Mac, fix it there; otherwise confirm.", confirm = del.size)
        val need = add.sumOf { it.size } - add.sumOf { have[key(it.card)]?.length() ?: 0L } - del.sumOf { it.length() }
        val free = StatFs(root.path).availableBytes
        if (need > free) return@withContext Outcome(false, "Not enough space on the card: it needs ${human(need)} more and has ${human(free)} free")

        var errors = 0
        var copied = 0
        var copiedBytes = 0L
        del.forEachIndexed { k, f ->
            progress("Removing songs no longer picked", k, del.size)
            if (!inside(music, f).delete()) errors++
        }
        val total = add.sumOf { it.size }
        add.forEachIndexed { k, f ->
            progress("Copying lossless files: ${human(copiedBytes)} of ${human(total)}", k, add.size)
            val dst = inside(music, File(music, f.card))
            val old = have[key(f.card)]
            if (fetch(app, api.cardFileUrl(f.card), dst, f.size)) {
                if (old != null && old.path != dst.path) inside(music, old).delete()  // the old copy under another case
                copied++
                copiedBytes += f.size
            } else errors++
        }

        progress("Writing playlists", 0, 0)
        docs.mkdirs()
        for (p in m.playlists) {
            val f = File(docs, p.file)
            if (f.parentFile?.canonicalPath != docs.canonicalPath) { errors++; continue }
            try { val part = File(f.path + ".part"); part.writeText(p.text); replace(part, f) } catch (e: IOException) { errors++ }
        }
        val names = m.playlists.map { it.file }.toSet()
        docs.listFiles().orEmpty().filter { isPlaylist(it) && it.name !in names }.forEach { inside(docs, it).delete() }
        music.listFiles().orEmpty().filter { isPlaylist(it) }.forEach { inside(music, it).delete() }  // old ones the cable sync also clears

        val haveArt = artDir.list().orEmpty().toSet()
        val todoArt = m.art.filter { "$it.jpg" !in haveArt }
        todoArt.forEachIndexed { k, sid ->
            progress("Cover art", k, todoArt.size)
            fetch(app, "${api.base}/art/$sid?s=256", inside(artDir, File(artDir, "$sid.jpg")))
        }
        val artIds = m.art.toSet()
        haveArt.filter { it.endsWith(".jpg") && it.removeSuffix(".jpg") !in artIds }.forEach { inside(artDir, File(artDir, it)).delete() }

        progress("Writing the card's library", 0, 0)
        appDir.mkdirs()
        val lib = File(appDir, "library.json")
        val part = File(appDir, "library.json.part")
        part.writeText(api.cardLibraryRaw())
        replace(part, lib)
        if (music.isDirectory) music.walkBottomUp().onEnter { it == music || it.name !in SKIP }
            .filter { it.isDirectory && it != music && it.list()?.isEmpty() == true }.forEach { inside(music, it).delete() }

        val st = StatFs(root.path)
        val note = if (copied == 0 && del.isEmpty() && errors == 0) "${m.files.size} tracks on the card, up to date"
            else "${m.files.size} tracks on the card · copied $copied (${human(copiedBytes)}), removed ${del.size}" +
                if (errors > 0) " · $errors didn't make it (they'll be retried next sync)" else ""
        runCatching {
            api.cardReport(buildJsonObject {
                put("status", if (errors == 0) "ok" else "partial"); put("note", note)
                put("added", copied); put("added_bytes", copiedBytes); put("deleted", del.size); put("playlists", m.playlists.size)
                put("errors", errors); put("tracks", m.files.size); put("free", st.availableBytes); put("capacity", st.totalBytes)
            })
        }
        Outcome(true, note, errors = errors)
    }
}
