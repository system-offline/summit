package com.willlauer.summit.data

import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

sealed interface Status {
    data object Loading : Status
    data object Ready : Status
    data class Offline(val message: String) : Status   // showing the cached library; the server isn't reachable
    data class Failed(val message: String) : Status    // nothing to show
    data object Local : Status                          // a synced card (the JM21): everything from the card, no network
}

/** A line at the bottom of the screen; with [action], a button that runs [run]. */
data class Message(val text: String, val action: String? = null, val run: () -> Unit = {})

/**
 * App state shared by every screen: the library (cached on disk so the app opens instantly, then refreshed),
 * playlists, likes, the playlist being built ("active"), and map preferences. Playlist writes carry the version they
 * were based on; if the desktop changed the playlist meanwhile, edits are re-applied to the current version.
 */
class Repo(private val ctx: Context, val api: Api, private val scope: CoroutineScope) {
    private val prefs = ctx.getSharedPreferences("summit", Context.MODE_PRIVATE)
    private val cacheFile = File(ctx.filesDir, "library.json")

    val lib = MutableStateFlow<Library?>(null)
    val status = MutableStateFlow<Status>(Status.Loading)
    val playlists = MutableStateFlow<List<Playlist>>(emptyList())
    val folders = MutableStateFlow<List<Folder>>(emptyList())
    val closedFolders = MutableStateFlow(prefs.getStringSet("closedFolders", emptySet())!!.mapNotNull { it.toIntOrNull() }.toSet())
    val liked = MutableStateFlow<List<String>>(emptyList())         // track ids, most recent first
    val active = MutableStateFlow(prefs.getInt("active", -1).takeIf { it >= 0 })
    val space = MutableStateFlow(prefs.getString("space", null) ?: "combined")
    val view3d = MutableStateFlow(prefs.getBoolean("3d", false))
    /** How many "Sounds like" results search shows. */
    val vibeResults = MutableStateFlow(prefs.getInt("vibeResults", 30))
    fun setVibeResults(n: Int) { vibeResults.value = n; prefs.edit().putInt("vibeResults", n).apply() }
    /** How many tracks "Similar to" lists. */
    val similarResults = MutableStateFlow(prefs.getInt("similarResults", 25))
    fun setSimilarResults(n: Int) { similarResults.value = n; prefs.edit().putInt("similarResults", n).apply() }
    var lookKey: String
        get() = prefs.getString("look", null) ?: "pixel"
        set(v) { prefs.edit().putString("look", v).apply() }
    val messages = MutableSharedFlow<Message>(extraBufferCapacity = 8)

    var serverUrl: String
        get() = prefs.getString("server", null) ?: DEFAULT_SERVER
        set(v) { prefs.edit().putString("server", v.trimEnd('/')).apply(); api.base = v.trimEnd('/') }
    val hasServer get() = prefs.contains("server")

    init { api.base = serverUrl }

    fun say(msg: String) { messages.tryEmit(Message(msg)) }
    fun say(msg: Message) { messages.tryEmit(msg) }

    fun refresh() = scope.launch { load() }

    suspend fun load() {
        if (lib.value == null && cacheFile.exists()) runCatching {
            val raw = withContext(Dispatchers.IO) { cacheFile.readText() }
            apply(withContext(Dispatchers.Default) { api.parseLibrary(raw) })
        }
        // A synced card (the JM21) makes the app local: the card's library, files and art, or what the last Wi-Fi sync
        // brought if that's newer (data/Lan.kt); edits wait on the player until the next Wi-Fi sync. No Tailscale.
        val card = withContext(Dispatchers.IO) { runCatching { Card.load(ctx, api) }.onFailure { say("Couldn't read the card: ${it.message}") }.getOrNull() }
        if (card != null) {
            status.value = Status.Local
            applyLocal(card.first)
            if (Lan.paired) { api.base = Lan.url; Lan.kick(ctx as com.willlauer.summit.SummitApp) }
            return
        }
        // Phone: straight to the Mac while it's on the same Wi-Fi (paired), else the server address (Tailscale).
        api.base = pickServer()
        try {
            val raw = api.libraryRaw()
            val p = withContext(Dispatchers.Default) { api.parseLibrary(raw) }
            apply(p)
            checkActive()
            withContext(Dispatchers.IO) { runCatching { Lan.writeWhole(cacheFile, raw) } }
            status.value = Status.Ready
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            val why = e.message ?: e.javaClass.simpleName
            status.value = if (lib.value != null) Status.Offline(why) else Status.Failed(why)
        }
    }

    private suspend fun pickServer() = if (Lan.paired && Lan.reachable(app)) Lan.url else serverUrl
    /** The phone joined another network: the Mac's home address only works at home, the server address everywhere. */
    fun networkChanged() = scope.launch {
        if (local || status.value is Status.Loading) return@launch
        api.base = pickServer()
        if (status.value !is Status.Ready) load()
    }

    /** The rekordbox / Music app playlists and their folders (read-only, negative ids) after the given ones: from the
     *  last Wi-Fi sync, else from the card. */
    private fun ext() = Lan.savedExt()?.takeIf { it.playlists.isNotEmpty() } ?: Card.state.value.info?.let { ExtPlaylists(it.playlists, it.folders) }
    private fun withCard(ps: List<Playlist>) = ps.filter { it.id >= 0 } + ext()?.playlists.orEmpty()
    private fun withCardFolders(fs: List<Folder>) = fs.filter { it.id >= 0 } + ext()?.folders.orEmpty()
    /** On a synced card: no server; edits are kept on the player ([Lan.pending]) until a Wi-Fi sync. */
    val local get() = status.value == Status.Local
    private val app get() = ctx as com.willlauer.summit.SummitApp

    /** The card's library, or the last Wi-Fi sync's if newer, with the edits still waiting replayed on top. */
    private suspend fun applyLocal(card: LibraryPayload) {
        val synced = Card.state.value.info?.synced ?: 0
        val newer = withContext(Dispatchers.IO) { Lan.savedLibrary(synced) }
        apply(newer?.let { withContext(Dispatchers.Default) { runCatching { api.parseLibrary(it) }.getOrNull() } } ?: card)
        replayPending()
    }

    /** After a Wi-Fi sync: show what it brought (phone: just reload from the Mac). */
    suspend fun afterLanSync() {
        if (!local) { load(); return }
        val c = withContext(Dispatchers.IO) { runCatching { Card.load(ctx, api) }.getOrNull() } ?: return
        applyLocal(c.first)
    }

    private fun replayPending() {
        val p = Lan.pending
        var ps = playlists.value.filter { it.id !in p.deleted }
        ps = ps.map { pl -> p.edits[pl.id]?.let { e -> pl.copy(ids = e.ids ?: pl.ids, name = e.name ?: pl.name, folder = e.folder ?: pl.folder) } ?: pl }
        ps = ps + p.created.map { Playlist(it.temp, it.name, "playlist", it.ids, 0, System.currentTimeMillis() / 1000.0, it.folder) }
        playlists.value = ps
        var lk = liked.value
        p.likes.forEach { (id, on) -> lk = if (on) listOf(id) + (lk - id) else lk - id }
        liked.value = lk
        checkActive()
    }
    /** The playlist being built: follow one the Mac has now, drop one that's gone. */
    private fun checkActive() { val id = active.value ?: return; val now = playlist(id)?.id; if (now != id) setActive(now) }

    // ---- edits on a card's player, kept until the next Wi-Fi sync ----
    private fun keep(saved: Boolean): Boolean {
        Lan.kick(app)
        if (!saved) say("Couldn't save this change on the player: its storage may be full. Keep Summit open until it syncs.")
        return saved
    }
    private fun localUpdate(id: Int, ids: List<String>? = null, name: String? = null, folder: Int? = null): Boolean {
        val p = playlist(id) ?: return false
        adopt(p.copy(ids = ids ?: p.ids, name = name ?: p.name, folder = folder ?: p.folder, updated = System.currentTimeMillis() / 1000.0))
        return keep(Lan.updatePending { it.edit(p, ids, name, folder) })
    }
    private fun localCreate(name: String, ids: List<String>, folder: Int?): Int {
        val temp = Lan.pending.nextTemp(playlists.value.maxOfOrNull { it.id } ?: 0)
        playlists.value = playlists.value + Playlist(temp, name, "playlist", ids, 0, System.currentTimeMillis() / 1000.0, folder)
        keep(Lan.updatePending { it.copy(created = it.created + PendingNew(temp, name, ids, folder)) })
        return temp
    }
    private fun localDelete(id: Int): Boolean {
        playlists.value = playlists.value.filter { it.id != id && it.id != Lan.pending.real(id) }
        val saved = Lan.updatePending { it.delete(id) }
        checkActive()
        return keep(saved)
    }
    private fun localOnly(): Boolean {
        if (!local) return false
        say("Folders are made in Summit on the Mac")
        return true
    }
    private fun readOnly(id: Int?): Boolean {
        if (id == null || id >= 0) return false
        say("This comes from rekordbox or the Music app: change it there, then sync the card")
        return true
    }

    private suspend fun apply(p: LibraryPayload) {
        val L = withContext(Dispatchers.Default) { Library(p) }  // a second or more for a big library: never on the screen's thread
        nbCache.clear()
        lib.value = L
        playlists.value = withCard(p.playlists)
        folders.value = withCardFolders(p.folders)
        liked.value = p.liked.distinct()
        if (space.value !in L.spaces) space.value = L.defaultSpace
    }

    fun spaceData(): SpaceData? = lib.value?.spaces?.get(space.value)
    fun setSpace(key: String) { space.value = key; prefs.edit().putString("space", key).apply() }
    fun set3D(on: Boolean) { view3d.value = on; prefs.edit().putBoolean("3d", on).apply() }
    fun setActive(id: Int?) { active.value = id; prefs.edit().putInt("active", id ?: -1).apply() }

    // ---- playlists ----
    fun playlist(id: Int?) = playlists.value.named(id)
    val userPlaylists get() = playlists.value.filter { it.kind == "playlist" }
    fun inActive(id: String): Boolean = playlist(active.value)?.ids?.contains(id) == true

    private fun adopt(p: Playlist) { playlists.value = playlists.value.map { if (it.id == p.id) p else it } }

    // Without a card, one write to the Mac at a time, each based on what the one before it saved. A new order shows at
    // once; until the Mac has it, what the Mac last saved is kept next to it.
    private class Order(var base: Playlist, var ids: List<String>)
    private val writes = Mutex()
    private val orders = HashMap<Int, Order>()
    /** What the Mac has saved for playlist [id]. */
    private fun saved(id: Int) = orders[id]?.base ?: playlist(id)
    /** The Mac saved [r]: show it, under a new order that's still on its way there. */
    private fun adoptSaved(r: Playlist) {
        val o = orders[r.id] ?: return adopt(r)
        o.ids = mergeSongs(o.base.ids, o.ids, r.ids); o.base = r
        adopt(r.copy(ids = o.ids))
    }

    suspend fun syncPlaylists() {
        if (local) return
        writes.withLock {  // not between an edit's request and its answer: that would show the older list
            quietly(null) { withCard(api.playlists()) }?.let { fresh ->
                val sig = { ps: List<Playlist> -> ps.joinToString { "${it.id}:${it.version}" } }
                if (sig(fresh) != sig(playlists.value)) playlists.value = fresh
            }
        }
        quietly(null) { withCardFolders(api.folders()) }?.let { fresh -> if (fresh.toSet() != folders.value.toSet()) folders.value = fresh }
    }

    // ---- folders ----
    /** "Gig › Warmup": where a playlist is filed. Empty at the top level. */
    fun folderPath(id: Int?): String {
        val byId = folders.value.associateBy { it.id }
        val names = ArrayDeque<String>()
        val seen = HashSet<Int>()
        var f = id?.let { byId[it] }
        while (f != null && seen.add(f.id)) { names.addFirst(f.name); f = f.parent?.let { byId[it] } }
        return names.joinToString(" › ")
    }
    fun toggleFolder(id: Int) {
        closedFolders.value = if (id in closedFolders.value) closedFolders.value - id else closedFolders.value + id
        prefs.edit().putStringSet("closedFolders", closedFolders.value.map { it.toString() }.toSet()).apply()
    }
    /** A folder and everything below it: where it can't be moved to. */
    fun subtree(id: Int): Set<Int> = buildSet {
        fun walk(f: Int) { if (add(f)) folders.value.filter { it.parent == f }.forEach { walk(it.id) } }
        walk(id)
    }
    private fun adoptFolder(f: Folder) { folders.value = folders.value.filter { it.id != f.id } + f }
    suspend fun createFolder(name: String, parent: Int?): Int? = if (localOnly() || readOnly(parent)) null else guard {
        val f = api.createFolder(name, parent)
        adoptFolder(f)
        if (parent != null && parent in closedFolders.value) toggleFolder(parent)  // show the new folder
        f.id
    }
    suspend fun renameFolder(id: Int, name: String) = if (localOnly() || readOnly(id)) Unit else guard { adoptFolder(api.updateFolder(id, name = name)) }
    suspend fun moveFolder(id: Int, parent: Int?): Boolean = if (localOnly() || readOnly(id) || readOnly(parent)) false else guard { adoptFolder(api.updateFolder(id, parent = parent ?: 0)); true } ?: false
    /** Its playlists and subfolders move up a level (on the server), so reload both. */
    suspend fun deleteFolder(id: Int) = if (localOnly() || readOnly(id)) Unit else guard {
        api.deleteFolder(id)
        folders.value = withCardFolders(api.folders())
        playlists.value = withCard(api.playlists())
    }

    // Every change says whether it was saved: nothing on screen may claim "Added" or "Deleted" when it wasn't.
    suspend fun move(id: Int, folder: Int?): Boolean = if (readOnly(id) || readOnly(folder)) false else if (local) localUpdate(id, folder = folder ?: 0)
        else write(id) { p, version -> api.updatePlaylist(p.id, version, folder = folder ?: 0) }

    /** Write a change to playlist [id] on the Mac; [send] runs again on the Mac's current version if another device changed it. */
    private suspend fun write(id: Int, send: suspend (Playlist, Int) -> Playlist): Boolean = guard {
        writes.withLock {
            val p = saved(id) ?: return@guard false
            adoptSaved(try { send(p, p.version) } catch (c: ConflictException) { send(c.current, c.current.version) })
        }
        true
    } ?: false

    suspend fun create(name: String, ids: List<String> = emptyList(), folder: Int? = null): Int? = if (readOnly(folder)) null
        else if (local) localCreate(name, ids, folder) else guard {
        val r = api.createPlaylist(name, ids, folder)
        playlists.value = playlists.value.filter { it.id != r.id } + Playlist(r.id, name, "playlist", ids, r.version, folder = folder)
        r.id
    }

    /** Add / remove style edits: re-applied to the current version if another device changed the playlist. */
    suspend fun edit(id: Int, change: (List<String>) -> List<String>): Boolean = if (readOnly(id)) false
        else if (local) playlist(id)?.let { localUpdate(id, ids = change(it.ids)) } ?: false
        else write(id) { p, version -> api.updatePlaylist(p.id, version, ids = change(p.ids)) }

    /** A whole new order: dropped (with a note) if the playlist changed elsewhere meanwhile, put back if it can't be saved. */
    suspend fun reorder(id: Int, ids: List<String>): Boolean {
        if (readOnly(id)) return false
        if (local) return localUpdate(id, ids = ids)
        val p = playlist(id) ?: return false
        orders[p.id]?.let { it.ids = ids } ?: run { orders[p.id] = Order(p, ids) }
        adopt(p.copy(ids = ids))  // at once, so the list doesn't jump back while saving
        return withContext(NonCancellable) { writes.withLock {
            val o = orders[p.id] ?: return@withLock playlist(p.id)?.ids == ids  // an order moved just before this one took it along
            val want = o.ids
            try {
                val r = api.updatePlaylist(p.id, o.base.version, ids = want)
                if (o.ids == want) orders.remove(p.id)
                adoptSaved(r)
                true
            } catch (e: Exception) {
                orders.remove(p.id)
                adopt((e as? ConflictException)?.current ?: o.base)
                say(if (e is ConflictException) "Playlist changed on another device: showing the latest" else "Couldn't save the new order: ${e.message}")
                false
            }
        } }
    }

    suspend fun rename(id: Int, name: String): Boolean = if (readOnly(id)) false else if (local) localUpdate(id, name = name)
        else write(id) { p, version -> api.updatePlaylist(p.id, version, name = name) }

    suspend fun delete(id: Int): Boolean = if (readOnly(id)) false else if (local) localDelete(id) else guard {
        api.deletePlaylist(id)
        playlists.value = playlists.value.filter { it.id != id }
        if (active.value == id) setActive(null)
        true
    } ?: false

    /** Adds the songs that aren't in it yet: how many, or null if they couldn't be saved. */
    suspend fun add(id: Int, ids: List<String>): Int? {
        val p = playlist(id) ?: return null
        val add = ids.distinct().filter { it !in p.ids }
        if (add.isNotEmpty() && !edit(id) { now -> now + add.filter { it !in now } }) return null
        return add.size
    }
    /** Take a song out: every copy of it, or only the [nth] (from 0). */
    suspend fun remove(id: Int, song: String, nth: Int? = null): Boolean = edit(id) { ids -> without(ids, song, nth) }

    /** ＋ on a song: toggles it in the playlist being built. Returns false when no playlist is active. */
    suspend fun toggleActive(song: String): Boolean {
        val p = playlist(active.value) ?: return false
        if (song in p.ids) { if (remove(p.id, song)) say("Removed from ${p.name}") }
        else if (add(p.id, listOf(song)) != null) say("Added to ${p.name}")
        return true
    }

    // ---- likes ----
    fun toggleLike(id: String) {
        val on = id !in liked.value
        liked.value = if (on) listOf(id) + liked.value else liked.value - id
        if (local) { keep(Lan.updatePending { it.copy(likes = it.likes + (id to on)) }); return }
        scope.launch { runCatching { api.like(id, on) }.onFailure { liked.value = if (on) liked.value - id else listOf(id) + liked.value; say("Couldn't save the like") } }
    }

    // ---- similarity ----
    private val nbCache = HashMap<String, List<String>>()
    /** Songs like [id], closest first (without it). */
    suspend fun neighbors(id: String, k: Int = 25): List<String> {
        val L = lib.value ?: return emptyList()
        val i = L.byId[id] ?: return emptyList()
        val key = "${space.value}:$id:$k"
        nbCache[key]?.let { return it }
        val s = spaceData()
        val r = if (local) nearest(L, s?.takeIf { i < it.n }?.let { floatArrayOf(it.x[i], it.y[i]) }, k, setOf(i))
            else reach(emptyList()) { trackIds(api.neighbors(id, i, k, space.value), L) }
        if (r.isNotEmpty() && lib.value === L) nbCache[key] = r
        return r
    }
    /** On the card: the closest tracks on the map (its positions came with the card's library) to a point. */
    private fun nearest(L: Library, pt: FloatArray?, k: Int, skip: Set<Int>): List<String> {
        val s = L.spaces[space.value] ?: return emptyList()
        pt ?: return emptyList()
        return (0 until minOf(s.n, L.n)).filter { it !in skip }.sortedBy { val dx = s.x[it] - pt[0]; val dy = s.y[it] - pt[1]; dx * dx + dy * dy }.take(k).map { L.tracks[it].id }
    }
    suspend fun suggest(p: Playlist, k: Int = 20): List<String> {
        val L = lib.value ?: return emptyList()
        if (!local) return quietly(emptyList()) { trackIds(api.suggest(p.ids, k, space.value), L) }
        val s = spaceData() ?: return emptyList()
        val ix = p.ids.mapNotNull { L.byId[it] }.filter { it < s.n }
        return if (ix.isEmpty()) emptyList()
            else nearest(L, floatArrayOf(ix.map { s.x[it] }.average().toFloat(), ix.map { s.y[it] }.average().toFloat()), k, ix.toSet())
    }
    /** Tracks that sound like [q], by sound alone (name matches are listed separately). */
    suspend fun vibeSearch(q: String, n: Int): List<String> = if (local) emptyList() else quietly(emptyList()) {
        val L = lib.value
        api.search(q, n, mode = "vibe").mapNotNull { it.id ?: L?.tracks?.getOrNull(it.i)?.id }.distinct()
    }
    fun prefetch(ids: List<String>, q: String = "high") { if (ids.isNotEmpty() && !local) scope.launch { runCatching { api.prefetch(ids, q) } } }

    // Leaving a screen cancels what it asked for: that's no failure, so it's passed on and never reported.
    private suspend fun <T> quietly(none: T, block: suspend () -> T): T = try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { none }
    private suspend fun <T> reach(none: T, block: suspend () -> T): T = try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { say("Couldn't reach Summit"); none }
    /** A write: once begun it finishes, also when the screen that asked is left. */
    private suspend fun <T> guard(block: suspend () -> T): T? = try { withContext(NonCancellable) { block() } } catch (e: CancellationException) { throw e } catch (e: Exception) { say("Couldn't reach Summit: ${e.message}"); null }

    companion object { const val DEFAULT_SERVER = "http://127.0.0.1:8766" }
}

/** The playlist numbered [id], also when that was its number on the player before the Mac had it ([Pending.made]). */
fun List<Playlist>.named(id: Int?): Playlist? = if (id == null) null else find { it.id == id } ?: Lan.pending.real(id).takeIf { it != id }?.let { r -> find { it.id == r } }

/** [ids] without [song]: every copy, or only the [nth] (from 0). */
fun without(ids: List<String>, song: String, nth: Int?): List<String> {
    if (nth == null) return ids.filter { it != song }
    var k = 0
    return ids.filterNot { it == song && k++ == nth }
}

/** A song's place in a playlist that may hold it more than once: the song and which copy it is. */
data class Slot(val id: String, val nth: Int) { val key get() = "$id#$nth" }
fun slots(ids: List<String>): List<Slot> { val seen = HashMap<String, Int>(); return ids.map { id -> Slot(id, seen.merge(id, 1, Int::plus)!! - 1) } }

/** [ids] with the ones the screen shows ([known]) in the new [order]; the others (songs not in this library) keep their places. */
fun reordered(ids: List<String>, order: List<String>, known: (String) -> Boolean): List<String> {
    val next = order.iterator()
    return ids.map { if (known(it) && next.hasNext()) next.next() else it }
}
