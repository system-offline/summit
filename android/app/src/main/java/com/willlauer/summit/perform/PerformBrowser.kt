package com.willlauer.summit.perform

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.willlauer.summit.data.Card
import com.willlauer.summit.ui.C
import com.willlauer.summit.ui.IconButton
import com.willlauer.summit.ui.Keys
import com.willlauer.summit.ui.LocalApp
import com.willlauer.summit.ui.PI
import kotlin.math.abs

/** What the browser matches against: the deck that isn't being loaded, its tempo (as played) and key. */
data class Reference(val deck: Int, val bpm: Double?, val key: String?)

fun reference(target: Int, s: PerformState, keyOf: (Int) -> String?): Reference? {
    val other = 1 - target
    val d = s.deck(other)
    if (d.path == null) return null
    return Reference(other, d.effectiveBpm ?: d.bpm?.times(d.rate), keyOf(other))
}

enum class Match { All, Tempo, Key, Both }

/**
 * The rows to show from [pool] (song ids): only those that fit [match] against [ref], then ordered.
 * [keepOrder] (a search's relevance) keeps the pool's order; otherwise nearest tempo to the reference first, or by BPM
 * with no reference. Tracks without a BPM go last.
 */
fun <T> rankTracks(pool: List<T>, bpm: (T) -> Double?, key: (T) -> String?, ref: Reference?, match: Match, keepOrder: Boolean, limit: Int = 300): List<T> {
    val tempo = { i: T -> bpmMatch(bpm(i), ref?.bpm) }
    val keyOk = { i: T -> Camelot.compatible(key(i), ref?.key) }
    val f = when (match) {
        Match.All -> pool
        Match.Tempo -> pool.filter(tempo)
        Match.Key -> pool.filter(keyOk)
        Match.Both -> pool.filter { tempo(it) && keyOk(it) }
    }
    val sorted = when {
        keepOrder -> f
        ref?.bpm != null -> f.sortedBy { bpm(it)?.let { b -> abs(b - ref.bpm) } ?: Double.MAX_VALUE }
        else -> f.sortedBy { bpm(it) ?: Double.MAX_VALUE }
    }
    return sorted.take(limit)
}

/** Tracks the player can load: those on the card (all of them with the stand-in engine and no card). */
@Composable
fun rememberPool(): List<String> {
    val lib = LocalApp.current.repo.lib.collectAsStateWithLifecycle().value ?: return emptyList()
    val card by Card.state.collectAsStateWithLifecycle()
    val onCard = card.info != null
    val native = Perform.engine?.native == true
    // the real engine plays files only: without a card, list just what it can open (test files in debug builds)
    return remember(lib, card, native) { lib.tracks.map { it.id }.filter { if (onCard) Card.has(it) else !native || Perform.canLoad(it) } }
}

/**
 * The main view: Tracks (the card, searchable, matched to the other deck) or Playlists (make and edit them here).
 * Tap a track to load the free deck, tap A or B, or hold and drag it onto a deck or a playlist; + adds to a playlist.
 */
@Composable
fun PerformBrowser(s: PerformState, modifier: Modifier) {
    val ui = LocalPerform.current
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = PanelPad, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            val on = if (ui.tab == BrowseTab.Tracks) 0 else 1
            Segment(listOf("TRACKS", "PLAYLISTS"), on) { ui.tab = if (it == 0) BrowseTab.Tracks else BrowseTab.Playlists; ui.naming = false }
        }
        Hairline()
        when (val t = ui.tab) {
            BrowseTab.Tracks -> TracksTab(s, Modifier.weight(1f))
            BrowseTab.Playlists -> PlaylistsTab(Modifier.weight(1f))
            is BrowseTab.Open -> PlaylistView(t.id, s, Modifier.weight(1f))
        }
    }
}

@Composable
private fun TracksTab(s: PerformState, modifier: Modifier) {
    val app = LocalApp.current
    val ui = LocalPerform.current
    val lib = app.repo.lib.collectAsStateWithLifecycle().value ?: return
    val card by Card.state.collectAsStateWithLifecycle()
    var q by rememberSaveable { mutableStateOf("") }
    var match by rememberSaveable { mutableStateOf(Match.All) }
    val target = loadTarget(s)
    val ref = reference(target, s) { d -> lib[Perform.trackOn(d, s)]?.key }
    val pool = rememberPool()
    // the track being matched against (it would always "fit" itself, so filters leave it out)
    val refTrack = ref?.let { Perform.trackOn(it.deck, s) }
    val list = rememberLazyListState()
    // Ranked by the tempo that deck had when it was picked (or the search or filter changed), not by every move of its fader.
    var held by remember(ref?.deck, refTrack, ref?.bpm == null, q, match) { mutableStateOf(ref?.bpm) }
    val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset == 0 } }
    val busy = ui.drag != null || list.isScrollInProgress
    LaunchedEffect(ref?.bpm?.let { Math.round(it * 20) }, atTop, busy, q, match) {
        kotlinx.coroutines.delay(1500)
        val next = rankTempo(held, ref?.bpm, still = true, atTop = atTop, busy = busy)
        if (next != held) { held = next; list.requestScrollToItem(0) }
    }
    val rank = ref?.copy(bpm = held)
    val rows = remember(lib, pool, q, match, rank, refTrack) {
        val base = if (q.isBlank()) pool else { val inPool = pool.toHashSet(); lib.searchSongs(q, 1000).filter { it in inPool } }
        rankTracks(if (match == Match.All) base else base.filter { it != refTrack }, { lib[it]?.bpm?.toDouble() }, { lib[it]?.key }, rank, match, keepOrder = q.isNotBlank())
    }
    // a new search, filter or track to match against re-ranks the list: show its top (the best fits)
    LaunchedEffect(q, match, ref?.deck, refTrack, ref?.bpm == null, ref?.key) { list.scrollToItem(0) }
    LaunchedEffect(ref == null) { if (ref == null) match = Match.All }   // filters only exist with something to match
    Column(modifier) {
        Row(Modifier.fillMaxWidth().height(44.dp).padding(start = PanelPad), verticalAlignment = Alignment.CenterVertically) {
            Icon(PI.Search, null, Modifier.size(18.dp), tint = C.Faint)
            Spacer(Modifier.width(8.dp))
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                if (q.isEmpty()) Text("Search title, artist, album", style = MaterialTheme.typography.bodyMedium, color = C.Faint, maxLines = 1)
                com.willlauer.summit.ui.KeyField(q, { q = it }, Modifier.fillMaxWidth(), textStyle = MaterialTheme.typography.bodyMedium)
            }
            if (q.isNotEmpty()) IconButton(onClick = { q = "" }) { Icon(PI.Close, "Clear search", Modifier.size(18.dp), tint = C.Muted) }
            Text("${rows.size}${if (rows.size == 300) "+" else ""}", Modifier.padding(horizontal = 6.dp), style = MaterialTheme.typography.labelSmall, color = C.Faint)
        }
        Hairline()
        // Matching: only once the other deck has a track (that's what tracks are matched against)
        val both = s.deck(0).playing && s.deck(1).playing
        if (ref != null && !both) Row(Modifier.fillMaxWidth().padding(horizontal = PanelPad, vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("FITS DECK ${"AB"[ref.deck]}", style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp), color = C.Muted)
                Text("${ref.bpm?.let { "%.1f".format(it) } ?: "?"} · ${Camelot.parse(ref.key)?.toString() ?: "?"}", style = MaterialTheme.typography.labelMedium.copy(fontSize = 11.sp),
                    color = DeckColor[ref.deck], maxLines = 1)
            }
            Segment(listOf("ALL", "BPM", "KEY", "BOTH"), match.ordinal) { match = Match.entries[it] }
        } else {
            val hint = when {
                both -> "Both decks are playing: pause one to load into it"
                else -> "Tap a track to load deck ${"AB"[target]}, or hold it and drag"
            }
            Text(hint, Modifier.fillMaxWidth().padding(horizontal = PanelPad, vertical = 5.dp), style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, letterSpacing = .3.sp),
                color = if (both) CueColor else C.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Hairline()
        if (rows.isEmpty()) Empty(when {
            q.isNotBlank() -> "Nothing matches “$q”. Try fewer words."
            match != Match.All -> "No tracks fit deck ${"AB"[ref!!.deck]}. Tap ALL to see everything."
            card.info == null && Perform.engine?.native == true -> "No synced card in the player. Only tracks on the card can play here: sync one from Summit on the Mac."
            else -> "No tracks on the card yet. Sync the card from Summit on the Mac."
        })
        LazyColumn(Modifier.weight(1f), state = list, contentPadding = PaddingValues(bottom = if (Keys.target != null) Keys.height else 4.dp)) {
            items(rows, key = { it }) { i -> TrackRow(i, s, target, ref) }
        }
    }
}

/** A short teaching line where a list would be. */
@Composable
fun Empty(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(horizontal = PanelPad, vertical = 18.dp), style = MaterialTheme.typography.bodySmall, color = C.Muted, textAlign = TextAlign.Center)
}

/**
 * One track: tap to load [target] (the free deck); A / B load that deck; hold and drag onto a deck or a playlist;
 * + adds it to a playlist. [trailing] replaces + (a playlist's remove and reorder controls).
 */
@Composable
fun TrackRow(i: String, s: PerformState, target: Int, ref: Reference?, modifier: Modifier = Modifier, trailing: (@Composable RowScope.() -> Unit)? = null) {
    val app = LocalApp.current
    val ui = LocalPerform.current
    val lib = app.repo.lib.collectAsStateWithLifecycle().value ?: return
    val t = lib[i] ?: return
    val tempoOk = bpmMatch(t.bpm?.toDouble(), ref?.bpm)
    val keyOk = Camelot.compatible(t.key, ref?.key)
    val loadable = Perform.canLoad(i)
    val onDeck = (0..1).firstOrNull { Perform.trackOn(it, s) == i }
    val dragging = ui.drag?.track == i
    Row(modifier.fillMaxWidth().height(44.dp).background(if (dragging) C.Sign.copy(alpha = .18f) else Color.Transparent)
        .dragSource(i).clickable { if (loadable) ui.load(target, i) else Perform.refusal(target, i)?.let { ui.say(it) } }
        .padding(start = PanelPad - 6.dp), verticalAlignment = Alignment.CenterVertically) {
        // margin: both tempo and key fit the other deck
        Box(Modifier.width(2.dp).height(26.dp).background(if (tempoOk && keyOk) C.Green else Color.Transparent))
        Spacer(Modifier.width(4.dp))
        Column(Modifier.weight(1f)) {
            Text(t.name, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp), color = if (onDeck != null) DeckColor[onDeck] else if (loadable) C.Text else C.Faint,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text((if (onDeck != null) "on deck ${"AB"[onDeck]} · " else "") + t.by, style = MaterialTheme.typography.bodySmall.copy(fontSize = 10.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(t.bpm?.toString() ?: "—", Modifier.width(26.dp), style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp),
            color = if (tempoOk) C.Hi else C.Faint, textAlign = TextAlign.End)
        Text(Camelot.parse(t.key)?.toString() ?: t.key ?: "—", Modifier.width(30.dp), style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp),
            color = if (keyOk) C.Green else C.Faint, maxLines = 1, textAlign = TextAlign.End)
        for (d in 0..1) {
            val busy = s.deck(d).playing
            val ok = loadable && !busy
            Box(Modifier.size(width = 34.dp, height = 44.dp).clickable { if (ok) ui.load(d, i) else Perform.refusal(d, i)?.let { ui.say(it) } }, contentAlignment = Alignment.Center) {
                Box(Modifier.size(26.dp).border(1.dp, if (ok) DeckColor[d].copy(alpha = .6f) else C.Line.copy(alpha = .4f)), contentAlignment = Alignment.Center) {
                    Text("AB"[d].toString(), style = MaterialTheme.typography.labelMedium, color = if (ok) DeckColor[d] else C.Faint)
                }
            }
        }
        if (trailing != null) trailing() else AddMenu(i)
    }
}

/** + on a track: pick a playlist to add it to, or start a new one with it. */
@Composable
private fun AddMenu(i: String) {
    val app = LocalApp.current
    val ui = LocalPerform.current
    val playlists by app.repo.playlists.collectAsStateWithLifecycle()
    var open by remember { mutableStateOf(false) }
    Box {
        Box(Modifier.size(width = 36.dp, height = 44.dp).clickable { open = true }, contentAlignment = Alignment.Center) {
            Text("+", style = MaterialTheme.typography.titleLarge.copy(fontSize = 20.sp, shadow = null), color = C.Tube)
        }
        DropdownMenu(open, { open = false }, containerColor = C.Raised2) {
            Text("ADD TO PLAYLIST", Modifier.padding(horizontal = 12.dp, vertical = 6.dp), style = MaterialTheme.typography.labelSmall, color = C.Muted)
            DropdownMenuItem({ Text("＋ New playlist…", color = C.Tube) }, { open = false; ui.pendingNew = i; ui.naming = true; ui.tab = BrowseTab.Playlists })
            ui.ordered(playlists).forEach { p ->
                DropdownMenuItem({ Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis) }, { open = false; ui.addTo(p.id, i) })
            }
        }
    }
}

/** Playlists Summit can change (rekordbox / Music app ones are read-only), most recently changed first. */
fun editable(ps: List<com.willlauer.summit.data.Playlist>) = ps.filter { it.id >= 0 }.sortedByDescending { it.updated ?: 0.0 }

/** Hold and drag this track: it follows the finger and drops on a deck or a playlist (PerformUi.drop). */
@Composable
fun Modifier.dragSource(i: String): Modifier {
    val ui = LocalPerform.current
    val haptic = LocalHapticFeedback.current
    val fm = androidx.compose.ui.platform.LocalFocusManager.current
    var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    return this.onGloballyPositioned { coords = it }.pointerInput(i) {
        detectDragGesturesAfterLongPress(
            onDragStart = { o ->
                fm.clearFocus(); Keys.target = null  // the keyboard would cover the playlists to drop on
                coords?.let { c -> haptic.performHapticFeedback(HapticFeedbackType.LongPress); ui.drag = Drag(i, c.localToRoot(o)) } },
            onDrag = { ch, amount -> ch.consume(); ui.drag = ui.drag?.let { it.copy(at = it.at + amount) } },
            onDragEnd = { ui.drop() },
            onDragCancel = { ui.drag = null },
        )
    }
}

/** Register this element as a drop target (its bounds on screen) while it's shown. */
@Composable
fun Modifier.dropTarget(t: DropTarget): Modifier {
    val ui = LocalPerform.current
    DisposableEffect(t) { onDispose { ui.targets.remove(t) } }
    return this.onGloballyPositioned {
        val r = it.boundsInRoot()
        if (ui.targets[t] != r) ui.targets[t] = r
    }
}
