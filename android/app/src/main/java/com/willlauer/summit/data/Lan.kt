package com.willlauer.summit.data

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.CacheWriter
import androidx.media3.datasource.okhttp.OkHttpDataSource
import com.willlauer.summit.SummitApp
import com.willlauer.summit.playback.Streaming
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.File
import java.util.concurrent.TimeUnit

/** Edits made on a synced card's player (the JM21) with no Mac in reach, waiting for the next Wi-Fi sync. */
@Serializable
data class PendingNew(val temp: Int, val name: String, val ids: List<String>, val folder: Int? = null)
/** [from]: the songs it held when the edit began, so a push can tell "removed here" from "added on the Mac". */
@Serializable
data class PendingEdit(val base: Int, val ids: List<String>? = null, val name: String? = null, val folder: Int? = null, val from: List<String>? = null)
@Serializable
data class Pending(
    val created: List<PendingNew> = emptyList(),
    val edits: Map<Int, PendingEdit> = emptyMap(),
    val deleted: List<Int> = emptyList(),
    val likes: Map<String, Boolean> = emptyMap(),
    /** Playlists made here that the Mac has now: the number they had on the player → the Mac's. A screen still open on
     *  the first (or an edit made there during the sync) finds the playlist through this. */
    val made: Map<Int, Int> = emptyMap(),
) {
    val count get() = created.size + edits.size + deleted.size + likes.size

    /** The playlist [id] stands for now. */
    fun real(id: Int) = made[id] ?: id
    /** A number for a new playlist, never one that was used before. */
    fun nextTemp(taken: Int) = maxOf(900_000_000, taken + 1, (created.maxOfOrNull { it.temp } ?: 0) + 1, (made.keys.maxOrNull() ?: 0) + 1)

    /** A change to [p] (as it was before it). */
    fun edit(p: Playlist, ids: List<String>? = null, name: String? = null, folder: Int? = null): Pending {
        if (created.any { it.temp == p.id })
            return copy(created = created.map { if (it.temp == p.id) it.copy(ids = ids ?: it.ids, name = name ?: it.name, folder = folder ?: it.folder) else it })
        val id = real(p.id)
        val e = edits[id] ?: PendingEdit(base = p.version, from = p.ids)
        return copy(edits = edits + (id to e.copy(ids = ids ?: e.ids, name = name ?: e.name, folder = folder ?: e.folder)))
    }
    fun delete(id: Int): Pending = if (created.any { it.temp == id }) copy(created = created.filter { it.temp != id })
        else real(id).let { r -> copy(edits = edits - r, deleted = (deleted - r) + r) }

    // ---- after the Mac took something: only what it took goes; a change made meanwhile stays for the next push ----
    /** The Mac made [sent] as playlist [id]. */
    fun pushedNew(sent: PendingNew, id: Int, version: Int): Pending {
        val now = created.firstOrNull { it.temp == sent.temp } ?: return copy(deleted = deleted + id, made = made + (sent.temp to id))  // deleted here meanwhile
        val rest = if (now == sent) emptyMap() else mapOf(id to PendingEdit(version, now.ids.takeIf { it != sent.ids }, now.name.takeIf { it != sent.name },
            now.folder.takeIf { it != sent.folder }, sent.ids))
        return copy(created = created - now, edits = edits + rest, made = made + (sent.temp to id))
    }
    /** The Mac took [sent] for playlist [id], which is [saved] now (null: the playlist isn't there to change). */
    fun pushedEdit(id: Int, sent: PendingEdit, saved: Playlist?): Pending {
        val now = edits[id] ?: return this
        if (now == sent || saved == null) return copy(edits = edits - id)
        val ids = now.ids?.takeIf { it != sent.ids }?.let { mergeSongs(sent.ids ?: sent.from, it, saved.ids) }
        return copy(edits = edits + (id to PendingEdit(saved.version, ids, now.name.takeIf { it != sent.name }, now.folder.takeIf { it != sent.folder }, saved.ids)))
    }
    fun pushedDelete(id: Int) = copy(deleted = deleted - id)
    fun pushedLike(id: String, on: Boolean) = if (likes[id] == on) copy(likes = likes - id) else this
}

/**
 * Both sides changed a playlist that held [from]: [mine] in its order, without the songs the Mac ([theirs]) took out,
 * plus the ones it added. A song removed here stays removed. Without [from] (an edit kept by an older version), everything
 * the Mac has stays.
 */
fun mergeSongs(from: List<String>?, mine: List<String>, theirs: List<String>): List<String> {
    val before = from?.toSet() ?: emptySet(); val there = theirs.toSet(); val here = mine.toSet()
    return mine.filter { it in there || it !in before } + theirs.filter { it !in here && it !in before }
}

/** The Mac's rekordbox / Music app playlists (GET /api/extplaylists), read-only in the app. */
@Serializable
data class ExtPlaylists(val playlists: List<Playlist> = emptyList(), val folders: List<Folder> = emptyList())

data class LanState(
    val paired: Boolean = false, val name: String = "", val url: String = "",
    val reachable: Boolean? = null, val syncing: Boolean = false, val note: String = "", val lastSync: Long = 0,
    val pending: Int = 0, val searching: Boolean = false, val found: List<Pair<String, String>> = emptyList(),
    val done: Int = 0, val total: Int = 0,
    val card: String = "", val ask: CardAsk? = null,  // the card's last Wi-Fi sync (data/CardSync.kt); removals waiting for an answer
)

/**
 * Wi-Fi sync with Summit on the Mac (perform/server lan.rs, in Summit.app): same Wi-Fi, no Tailscale. The Mac advertises "_summit._tcp"
 * over Bonjour; the app finds it, pairs once with the code from the Mac's Settings › Wi-Fi sync, and then sends a
 * token with every request to it.
 * - Phone: while the Mac is reachable on the Wi-Fi the app talks to it directly (faster than Tailscale).
 * - A synced card's player (the JM21, 100% local): playlist and like edits are kept on the player ([Pending]) and
 *   pushed when it syncs (Summit playlists are two-way); it then pulls the Mac's library, playlists and rekordbox /
 *   Music app playlists (rekordbox's only ever come down, read-only), and brings the card in line with the Mac's
 *   FiiO selection: the original files, lossless ([CardSync]). Syncs on Wi-Fi, after edits, and from
 *   Settings › Wi-Fi sync.
 */
@OptIn(UnstableApi::class)
object Lan {
    const val SERVICE = "_summit._tcp."
    val state = MutableStateFlow(LanState())
    private val json = Json { ignoreUnknownKeys = true; explicitNulls = false }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Mutex()
    private var kickJob: Job? = null
    @Volatile private var again = false  // an edit came in during a sync: sync once more when it ends
    private lateinit var prefs: android.content.SharedPreferences
    private lateinit var dir: File
    @Volatile private var host: HttpUrl? = null
    @Volatile var token: String? = null; private set
    @Volatile var pending = Pending(); private set

    val paired get() = token != null && url.isNotEmpty()
    val url: String get() = state.value.url

    fun init(ctx: Context) {
        prefs = ctx.getSharedPreferences("summit", Context.MODE_PRIVATE)
        dir = ctx.filesDir
        token = prefs.getString("lan_token", null)
        val u = prefs.getString("lan_url", "") ?: ""
        host = u.toHttpUrlOrNull()
        pending = readPending(dir)
        state.value = LanState(paired = token != null && u.isNotEmpty(), name = prefs.getString("lan_name", "") ?: "", url = u,
            lastSync = prefs.getLong("lan_last", 0), pending = pending.count, card = prefs.getString("lan_card", "") ?: "")
    }

    /** The token for requests to the paired Mac (an OkHttp interceptor adds it). */
    fun tokenFor(u: HttpUrl): String? { val h = host ?: return null; return if (u.host == h.host && u.port == h.port) token else null }

    internal fun readPending(dir: File): Pending {
        val f = File(dir, "pending.json")
        if (!f.exists()) return Pending()
        return runCatching { json.decodeFromString<Pending>(f.readText()) }.getOrElse {
            f.renameTo(File(dir, "pending.bad.json"))  // unreadable: kept aside, never written over
            Pending()
        }
    }

    /** Write [text] so that a kill or a full disk leaves the old file whole. */
    internal fun writeWhole(f: File, text: String) {
        val part = File(f.path + ".part")
        try {
            part.outputStream().use { o -> o.write(text.toByteArray()); o.fd.sync() }
            java.nio.file.Files.move(part.toPath(), f.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING, java.nio.file.StandardCopyOption.ATOMIC_MOVE)
        } catch (e: java.io.IOException) { part.delete(); throw e }
    }

    /** Change the waiting edits (from the screen and from a running sync at once: each change applies to the latest).
     *  False when it couldn't be written to the player's storage; it's still sent if the app stays open. */
    @Synchronized fun updatePending(f: (Pending) -> Pending): Boolean {
        val p = f(pending)
        pending = p
        val ok = runCatching { writeWhole(File(dir, "pending.json"), json.encodeToString(Pending.serializer(), p)) }.isSuccess
        state.value = state.value.copy(pending = p.count)
        return ok
    }

    // ---- what the last sync brought (used on a card's player instead of the card's older copy) ----
    fun savedLibrary(newerThan: Long): String? {
        val f = File(dir, "lan_library.json")
        return if (f.exists() && f.lastModified() / 1000 > newerThan) f.readText() else null
    }
    fun savedExt(): ExtPlaylists? = runCatching { json.decodeFromString<ExtPlaylists>(File(dir, "lan_ext.json").readText()) }.getOrNull()

    // ---- finding and pairing ----
    /** Looks for Summit on this Wi-Fi for a few seconds: [(name, url)]. */
    suspend fun discover(ctx: Context): List<Pair<String, String>> {
        state.value = state.value.copy(searching = true, found = emptyList(), note = "")
        val nsd = ctx.getSystemService(Context.NSD_SERVICE) as NsdManager
        val found = java.util.concurrent.CopyOnWriteArrayList<NsdServiceInfo>()
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(t: String) {}
            override fun onDiscoveryStopped(t: String) {}
            override fun onStartDiscoveryFailed(t: String, e: Int) {}
            override fun onStopDiscoveryFailed(t: String, e: Int) {}
            override fun onServiceFound(s: NsdServiceInfo) { found += s }
            override fun onServiceLost(s: NsdServiceInfo) {}
        }
        runCatching { nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, listener) }
        delay(3500)
        runCatching { nsd.stopServiceDiscovery(listener) }
        val out = mutableListOf<Pair<String, String>>()
        for (s in found.distinctBy { it.serviceName }) {
            val r = withTimeoutOrNull(3000) { resolve(nsd, s) } ?: continue
            val addr = r.host?.hostAddress ?: continue
            val h = if (':' in addr) "[$addr]" else addr
            out += s.serviceName to "http://$h:${r.port}"
        }
        state.value = state.value.copy(searching = false, found = out, note = if (out.isEmpty()) "No Summit found on this Wi-Fi. Is Wi-Fi sync on in the Mac's Settings?" else "")
        return out
    }

    @Suppress("DEPRECATION")
    private suspend fun resolve(nsd: NsdManager, s: NsdServiceInfo): NsdServiceInfo? = kotlinx.coroutines.suspendCancellableCoroutine { c ->
        nsd.resolveService(s, object : NsdManager.ResolveListener {
            override fun onResolveFailed(si: NsdServiceInfo, e: Int) { if (c.isActive) c.resumeWith(Result.success(null)) }
            override fun onServiceResolved(si: NsdServiceInfo) { if (c.isActive) c.resumeWith(Result.success(si)) }
        })
    }

    /** Pair with the Mac at [u] using the code shown in its Settings › Wi-Fi sync. */
    suspend fun pair(app: SummitApp, name: String, u: String, code: String): Boolean = withContext(Dispatchers.IO) {
        val body = buildJsonObject { put("code", code.trim()); put("name", "${Build.MANUFACTURER} ${Build.MODEL}".trim()) }.toString()
        val req = Request.Builder().url("$u/api/lan/pair").post(body.toRequestBody("application/json".toMediaType())).build()
        val res = runCatching { app.http.newCall(req).execute().use { r -> if (r.isSuccessful) r.body.string() else null } }.getOrNull()
        val tok = res?.let { runCatching { json.parseToJsonElement(it).jsonObject["token"]?.jsonPrimitive?.content }.getOrNull() }
        if (tok == null) { state.value = state.value.copy(note = "Pairing failed: check the code on the Mac"); return@withContext false }
        val mac = name.removePrefix("Summit on ").ifBlank { "Mac" }
        prefs.edit().putString("lan_token", tok).putString("lan_url", u).putString("lan_name", mac).apply()
        token = tok; host = u.toHttpUrlOrNull()
        state.value = state.value.copy(paired = true, name = mac, url = u, reachable = true, found = emptyList(), note = "Paired")
        sync(app)
        true
    }

    fun unpair() {
        prefs.edit().remove("lan_token").remove("lan_url").remove("lan_name").apply()
        token = null; host = null
        state.value = LanState(pending = pending.count)
    }

    /** Is the paired Mac answering on this Wi-Fi? If its address changed, finds it again over Bonjour. */
    suspend fun reachable(app: SummitApp): Boolean = withContext(Dispatchers.IO) {
        if (!paired) return@withContext false
        val quick = app.http.newBuilder().connectTimeout(1500, TimeUnit.MILLISECONDS).readTimeout(3, TimeUnit.SECONDS).build()
        fun ok(u: String) = runCatching { quick.newCall(Request.Builder().url("$u/api/playlists").build()).execute().use { it.isSuccessful } }.getOrDefault(false)
        if (ok(url)) { state.value = state.value.copy(reachable = true); return@withContext true }
        if (Streaming.metered(app)) { state.value = state.value.copy(reachable = false); return@withContext false }
        val again = discover(app).firstOrNull { it.first.removePrefix("Summit on ") == state.value.name } ?: discover(app).firstOrNull()
        if (again != null) {
            host = again.second.toHttpUrlOrNull()
            if (ok(again.second)) {
                prefs.edit().putString("lan_url", again.second).apply()
                state.value = state.value.copy(url = again.second, reachable = true, found = emptyList(), note = "")
                return@withContext true
            }
            host = url.toHttpUrlOrNull()
        }
        state.value = state.value.copy(reachable = false, found = emptyList())
        false
    }

    /** Sync soon (after an edit): quietly, only if the Mac is in reach. */
    fun kick(app: SummitApp) {
        if (!paired) return
        kickJob?.cancel()  // only the wait: a sync already under way (a long card copy) isn't cut short by another edit
        kickJob = scope.launch {
            delay(3000)
            if (lock.isLocked) again = true  // one more sync when this one ends (not one per edit queued behind it)
            else scope.launch { if (reachable(app)) sync(app) }
        }
    }

    fun say(note: String) { state.value = state.value.copy(note = note) }

    /** Sync whenever an unmetered network (Wi-Fi) comes up; on any change of network, see which address reaches the Mac. */
    fun watchWifi(app: SummitApp) {
        val cm = app.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            private var last = cm.activeNetwork  // the one at start-up: Repo.load picks the address then
            override fun onAvailable(network: Network) { if (network != last) { last = network; app.repo.networkChanged() } }
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)) kick(app)
            }
        })
    }

    fun start(app: SummitApp) { scope.launch { sync(app) } }

    /** Push edits made on the player, pull the Mac's library and playlists, bring the card in line, fetch what's left.
     *  setupCard: fill a removable card Summit hasn't synced yet. answer: what to do with the files the last sync asked about. */
    suspend fun sync(app: SummitApp, setupCard: Boolean = false, answer: CardAnswer? = null) {
        syncOnce(app, setupCard, answer)
        if (again) { again = false; if (reachable(app)) syncOnce(app, false, null) }
    }

    private suspend fun syncOnce(app: SummitApp, setupCard: Boolean, answer: CardAnswer?) = lock.withLock {
        if (!paired) return@withLock
        state.value = state.value.copy(syncing = true, note = "Syncing…", done = 0, total = 0)
        try {
            if (!reachable(app)) { state.value = state.value.copy(syncing = false, note = "Mac not found on this Wi-Fi"); return@withLock }
            val api = Api(app.http, url)
            push(api, app.repo::say)
            val raw = api.libraryRaw()
            val ext = runCatching { api.extPlaylists() }.getOrNull()
            withContext(Dispatchers.IO) {
                writeWhole(File(dir, "lan_library.json"), raw)
                if (ext != null) writeWhole(File(dir, "lan_ext.json"), json.encodeToString(ExtPlaylists.serializer(), ext))
            }
            val card = CardSync.run(app, api, setupCard, answer) { n, d, t -> state.value = state.value.copy(note = n, done = d, total = t) }
            // No Summit card in the player (taken out, or a new blank one): the last card's note no longer applies.
            prefs.edit().putString("lan_card", card?.note ?: "").apply()
            state.value = state.value.copy(card = card?.note ?: "", ask = card?.ask, done = 0, total = 0)
            val now = System.currentTimeMillis()
            prefs.edit().putLong("lan_last", now).apply()
            withContext(Dispatchers.Main) { if (setupCard && card?.ok == true && !app.repo.local) app.repo.refresh() else app.repo.afterLanSync() }
            if (Updater.check(app) != null) app.repo.say("Summit update available: Settings › Updates")
            // Not while the card waits for an OK: after it, much of what's missing comes onto the card itself.
            if (app.repo.local && (card == null || card.ok)) fetchMissing(app, api)
            state.value = state.value.copy(syncing = false, lastSync = now, done = 0, total = 0,
                note = when { card?.ask != null -> "Waiting for your answer about the card"; card == null || card.ok -> "Up to date"; else -> "Card not synced" })
        } catch (e: Exception) {
            state.value = state.value.copy(syncing = false, note = "Sync failed: ${e.message ?: e.javaClass.simpleName}")
            if (e is kotlinx.coroutines.CancellationException) throw e
        }
    }

    /** Send the waiting edits. Whatever fails stays waiting (this throws); what's changed here meanwhile does too. */
    internal suspend fun push(api: Api, say: (String) -> Unit) {
        // The Mac refuses any device change to rekordbox's playlists (403), and 404 is something deleted there: neither can ever be sent.
        suspend fun <T> sent(block: suspend () -> T): T? = try { block() } catch (h: HttpError) {
            if (h.code == 403) say("Not sent: rekordbox playlists are read-only here") else if (h.code != 404) throw h
            null
        }
        for (n in pending.created) {
            val c = api.createPlaylist(n.name, n.ids, n.folder?.takeIf { it > 0 })
            updatePending { it.pushedNew(n, c.id, c.version) }
        }
        for ((id, e) in pending.edits) {
            val saved = sent {
                try { api.updatePlaylist(id, e.base, ids = e.ids, name = e.name, folder = e.folder) }
                catch (c: ConflictException) {  // changed on the Mac too
                    api.updatePlaylist(id, c.current.version, ids = e.ids?.let { mergeSongs(e.from, it, c.current.ids) }, name = e.name, folder = e.folder)
                }
            }
            updatePending { it.pushedEdit(id, e, saved) }
        }
        for (id in pending.deleted) { sent { api.deletePlaylist(id) }; updatePending { it.pushedDelete(id) } }
        for ((id, on) in pending.likes) { sent { api.like(id, on) }; updatePending { it.pushedLike(id, on) } }
    }

    /** Tracks in playlists / likes that aren't on the card: downloaded whole into the offline store (high quality). */
    private suspend fun fetchMissing(app: SummitApp, api: Api) = withContext(Dispatchers.IO) {
        val repo = app.repo
        val want = (repo.playlists.value.flatMap { it.ids } + repo.liked.value).distinct()
            .filter { !Card.has(it) && !Streaming.fullyCached(app.offlineCache, Streaming.cacheKey(it, "high")) }
        if (want.isEmpty()) return@withContext
        val source = CacheDataSource.Factory().setCache(app.offlineCache).setUpstreamDataSourceFactory(OkHttpDataSource.Factory(app.http))
            .setCacheKeyFactory { spec -> spec.key ?: spec.uri.toString() }
        want.forEachIndexed { k, id ->
            state.value = state.value.copy(note = "Downloading tracks the card doesn't have", done = k, total = want.size)
            val spec = Streaming.streamSpec(Uri.parse(api.streamUrl(id)), id, "high")
            runCatching { CacheWriter(source.createDataSource(), spec, null, null).cache() }
        }
    }
}

/** Adds the Wi-Fi sync token to requests for the paired Mac (API, audio, art). */
class LanTokenInterceptor : okhttp3.Interceptor {
    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val r = chain.request()
        val t = Lan.tokenFor(r.url) ?: return chain.proceed(r)
        return chain.proceed(r.newBuilder().header("X-Summit-Token", t).build())
    }
}
