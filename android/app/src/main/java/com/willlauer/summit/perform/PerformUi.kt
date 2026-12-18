package com.willlauer.summit.perform

import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import com.willlauer.summit.data.Repo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Where a dragged track can be dropped. */
sealed interface DropTarget {
    data class Deck(val i: Int) : DropTarget
    /** [tray]: the chip in the drag tray (the playlists tab has its own row for the same playlist). */
    data class Playlist(val id: Int, val tray: Boolean = false) : DropTarget
    data object NewPlaylist : DropTarget
}

/** The target under [p], if any (the smallest, so a chip inside a larger zone wins). */
fun <T> hitTest(targets: Map<T, Rect>, p: Offset): T? =
    targets.entries.filter { it.value.contains(p) }.minByOrNull { it.value.width * it.value.height }?.key

/** A track being dragged: its library index and where the finger is (in the Perform screen's coordinates). */
data class Drag(val track: Int, val at: Offset)

/** Which part of the browser shows: tracks, the playlist list, or one playlist. */
sealed interface BrowseTab {
    data object Tracks : BrowseTab
    data object Playlists : BrowseTab
    data class Open(val id: Int) : BrowseTab
}

/**
 * Perform's UI state shared by the screen, the browser and the playlists: the drag in progress and the drop targets,
 * messages with Undo, the browser tab, and the actions every place uses (load a deck, add to a playlist).
 */
class PerformUi(/** Lives as long as the Perform screen: edits started here finish even if the view that started them goes. */ val scope: CoroutineScope, private val repo: Repo, val snack: SnackbarHostState) {
    var drag by mutableStateOf<Drag?>(null)
    val targets = mutableStateMapOf<DropTarget, Rect>()
    var tab by mutableStateOf<BrowseTab>(BrowseTab.Tracks)
    /** A track waiting for the playlist being named (dropped on "New playlist"). */
    var pendingNew by mutableStateOf<Int?>(null)
    var naming by mutableStateOf(false)

    val over: DropTarget? get() = drag?.let { hitTest(targets, it.at) }

    /** Playlists made, opened or added to here, latest first: they lead the drag tray and the + menu. */
    val recent = mutableStateListOf<Int>()
    fun touch(id: Int) { recent.remove(id); recent.add(0, id) }

    /** [editable] playlists with the ones used here first. */
    fun ordered(ps: List<com.willlauer.summit.data.Playlist>) = recentFirst(editable(ps), recent) { it.id }

    /** A message at the bottom of the screen; with [undo], an Undo button that runs it. */
    fun say(msg: String, undo: (suspend () -> Unit)? = null) = scope.launch {
        snack.currentSnackbarData?.dismiss()
        val r = snack.showSnackbar(msg, actionLabel = if (undo != null) "Undo" else null, withDismissAction = undo == null,
            duration = if (undo != null) SnackbarDuration.Long else SnackbarDuration.Short)
        if (r == SnackbarResult.ActionPerformed) undo?.invoke()
    }

    /** Load [i] into [deck]: refused (with why) if the deck is playing; replacing a paused track can be undone. */
    fun load(deck: Int, i: Int) = scope.launch {
        val s = Perform.snap.value.s
        val before = Perform.trackOn(deck, s)?.takeIf { s.deck(deck).path != null && it != i }
        val err = Perform.load(deck, i)
        val name = repo.lib.value?.tracks?.getOrNull(i)?.name ?: "Track"
        when {
            err != null -> say(err)
            before != null -> say("“$name” is on deck ${"AB"[deck]}", undo = { Perform.load(deck, before)?.let { say(it) } })
        }
    }

    /** Add [i] to playlist [id] (with Undo). */
    fun addTo(id: Int, i: Int) = scope.launch {
        val p = repo.playlist(id) ?: return@launch
        val tid = repo.lib.value?.tracks?.getOrNull(i)?.id ?: return@launch
        if (id < 0) { say("“${p.name}” comes from rekordbox or the Music app, so it can't be changed here."); return@launch }
        if (tid in p.ids) { say("Already in “${p.name}”"); return@launch }
        touch(id)
        repo.add(id, listOf(i))
        say("Added to “${p.name}”", undo = { repo.remove(id, i) })
    }

    /** Drop the dragged track where the finger is. */
    fun drop() {
        val d = drag ?: return
        val t = over
        drag = null
        when (t) {
            is DropTarget.Deck -> load(t.i, d.track)
            is DropTarget.Playlist -> addTo(t.id, d.track)
            DropTarget.NewPlaylist -> { pendingNew = d.track; naming = true; tab = BrowseTab.Playlists }
            null -> say("Drop it on deck A or B, or on a playlist")
        }
    }
}

val LocalPerform = compositionLocalOf<PerformUi> { error("no PerformUi") }

/** Snap [t] to the nearest beat of the grid (first beat at [offset], [bpm] in track time); unchanged without a grid. */
fun quantize(t: Double, bpm: Double?, offset: Double?): Double {
    if (bpm == null || bpm <= 0 || offset == null) return t
    val period = 60.0 / bpm
    return (offset + Math.round((t - offset) / period) * period).coerceAtLeast(0.0)
}

/** [items] with those whose key is in [recent] first, in [recent]'s order; the rest keep their order. */
fun <T, K> recentFirst(items: List<T>, recent: List<K>, key: (T) -> K): List<T> {
    val rank = recent.withIndex().associate { it.value to it.index }
    return items.sortedBy { rank[key(it)] ?: Int.MAX_VALUE }
}

/** "1 track", "5 tracks". */
fun tracks(n: Int) = if (n == 1) "1 track" else "$n tracks"
