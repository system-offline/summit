package com.willlauer.summit.playback

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import androidx.core.content.ContextCompat
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.willlauer.summit.data.Repo
import com.willlauer.summit.perform.Perform
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

data class PlayerState(
    val current: String? = null,       // the song playing
    val playing: Boolean = false,
    val buffering: Boolean = false,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val shuffle: Boolean = false,
    val repeat: Int = Player.REPEAT_MODE_OFF,
    val queue: List<String> = emptyList(), // in play order (shuffle applied)
    val queuePos: Int = 0,
    val label: String = "",            // where the queue came from ("Liked", a playlist, "Similar to …")
)

/** The UI side of playback: a MediaController on [PlaybackService], exposed as [state]. */
class PlayerConnection(private val ctx: Context, private val repo: Repo, private val scope: CoroutineScope) {
    private var c: MediaController? = null
    val state = MutableStateFlow(PlayerState())
    private val prefs = ctx.getSharedPreferences("player", Context.MODE_PRIVATE)
    private var label = prefs.getString("label", "") ?: ""
    private var ticker: Job? = null
    private var failures = 0  // songs in a row that didn't play

    fun connect() {
        if (c != null) return
        val token = SessionToken(ctx, ComponentName(ctx, PlaybackService::class.java))
        val f = MediaController.Builder(ctx, token).buildAsync()
        f.addListener({
            val mc = runCatching { f.get() }.getOrNull() ?: return@addListener
            c = mc
            mc.addListener(object : Player.Listener {
                override fun onEvents(player: Player, events: Player.Events) { publish() }
                override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) { save(); prefetchAhead() }
                override fun onIsPlayingChanged(isPlaying: Boolean) { save() }  // where to resume (hardware play button, PlaybackService)
                override fun onPlayerError(error: PlaybackException) {
                    failures++
                    val network = error.errorCode in PlaybackException.ERROR_CODE_IO_UNSPECIFIED..PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT
                    val next = mc.nextMediaItemIndex.takeIf { it != C.INDEX_UNSET }?.let { mc.getMediaItemAt(it).mediaId }
                    if (next != null && skipAfterError(network, Streaming.trackOnPhone(next), failures)) {
                        repo.say("Couldn't play this track (${error.errorCodeName})")
                        // prepare() alone: it goes on playing if it was, and a paused player stays paused
                        mc.seekToNextMediaItem(); mc.prepare()
                    } else repo.say(if (network) "Can't reach Summit, so this song can't play. Tap play to try again." else "Couldn't play this track (${error.errorCodeName})")
                }
                override fun onPlaybackStateChanged(playbackState: Int) { if (playbackState == Player.STATE_READY) failures = 0 }
            })
            if (mc.mediaItemCount == 0) restore()
            publish()
        }, ContextCompat.getMainExecutor(ctx))
    }

    fun item(id: String): MediaItem? {
        val t = repo.lib.value?.get(id) ?: return null
        return MediaItem.Builder().setMediaId(t.id).setUri(repo.api.streamUrl(t.id))
            .setMediaMetadata(MediaMetadata.Builder().setTitle(t.name).setArtist(t.by).setAlbumTitle(t.album)
                .setArtworkUri(Uri.parse(repo.api.artUrl(t.id, 512))).setIsPlayable(true).setIsBrowsable(false).build())
            .build()
    }

    /** Play [list] starting at [start] (an index into the list); shuffle shuffles the rest. */
    fun play(list: List<String>, start: Int = 0, label: String = "", shuffle: Boolean = false) {
        val mc = c ?: return
        if (Perform.refusesPlayer(repo)) return  // the queue stays as it was, too
        val (ids, at, _) = startAt(list, start) { repo.lib.value?.get(it) != null }
        val items = ids.mapNotNull { item(it) }
        if (items.isEmpty()) return
        this.label = label
        val first = if (shuffle && start == 0) items.indices.random() else at
        mc.shuffleModeEnabled = shuffle
        mc.setMediaItems(items, first, 0)
        mc.prepare(); mc.play()
        publish(); save()
    }
    fun playNext(id: String) { val mc = c ?: return; val it = item(id) ?: return; if (mc.mediaItemCount == 0) return play(listOf(id)); mc.addMediaItem(mc.currentMediaItemIndex + 1, it); repo.say("Plays next") }
    fun addToQueue(id: String) { val mc = c ?: return; val it = item(id) ?: return; if (mc.mediaItemCount == 0) return play(listOf(id)); mc.addMediaItem(it); repo.say("Added to the queue") }
    fun toggle() { val mc = c ?: return; if (mc.isPlaying) mc.pause() else if (!Perform.refusesPlayer(repo)) { if (mc.playbackState == Player.STATE_IDLE) mc.prepare(); mc.play() } }
    fun next() { c?.seekToNextMediaItem() }
    fun prev() { val mc = c ?: return; if (mc.currentPosition > 3000 || !mc.hasPreviousMediaItem()) mc.seekTo(0) else mc.seekToPreviousMediaItem() }
    fun seekTo(ms: Long) { c?.seekTo(ms); publish() }
    fun setShuffle(on: Boolean) { c?.shuffleModeEnabled = on }
    fun cycleRepeat() { val mc = c ?: return; mc.repeatMode = when (mc.repeatMode) { Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL; Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE; else -> Player.REPEAT_MODE_OFF } }
    /** Jump to the [k]th track of the queue as shown (play order). */
    fun jumpTo(k: Int) { val mc = c ?: return; if (Perform.refusesPlayer(repo)) return; playOrder(mc).getOrNull(k)?.let { mc.seekTo(it, 0); mc.play() } }
    fun removeAt(k: Int) { val mc = c ?: return; playOrder(mc).getOrNull(k)?.let { if (it != mc.currentMediaItemIndex) mc.removeMediaItem(it) } }

    private fun publish() {
        val mc = c ?: return
        val ord = playOrder(mc)
        val queue = ord.map { mc.getMediaItemAt(it).mediaId }
        state.value = PlayerState(
            current = mc.currentMediaItem?.mediaId,
            playing = mc.isPlaying, buffering = mc.playbackState == Player.STATE_BUFFERING,
            positionMs = mc.currentPosition.coerceAtLeast(0), durationMs = mc.duration.takeIf { it > 0 } ?: 0,
            shuffle = mc.shuffleModeEnabled, repeat = mc.repeatMode,
            queue = queue, queuePos = ord.indexOf(mc.currentMediaItemIndex).coerceAtLeast(0), label = label,
        )
        if (mc.isPlaying && ticker?.isActive != true) ticker = scope.launch {
            while (c?.isPlaying == true) { state.value = state.value.copy(positionMs = c!!.currentPosition, durationMs = c!!.duration.takeIf { it > 0 } ?: 0); delay(500) }
        }
    }

    // Convert the next few tracks on the Mac before they're needed.
    private fun prefetchAhead() {
        val mc = c ?: return
        val ord = playOrder(mc); val k = ord.indexOf(mc.currentMediaItemIndex)
        val q = Streaming.quality.value.let { if (it == "auto") "low" else it }  // low is cheap to make; high is mostly ready
        repo.prefetch(ord.drop(k).take(4).map { mc.getMediaItemAt(it).mediaId }, q)
    }

    // The queue survives the app being closed: restored paused, where it was.
    private fun save() {
        val mc = c ?: return
        val ids = (0 until mc.mediaItemCount).map { mc.getMediaItemAt(it).mediaId }
        prefs.edit().putString("ids", ids.joinToString(",")).putInt("index", mc.currentMediaItemIndex).putString("label", label).putLong("pos", mc.currentPosition)
            .putBoolean("shuffle", mc.shuffleModeEnabled).apply()
    }
    /** The library arrived (it may load after the controller connects): restore the last queue, map ids to tracks. */
    fun onLibrary() { val mc = c ?: return; if (mc.mediaItemCount == 0) restore() else publish() }

    /** The last queue, for resuming from a media button with the app closed: (items, index, position). */
    fun resumable(): Triple<List<MediaItem>, Int, Long>? {
        val L = repo.lib.value ?: return null
        val ids = prefs.getString("ids", "")!!.split(",").filter { it.isNotEmpty() }
        val (left, at, same) = startAt(ids, prefs.getInt("index", 0)) { L[it] != null }
        val items = left.mapNotNull { item(it) }
        if (items.isEmpty()) return null
        return Triple(items, at, if (same) prefs.getLong("pos", 0) else 0L)
    }

    private fun restore() {
        val mc = c ?: return
        val (items, at, pos) = resumable() ?: return
        mc.shuffleModeEnabled = prefs.getBoolean("shuffle", false)
        mc.setMediaItems(items, at, pos)
        mc.prepare()
        publish()
    }
}
