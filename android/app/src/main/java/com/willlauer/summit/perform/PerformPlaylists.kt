package com.willlauer.summit.perform

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.willlauer.summit.data.Playlist
import com.willlauer.summit.ui.C
import com.willlauer.summit.ui.IconButton
import com.willlauer.summit.ui.Keys
import com.willlauer.summit.ui.LocalApp
import com.willlauer.summit.ui.PI
import kotlinx.coroutines.launch
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState

/** A name for a new playlist that isn't taken yet: "New playlist", "New playlist 2", … */
fun freshName(taken: Collection<String>, base: String = "New playlist"): String {
    val t = taken.map { it.trim().lowercase() }.toSet()
    if (base.lowercase() !in t) return base
    var n = 2
    while ("$base $n".lowercase() in t) n++
    return "$base $n"
}

/** [ids] with [id] put back at [index] (for Undo after a remove), unless it's already there. */
fun reinsert(ids: List<String>, id: String, index: Int): List<String> =
    if (id in ids) ids else ids.toMutableList().apply { add(index.coerceIn(0, size), id) }

/**
 * A field for naming a playlist, focused straight away; Save (or the keyboard's Done) saves, × cancels. [placeholder]
 * shows while it's empty and is the name used if nothing is typed.
 */
@Composable
private fun NameField(initial: String, label: String, onSave: (String) -> Unit, onCancel: () -> Unit, placeholder: String = "") {
    var name by remember { mutableStateOf(initial) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val save = { name.trim().ifEmpty { placeholder.trim() }.takeIf { it.isNotEmpty() }?.let(onSave) }
    Row(Modifier.fillMaxWidth().height(48.dp).background(C.Sign.copy(alpha = .10f)).padding(start = PanelPad), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp), color = C.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Box(contentAlignment = Alignment.CenterStart) {
                if (name.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyMedium, color = C.Faint, maxLines = 1)
                com.willlauer.summit.ui.KeyField(name, { name = it }, Modifier.fillMaxWidth().focusRequester(focus), textStyle = MaterialTheme.typography.bodyMedium,
                    capitalize = true, onDone = { save() })
            }
        }
        IconButton(onClick = onCancel) { Icon(PI.Close, "Cancel", Modifier.size(18.dp), tint = C.Muted) }
        FlatButton("Save", { save() }, Modifier.padding(end = 6.dp), accent = true)
    }
}

/** Every playlist, with "New playlist" on top. Tap one to open it; drop a dragged track on one to add it. */
@Composable
fun PlaylistsTab(modifier: Modifier) {
    val app = LocalApp.current
    val ui = LocalPerform.current
    val scope = ui.scope   // not the view's: a delete or rename must finish after the view closes
    val playlists by app.repo.playlists.collectAsStateWithLifecycle()
    val lib = app.repo.lib.collectAsStateWithLifecycle().value
    val mine = editable(playlists)
    val theirs = playlists.filter { it.id < 0 }
    Column(modifier) {
        if (ui.naming) {
            val track = ui.pendingNew?.let { lib?.tracks?.getOrNull(it) }
            NameField("", if (track != null) "NEW PLAYLIST WITH “${track.name.uppercase()}”" else "NAME YOUR NEW PLAYLIST", onSave = { name ->
                val first = ui.pendingNew
                ui.naming = false; ui.pendingNew = null
                scope.launch {
                    val id = app.repo.create(name, listOfNotNull(first))
                    if (id == null) ui.say("Couldn't make the playlist. Check the connection to Summit on the Mac and try again.")
                    else { ui.touch(id); ui.tab = BrowseTab.Open(id); ui.say("Made “$name”" + if (first != null) " with 1 track" else "") }
                }
            }, onCancel = { ui.naming = false; ui.pendingNew = null }, placeholder = freshName(playlists.map { it.name }))
        } else {
            Row(Modifier.fillMaxWidth().height(44.dp).clickable { ui.naming = true }.padding(horizontal = PanelPad), verticalAlignment = Alignment.CenterVertically) {
                Text("＋", style = MaterialTheme.typography.titleMedium.copy(shadow = null), color = C.Tube)
                Spacer(Modifier.width(10.dp))
                Text("New playlist", style = MaterialTheme.typography.bodyMedium, color = C.Tube)
            }
        }
        Hairline()
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = if (Keys.target != null) Keys.height else 4.dp)) {
            if (mine.isEmpty()) item { Empty("No playlists yet. Tap ＋ New playlist, or hold a track and drop it on “New playlist”.") }
            items(mine, key = { it.id }) { p -> PlaylistRow(p) }
            if (theirs.isNotEmpty()) item { Text("FROM REKORDBOX AND MUSIC (READ-ONLY)", Modifier.padding(horizontal = PanelPad, vertical = 8.dp),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp), color = C.Muted) }
            items(theirs, key = { it.id }) { p -> PlaylistRow(p) }
        }
    }
}

@Composable
private fun PlaylistRow(p: Playlist) {
    val ui = LocalPerform.current
    val t = DropTarget.Playlist(p.id)
    val lit = ui.drag != null && ui.over == t
    Row(Modifier.fillMaxWidth().height(44.dp).dropTarget(t).background(if (lit) C.Green.copy(alpha = .18f) else Color.Transparent)
        .clickable { ui.tab = BrowseTab.Open(p.id) }.padding(horizontal = PanelPad), verticalAlignment = Alignment.CenterVertically) {
        Text(p.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = if (p.id < 0) C.Muted else C.Text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(if (lit) "drop to add" else "${p.ids.size}", style = MaterialTheme.typography.labelSmall, color = if (lit) C.Green else C.Faint)
        Spacer(Modifier.width(6.dp))
        Icon(PI.Right, null, Modifier.size(16.dp), tint = C.Faint)
    }
    Hairline()
}

/**
 * One playlist: its tracks (tap / A / B / drag to load, ≡ to reorder, × to remove), the name (tap to rename) and
 * Delete. Every change can be undone from the message that follows it. Drop a dragged track anywhere on it to add.
 */
@Composable
fun PlaylistView(id: Int, s: PerformState, modifier: Modifier) {
    val app = LocalApp.current
    val ui = LocalPerform.current
    val repo = app.repo
    val scope = ui.scope   // not the view's: a delete or rename must finish after the view closes
    val haptic = LocalHapticFeedback.current
    val playlists by repo.playlists.collectAsStateWithLifecycle()
    val lib = repo.lib.collectAsStateWithLifecycle().value ?: return
    val p = playlists.firstOrNull { it.id == id } ?: run { LaunchedEffect(Unit) { ui.tab = BrowseTab.Playlists }; return }
    val canEdit = p.id >= 0
    LaunchedEffect(p.id) { if (canEdit) ui.touch(p.id) }
    var renaming by remember { mutableStateOf(false) }
    var order by remember(p.ids) { mutableStateOf(p.ids.mapNotNull { lib.byId[it] }) }
    val target = loadTarget(s)
    val ref = reference(target, s) { d -> Perform.trackOn(d, s)?.let { lib.tracks.getOrNull(it)?.key } }
    val list = rememberLazyListState()
    val reorder = rememberReorderableLazyListState(list) { from, to ->
        val a = order.indexOf(from.key as? Int ?: return@rememberReorderableLazyListState)
        val b = order.indexOf(to.key as? Int ?: return@rememberReorderableLazyListState)
        if (a < 0 || b < 0) return@rememberReorderableLazyListState
        order = order.toMutableList().apply { add(b, removeAt(a)) }
        haptic.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
    }
    fun saveOrder() {
        val before = p.ids
        val ids = order.map { lib.tracks[it].id } + p.ids.filter { lib.byId[it] == null }
        if (ids != before) scope.launch { repo.reorder(p.id, ids); ui.say("Order saved", undo = { repo.reorder(p.id, before) }) }
    }
    val dropT = DropTarget.Playlist(p.id)
    val lit = ui.drag != null && ui.over == dropT

    Column(modifier.dropTarget(dropT).background(if (lit) C.Green.copy(alpha = .10f) else Color.Transparent)) {
        // header: back, name (tap to rename), delete
        if (renaming) NameField(p.name, "RENAME", onSave = { name ->
            renaming = false
            val old = p.name
            if (name != old) scope.launch { repo.rename(p.id, name); ui.say("Renamed to “$name”", undo = { repo.rename(p.id, old) }) }
        }, onCancel = { renaming = false })
        else Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = { ui.tab = BrowseTab.Playlists }) { Icon(PI.Back, "All playlists", tint = C.Muted) }
            Column(Modifier.weight(1f).clickable(enabled = canEdit) { renaming = true }) {
                Text(p.name, style = MaterialTheme.typography.bodyMedium, color = C.Hi, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (canEdit) "${tracks(order.size)} · tap the name to rename" else "${tracks(order.size)} · read-only (from rekordbox or Music)",
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp), color = C.Muted, maxLines = 1)
            }
            if (canEdit) FlatButton("Delete", {
                val name = p.name; val idxs = order; val folder = p.folder
                ui.tab = BrowseTab.Playlists
                scope.launch {
                    repo.delete(p.id)
                    ui.say("Deleted “$name”", undo = { repo.create(name, idxs, folder)?.let { ui.tab = BrowseTab.Open(it) } })
                }
            }, Modifier.padding(end = 6.dp))
        }
        Hairline()
        if (lit) Text("Drop to add to “${p.name}”", Modifier.fillMaxWidth().padding(PanelPad), style = MaterialTheme.typography.labelMedium, color = C.Green)
        if (order.isEmpty()) Empty(if (canEdit) "Empty. Go to TRACKS and tap ＋ on a track, or hold a track and drop it here." else "Nothing from this playlist is on the card.")
        LazyColumn(Modifier.weight(1f), state = list, contentPadding = PaddingValues(bottom = if (Keys.target != null) Keys.height else 4.dp)) {
            itemsIndexed(order, key = { _, i -> i }) { k, i ->
                ReorderableItem(reorder, key = i, enabled = canEdit) { dragging ->
                    TrackRow(i, s, target, ref, Modifier.background(if (dragging) C.Raised2 else Color.Transparent), trailing = if (!canEdit) ({}) else ({
                        // ×: remove (with Undo); ≡: hold and drag to reorder
                        Box(Modifier.size(width = 34.dp, height = 44.dp).clickable {
                            val tid = lib.tracks[i].id
                            scope.launch {
                                repo.remove(p.id, i)
                                ui.say("Removed “${lib.tracks[i].name}”", undo = { repo.edit(p.id) { ids -> reinsert(ids, tid, k) } })
                            }
                        }, contentAlignment = Alignment.Center) { Icon(PI.Close, "Remove from playlist", Modifier.size(16.dp), tint = C.Muted) }
                        Box(Modifier.size(width = 34.dp, height = 44.dp).draggableHandle(onDragStopped = { saveOrder() }), contentAlignment = Alignment.Center) {
                            Text("≡", style = MaterialTheme.typography.titleMedium.copy(shadow = null), color = C.Muted)
                        }
                    }))
                }
            }
        }
    }
}
