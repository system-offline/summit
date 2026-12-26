package com.willlauer.summit.playback

import android.content.Context
import android.content.Intent
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ShuffleOrder
import androidx.media3.session.MediaButtonReceiver
import com.willlauer.summit.perform.Perform

/**
 * The player as the rest of the app and the system see it. It never starts while [refuses] says so (a mix is running in
 * Perform), whoever asks. With shuffle on, songs added to the queue go where they were put: right after the one playing
 * ("Play next"), or last. ExoPlayer alone would drop them at a random place, even among the songs already played.
 */
@OptIn(UnstableApi::class)
class MixGuard(private val exo: ExoPlayer, private val refuses: () -> Boolean) : ForwardingPlayer(exo) {
    override fun play() { if (!refuses()) super.play() }
    override fun setPlayWhenReady(playWhenReady: Boolean) { if (!playWhenReady || !refuses()) super.setPlayWhenReady(playWhenReady) }

    override fun addMediaItem(mediaItem: MediaItem) = addMediaItems(exo.mediaItemCount, listOf(mediaItem))
    override fun addMediaItem(index: Int, mediaItem: MediaItem) = addMediaItems(index, listOf(mediaItem))
    override fun addMediaItems(mediaItems: MutableList<MediaItem>) = addMediaItems(exo.mediaItemCount, mediaItems)
    override fun addMediaItems(index: Int, mediaItems: List<MediaItem>) {
        if (!exo.shuffleModeEnabled || exo.mediaItemCount == 0) { exo.addMediaItems(index, mediaItems); return }
        val at = index.coerceIn(0, exo.mediaItemCount)
        val order = shuffledWith(playOrder(exo), exo.currentMediaItemIndex, at, mediaItems.size)
        exo.addMediaItems(at, mediaItems)
        if (order.size == exo.mediaItemCount) exo.setShuffleOrder(ShuffleOrder.DefaultShuffleOrder(order.toIntArray(), System.nanoTime()))
    }
}

/** The queue's positions in the order they play (shuffle applied). */
fun playOrder(p: Player): List<Int> {
    val tl = p.currentTimeline
    if (tl.isEmpty) return emptyList()
    val out = ArrayList<Int>()
    var w = tl.getFirstWindowIndex(p.shuffleModeEnabled)
    while (w != C.INDEX_UNSET && out.size < tl.windowCount) { out.add(w); w = tl.getNextWindowIndex(w, Player.REPEAT_MODE_OFF, p.shuffleModeEnabled) }
    return out
}

/** The play [order] after [n] songs join the queue at position [at]: right after the [current] one if that's where they
 *  were put, else last. */
fun shuffledWith(order: List<Int>, current: Int, at: Int, n: Int): List<Int> {
    val moved = order.map { if (it >= at) it + n else it }
    val new = (at until at + n).toList()
    val k = if (at == current + 1) order.indexOf(current) + 1 else moved.size
    return moved.take(k) + new + moved.drop(k)
}

/** Where to start [ids] when some songs have left the library ([has]): the ones that are left, the place of the one at
 *  [index] (or of the next one still there), and whether that is the same song. */
fun startAt(ids: List<String>, index: Int, has: (String) -> Boolean): Triple<List<String>, Int, Boolean> {
    val left = ids.filter(has)
    val before = ids.take(index.coerceAtLeast(0)).count(has)
    return Triple(left, before.coerceIn(0, (left.size - 1).coerceAtLeast(0)), ids.getOrNull(index)?.let(has) == true)
}

/** After a song failed: go on to the next one, or stop here. With no connection ([network]) the songs after it would only
 *  fail too, unless the next is on the phone ([nextHere]); [failures] in a row mean something else is wrong. */
fun skipAfterError(network: Boolean, nextHere: Boolean, failures: Int) = if (network) nextHere else failures < 3

/** A play button on a headset with the player closed. While Perform runs it must not even wake the player's service:
 *  Android stops an app whose service was started for playing and then doesn't play. */
@OptIn(UnstableApi::class)
class PlayButtonReceiver : MediaButtonReceiver() {
    public override fun shouldStartForegroundService(context: Context, intent: Intent) = !Perform.running.value
}
