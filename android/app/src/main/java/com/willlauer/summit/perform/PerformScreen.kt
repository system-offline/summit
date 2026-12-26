package com.willlauer.summit.perform

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.zIndex
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.willlauer.summit.SummitApp
import com.willlauer.summit.ui.C
import com.willlauer.summit.ui.IconButton
import com.willlauer.summit.ui.LocalApp
import com.willlauer.summit.ui.PI
import kotlin.math.floor
import kotlin.math.max

/** Deck colours: A blue, B violet (from the Ice Wire palette). */
val DeckColor = listOf(Color(0xFF38B6FF), Color(0xFFA48BFF))
internal val CueColor = Color(0xFFFFB14D)
private val LowColor = Color(0xFF2F7BFF)

/** What's open over the browser. */
private sealed interface Panel {
    data object None : Panel
    data class Deck(val i: Int) : Panel
    data object Mixer : Panel
}

/**
 * Summit: Perform on the player's small portrait screen. The controller does the mixing, so the screen is mostly the
 * track browser; above it a two-line strip per deck (title, tempo, key, time left, and a thin whole-track waveform
 * showing where you are). Tap a deck for its controls; the header's mixer icon opens the mixer and controller.
 */
@Composable
fun PerformScreen() {
    val app = LocalApp.current
    val ctx = LocalContext.current.applicationContext as SummitApp
    remember { Perform.init(ctx) }
    LaunchedEffect(Unit) { Perform.start(ctx) }
    val view = LocalView.current
    DisposableEffect(Unit) {
        Perform.visible = true; view.keepScreenOn = true
        onDispose { Perform.visible = false; view.keepScreenOn = false }
    }
    val snap by Perform.snap.collectAsStateWithLifecycle()
    val waves by Perform.waveforms.collectAsStateWithLifecycle()
    val note by Perform.engineNote.collectAsStateWithLifecycle()
    val midiStatus by Perform.midi.status.collectAsStateWithLifecycle()
    var panel by remember { mutableStateOf<Panel>(Panel.None) }
    val scope = rememberCoroutineScope()
    val snack = remember { androidx.compose.material3.SnackbarHostState() }
    val ui = remember { PerformUi(scope, app.repo, snack) }
    var origin by remember { mutableStateOf(Offset.Zero) }

    // Frame clock for positions between polls; only ticks while a deck is playing.
    val frame = remember { mutableLongStateOf(System.nanoTime()) }
    val anyPlaying = snap.s.decks.any { it.playing }
    LaunchedEffect(anyPlaying) { if (anyPlaying) while (true) withFrameNanos { frame.longValue = System.nanoTime() } else frame.longValue = System.nanoTime() }

    CompositionLocalProvider(LocalPerform provides ui) {
    Box(Modifier.fillMaxSize().background(C.Bg).onGloballyPositioned { origin = it.positionInRoot() }) {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            TopBar(note != null, midiStatus, onBack = { app.nav.popBackStack() }, onMixer = { panel = Panel.Mixer })
            Hairline()
            for (i in 0..1) {
                DeckStrip(i, snap, waves[i], frame) { panel = Panel.Deck(i) }
                Hairline()
            }
            PerformBrowser(snap.s, Modifier.weight(1f))
        }
        when (val p = panel) {
            is Panel.Deck -> DeckSheet(p.i, snap, waves[p.i], frame, onDeck = { panel = Panel.Deck(it) }) { panel = Panel.None }
            Panel.Mixer -> MixerSheet(snap.s) { panel = Panel.None }
            Panel.None -> {}
        }
        BackHandler(panel != Panel.None) { panel = Panel.None }
        BackHandler(panel == Panel.None && ui.tab is BrowseTab.Open) { ui.tab = BrowseTab.Playlists }
        // while a track is dragged: playlists to drop it on (bottom), and the track under the finger
        ui.drag?.let { d ->
            DragTray(Modifier.align(Alignment.BottomCenter))
            DragGhost(d, origin)
        }
        androidx.compose.material3.SnackbarHost(snack, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = if (com.willlauer.summit.ui.Keys.target != null) com.willlauer.summit.ui.Keys.height else 0.dp)) { sd ->
            androidx.compose.material3.Snackbar(sd, containerColor = C.Raised2, contentColor = C.Text, actionColor = C.Tube, dismissActionContentColor = C.Muted,
                shape = androidx.compose.ui.graphics.RectangleShape)
        }
    }
    }
}

/** The deck to load into by default: the one that isn't playing (B if both are free and A has a track). */
fun loadTarget(s: PerformState): Int = when {
    s.deck(0).playing && !s.deck(1).playing -> 1
    s.deck(1).playing && !s.deck(0).playing -> 0
    s.deck(0).path != null && s.deck(1).path == null -> 1
    else -> 0
}

@Composable
private fun TopBar(standIn: Boolean, midi: MidiLink.Status, onBack: () -> Unit, onMixer: () -> Unit) {
    Row(Modifier.fillMaxWidth().height(40.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack) { Icon(PI.Back, "Back", tint = C.Muted) }
        Text("PERFORM", style = MaterialTheme.typography.titleMedium, maxLines = 1)
        if (standIn) Text("STAND-IN", Modifier.padding(start = 6.dp), style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = CueColor)
        Spacer(Modifier.weight(1f))
        // mixer + controller: the dot is the controller's connection
        val dot = when (midi) {
            is MidiLink.Status.Connected -> C.Green
            is MidiLink.Status.Connecting, is MidiLink.Status.Scanning -> CueColor
            else -> C.Faint
        }
        // labelled: the dot is the controller (green = connected)
        Row(Modifier.height(40.dp).clickable(onClick = onMixer).padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(7.dp).background(dot, androidx.compose.foundation.shape.CircleShape))
            Spacer(Modifier.width(6.dp))
            Text(if (midi is MidiLink.Status.Connected) "MIXER" else "MIXER · CONNECT", style = MaterialTheme.typography.labelMedium, color = C.Tube)
        }
    }
}

/** Deck title for [d] (track name, or what the deck is doing). */
@Composable
private fun deckTitle(i: Int, s: PerformState): Pair<String, String?> {
    val lib by LocalApp.current.repo.lib.collectAsStateWithLifecycle()
    val d = s.deck(i)
    val track = lib?.get(Perform.trackOn(i, s))
    val title = when (d.status) {
        "empty" -> "Empty"
        "loading" -> "Loading ${track?.name ?: ""}…"
        "error" -> "Couldn't load: ${d.error ?: "unknown error"}"
        else -> track?.name ?: d.path?.substringAfterLast('/') ?: ""
    }
    return title to track?.key
}

/** Two lines per deck: letter, playing marker, title, tempo, key, time left; then the whole track, thin. */
@Composable
private fun DeckStrip(i: Int, snap: Snapshot, wave: Waveform?, frame: State<Long>, onOpen: () -> Unit) {
    val d = snap.s.deck(i)
    val color = DeckColor[i]
    val (title, key) = deckTitle(i, snap.s)
    val ui = LocalPerform.current
    val dragging = ui.drag != null
    val over = dragging && ui.over == DropTarget.Deck(i)
    Column(Modifier.fillMaxWidth().dropTarget(DropTarget.Deck(i))
        .background(if (over) color.copy(alpha = .28f) else if (dragging) color.copy(alpha = .08f) else Color.Transparent)
        .then(if (dragging) Modifier.border(1.dp, color.copy(alpha = if (over) 1f else .5f)) else Modifier)
        .clickable(onClick = onOpen).padding(horizontal = 10.dp, vertical = 5.dp)) {
        Row(Modifier.fillMaxWidth().height(20.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("AB"[i].toString(), style = MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp), color = color)
            Spacer(Modifier.width(4.dp))
            // playing: a solid triangle in the deck colour; stopped: a hollow square
            Text(if (d.playing) "▶" else "■", style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = if (d.playing) color else C.Faint)
            Spacer(Modifier.width(6.dp))
            val shown = when {
                dragging && d.playing -> "Playing: pause it to load here"
                dragging -> "Drop to load deck ${"AB"[i]}"
                d.status == "empty" -> "Empty: drag a track here"
                else -> title
            }
            Text(shown, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp),
                color = when { dragging -> if (d.playing) CueColor else color; d.status == "error" -> CueColor; d.status == "ready" -> C.Hi; else -> C.Muted },
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            // what the deck is doing besides playing: in the headphones (PFL), synced
            if (d.pfl) Text(" CUE", style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = color)
            if (d.synced) Text(" SYNC", style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = color)
            if (d.status != "empty" && !dragging) {
                Spacer(Modifier.width(6.dp))
                val eff = d.effectiveBpm ?: d.bpm?.times(d.rate)
                Text(eff?.let { "%.1f".format(it) } ?: "—", style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp),
                    color = if (kotlin.math.abs(d.pitchPercent) >= .05) C.Tube else C.Text)
                Spacer(Modifier.width(6.dp))
                Text(Camelot.parse(key)?.toString() ?: key ?: "", Modifier.widthIn(min = 22.dp), style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp), color = color)
                Spacer(Modifier.width(6.dp))
                Remaining(i, snap, frame)
            }
        }
        Spacer(Modifier.height(4.dp))
        MiniWave(i, snap, wave, frame, Modifier.fillMaxWidth().height(14.dp))
    }
}

/** Time left, recomposed only when the second changes; amber in the last 30 s of a playing deck. */
@Composable
private fun Remaining(i: Int, snap: Snapshot, frame: State<Long>) {
    val sec by remember(snap) { derivedStateOf { floor(snap.position(i, frame.value)).toInt() } }
    val d = snap.s.deck(i)
    val left = (d.duration - sec).coerceAtLeast(0.0)
    Text(if (d.duration > 0) "-" + fmtTime(left) else "-:--", Modifier.widthIn(min = 38.dp), style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp),
        color = if (left < 30 && d.playing) CueColor else C.Muted, textAlign = androidx.compose.ui.text.style.TextAlign.End)
}

/**
 * The whole track in a thin strip: low-band outline, the played part dimmed, the playhead, the cue (amber) and hot
 * cues (green) as ticks, a loop as a band. Display only (taps go to the strip).
 */
@Composable
private fun MiniWave(i: Int, snap: Snapshot, wave: Waveform?, frame: State<Long>, modifier: Modifier) {
    val d = snap.s.deck(i)
    val cols = remember(wave) { wave?.let { overviewColumns(it, 160) } }
    Canvas(modifier) {
        val w = size.width; val h = size.height
        drawRect(C.Line, Offset(0f, h - 1f), Size(w, 1f))
        if (d.duration <= 0 || !d.ready) return@Canvas
        val pos = snap.position(i, frame.value)   // read here: only the draw phase reruns each frame
        val px = (pos / d.duration * w).toFloat()
        cols?.let { c ->
            val cw = w / c.size
            for (k in c.indices) {
                val hh = max(1f, c[k] * h)
                val x = k * cw
                val played = x + cw <= px
                drawRect((if (played) C.Muted else LowColor).copy(alpha = if (played) .35f else .9f), Offset(x, h - hh), Size(max(1f, cw - .6f), hh))
            }
        }
        d.loop?.let { l -> drawRect(C.Green.copy(alpha = .25f), Offset((l.start / d.duration * w).toFloat(), 0f), Size(((l.end - l.start) / d.duration * w).toFloat(), h)) }
        d.hotcues.forEach { hc -> if (hc != null) drawRect(C.Green, Offset((hc / d.duration * w).toFloat() - .75f, 0f), Size(1.5f, h * .5f)) }
        d.cuePoint?.let { drawRect(CueColor, Offset((it / d.duration * w).toFloat() - 1f, 0f), Size(2f, h)) }
        drawRect(Color.White, Offset(px - 1f, 0f), Size(2f, h))
    }
}

/** Peak of the low and mid bands per column, 0..1, for the whole-track strip. */
fun overviewColumns(w: Waveform, n: Int): FloatArray {
    if (w.bins == 0 || n <= 0) return FloatArray(0)
    val out = FloatArray(n)
    for (c in 0 until n) {
        val b0 = (c.toLong() * w.bins / n).toInt(); val b1 = max(b0 + 1, ((c + 1).toLong() * w.bins / n).toInt()).coerceAtMost(w.bins)
        var m = 0
        for (b in b0 until b1) m = max(m, max(w.low(b), w.mid(b)))
        out[c] = m / 255f
    }
    return out
}

/** One deck's controls: transport, sync, PFL, and a bigger whole-track view (tap to jump on the beat, drag to scrub, playing or not). */
@Composable
private fun DeckSheet(i: Int, snap: Snapshot, wave: Waveform?, frame: State<Long>, onDeck: (Int) -> Unit, onClose: () -> Unit) {
    val d = snap.s.deck(i)
    val color = DeckColor[i]
    val (title, key) = deckTitle(i, snap.s)
    Column(Modifier.fillMaxSize().background(C.Bg).statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(44.dp).padding(end = PanelPad), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onClose) { Icon(PI.Close, "Close", tint = C.Muted) }
            Text("DECK", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.width(8.dp))
            Segment(listOf("A", "B"), i) { onDeck(it) }
        }
        Hairline()
        Column(Modifier.padding(horizontal = PanelPad, vertical = 10.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = if (d.status == "error") CueColor else C.Hi, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(6.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                val eff = d.effectiveBpm ?: d.bpm?.times(d.rate)
                Text(eff?.let { "%.1f".format(it) } ?: "—", style = MaterialTheme.typography.titleLarge.copy(fontSize = 20.sp, shadow = null), color = C.Hi)
                Spacer(Modifier.width(6.dp))
                Text("BPM  ${d.bpm?.let { "%.0f".format(it) } ?: "?"} %+.1f%%".format(d.pitchPercent), style = MaterialTheme.typography.labelSmall, color = C.Muted)
                Spacer(Modifier.width(10.dp))
                Text(Camelot.parse(key)?.toString() ?: key ?: "", style = MaterialTheme.typography.labelLarge, color = color)
                if (d.keylock) Text("  KEYLOCK", style = MaterialTheme.typography.labelSmall, color = C.Muted)
                Spacer(Modifier.weight(1f))
                val sec by remember(snap) { derivedStateOf { floor(snap.position(i, frame.value)).toInt() } }
                Text("${fmtTime(sec.toDouble())} / -${fmtTime(d.duration - sec)}", style = MaterialTheme.typography.labelMedium, color = C.Text)
            }
        }
        // the whole track, taller: tap to jump there (on the beat), drag to scrub; works while playing
        // A drag that starts in the outer strip is Android's back swipe: it never moves the track. (Taps there still jump.)
        val dir = androidx.compose.ui.platform.LocalLayoutDirection.current
        val edges = WindowInsets.systemGestures
        val density = androidx.compose.ui.platform.LocalDensity.current
        val pad = with(density) { PanelPad.toPx() }
        val left = (edges.getLeft(density, dir) - pad).coerceAtLeast(0f); val right = (edges.getRight(density, dir) - pad).coerceAtLeast(0f)
        MiniWave(i, snap, wave, frame, Modifier.fillMaxWidth().height(56.dp).padding(horizontal = PanelPad).pointerInput(i) {
            detectTapGestures { seek(it.x, size.width.toFloat(), i, snapToBeat = true) }
        }.pointerInput(i, left, right) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                if (inBackZone(down.position.x, size.width.toFloat(), left, right)) return@awaitEachGesture
                val scrub = { ch: androidx.compose.ui.input.pointer.PointerInputChange -> ch.consume(); seek(ch.position.x, size.width.toFloat(), i, snapToBeat = false) }
                val start = awaitHorizontalTouchSlopOrCancellation(down.id) { ch, _ -> ch.consume() } ?: return@awaitEachGesture
                scrub(start)
                horizontalDrag(start.id) { scrub(it) }
            }
        })
        Text(if (d.ready) "Tap the waveform to jump there (on the beat), drag to scrub." else "Load a track: drag one onto this deck, or tap ${"AB"[i]} on a track.",
            Modifier.padding(horizontal = PanelPad, vertical = 4.dp), style = MaterialTheme.typography.labelSmall, color = C.Faint)
        Spacer(Modifier.height(8.dp))
        Hairline()
        Row(Modifier.fillMaxWidth().padding(PanelPad), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val atCue = d.ready && d.cuePoint != null && kotlin.math.abs(d.position - d.cuePoint) < .05
            DeckButton("CUE", Modifier.weight(1f), lit = atCue && !d.playing, color = CueColor, enabled = d.ready,
                onDown = { Perform.command(Cmd.of("cue", i, "down" to true)) }, onUp = { Perform.command(Cmd.of("cue", i, "down" to false)) })
            DeckButton(if (d.playing) "PAUSE" else "PLAY", Modifier.weight(1.3f), lit = d.playing, color = C.Green, enabled = d.ready,
                onDown = { Perform.command(Cmd.of("toggle_play", i)) })
            DeckButton("SYNC", Modifier.weight(1f), lit = d.synced, color = color, enabled = d.ready && d.bpm != null && snap.s.deck(1 - i).bpm != null,
                onDown = { Perform.command(Cmd.of("sync", i)) })
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = PanelPad), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            // the headphone cue (PFL): this deck in the cue bus
            DeckButton("CUE IN PHONES", Modifier.weight(1.6f), lit = d.pfl, color = color, onDown = { Perform.command(Cmd.of("pfl", i, "on" to !d.pfl)) })
            DeckButton("KEYLOCK", Modifier.weight(1f), lit = d.keylock, color = color, enabled = d.ready, onDown = { Perform.command(Cmd.of("keylock", i, "on" to !d.keylock)) })
            DeckButton("EJECT", Modifier.weight(1f), lit = false, color = color, enabled = d.ready && !d.playing, onDown = { Perform.command(Cmd.of("eject", i)) })
        }
        Spacer(Modifier.height(12.dp))
        Text("CUE: tap while stopped to set the start point; hold to listen from it. PLAY starts from where it is. " +
            "SYNC matches this deck's tempo to the other. CUE IN PHONES puts this deck in your headphones (Mixer: Blend or Split). " +
            "The controller's buttons do the same.", Modifier.padding(horizontal = PanelPad), style = MaterialTheme.typography.bodySmall)
    }
}

/** Jump deck [i] to the point under [x] (beat-quantised when [snapToBeat] and the deck has a grid), playing or not. */
private fun seek(x: Float, width: Float, i: Int, snapToBeat: Boolean) {
    val dd = Perform.snap.value.s.deck(i)
    if (!dd.ready || width <= 0) return
    val t = (x / width * dd.duration).coerceIn(0.0, dd.duration)
    Perform.command(Cmd.of("seek", i, "seconds" to if (snapToBeat) quantize(t, dd.bpm, dd.beatOffset).coerceAtMost(dd.duration) else t))
}

@Composable
private fun DeckButton(text: String, modifier: Modifier, lit: Boolean, color: Color, enabled: Boolean = true, onDown: () -> Unit, onUp: (() -> Unit)? = null) {
    val down by rememberUpdatedState(onDown)
    val up by rememberUpdatedState(onUp)
    Box(modifier.height(44.dp).background(if (lit) color.copy(alpha = .22f) else Color.Transparent)
        .border(1.dp, if (lit) color else if (enabled) C.Line else C.Line.copy(alpha = .4f))
        .pointerInput(enabled) {
            if (enabled) detectTapGestures(onPress = { down(); tryAwaitRelease(); up?.invoke() })
        }, contentAlignment = Alignment.Center) {
        Text(text, style = MaterialTheme.typography.labelMedium.copy(fontSize = 11.sp, letterSpacing = 1.sp), color = if (!enabled) C.Faint else if (lit) C.Hi else C.Tube, maxLines = 1)
    }
}

/** Crossfader, deck volumes, master and cue levels, headphone mode: the top of the mixer sheet. */
@Composable
fun Mixer(s: PerformState) {
    Column(Modifier.fillMaxWidth().padding(horizontal = PanelPad, vertical = 4.dp)) {
        Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            VolBar(s.deck(0).volume, DeckColor[0])
            Spacer(Modifier.width(6.dp))
            Text("A", style = MaterialTheme.typography.labelSmall, color = DeckColor[0])
            Crossfader(s.crossfader, Modifier.weight(1f).padding(horizontal = 6.dp))
            Text("B", style = MaterialTheme.typography.labelSmall, color = DeckColor[1])
            Spacer(Modifier.width(6.dp))
            VolBar(s.deck(1).volume, DeckColor[1])
        }
        Meter("MST", s.levels.master)
        Spacer(Modifier.height(3.dp))
        Meter("CUE", s.levels.cue)
        Spacer(Modifier.height(8.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("PHONES", style = MaterialTheme.typography.labelMedium, color = C.Muted)
            Spacer(Modifier.width(10.dp))
            Segment(listOf("BLEND", "SPLIT"), if (s.headphoneMode == "split") 1 else 0) { Perform.command(Cmd.of("headphone_mode", null, "mode" to if (it == 1) "split" else "blend")) }
        }
        Text(if (s.headphoneMode == "split") "Left ear: cue · right ear: master" else "Cue ${(100 * (1 - s.cueMix)).toInt()}% · master ${(100 * s.cueMix).toInt()}% (the controller's cue-mix knob)",
            Modifier.padding(top = 4.dp), style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, letterSpacing = .4.sp), color = C.Muted)
    }
}

@Composable
private fun VolBar(v: Double, color: Color) {
    Box(Modifier.width(3.dp).fillMaxHeight().padding(vertical = 8.dp).background(C.Line), contentAlignment = Alignment.BottomCenter) {
        Box(Modifier.fillMaxWidth().fillMaxHeight(v.toFloat().coerceIn(0f, 1f)).background(color))
    }
}

@Composable
private fun Crossfader(v: Double, modifier: Modifier) {
    Canvas(modifier.fillMaxHeight().pointerInput(Unit) {
        detectHorizontalDragGestures { ch, _ -> ch.consume(); Perform.command(Cmd.of("crossfader", null, "value" to (ch.position.x / size.width).coerceIn(0f, 1f).toDouble())) }
    }.pointerInput(Unit) { detectTapGestures { o -> Perform.command(Cmd.of("crossfader", null, "value" to (o.x / size.width).coerceIn(0f, 1f).toDouble())) } }) {
        val w = size.width; val h = size.height
        drawRect(C.Faint, Offset(0f, h / 2 - .5f), Size(w, 1.5f))
        drawRect(C.Faint, Offset(w / 2 - .5f, h / 2 - 8f), Size(1.5f, 16f))
        val x = (v * w).toFloat().coerceIn(3f, w - 3f)
        drawRect(C.Tube, Offset(x - 3f, h / 2 - 14f), Size(6f, 28f))
    }
}

@Composable
private fun Meter(label: String, lr: List<Double>) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.width(30.dp), style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = C.Muted)
        Canvas(Modifier.weight(1f).height(9.dp)) {
            val w = size.width; val bh = size.height / 2 - 1f
            for (ch in 0..1) {
                val v = (lr.getOrNull(ch) ?: 0.0).toFloat().coerceIn(0f, 1f)
                val y = ch * (bh + 2f)
                drawRect(C.Line, Offset(0f, y), Size(w, bh))
                drawRect(if (v > .95f) CueColor else if (v > .7f) C.Tube else LowColor, Offset(0f, y), Size(v * w, bh))
            }
        }
    }
}

@Composable
fun Segment(options: List<String>, selected: Int, onSelect: (Int) -> Unit) {
    Row(Modifier.height(40.dp).border(1.dp, C.Line)) {
        options.forEachIndexed { k, o ->
            val on = k == selected
            Box(Modifier.fillMaxHeight().background(if (on) C.Sign.copy(alpha = .30f) else Color.Transparent).clickable { onSelect(k) }.padding(horizontal = 11.dp),
                contentAlignment = Alignment.Center) {
                Text(o, style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, fontWeight = FontWeight.SemiBold), color = if (on) C.Hi else C.Muted)
            }
        }
    }
}

/** Space between the edge and Perform's content. */
internal val PanelPad: Dp = 10.dp

/** The one divider Perform uses: a 1 px rule in a low-contrast Ice Wire blue. */
@Composable
fun Hairline(modifier: Modifier = Modifier) {
    val px = with(androidx.compose.ui.platform.LocalDensity.current) { 1f.toDp() }
    Box(modifier.fillMaxWidth().height(px).background(C.Line))
}

/** Flat text button: a thin outline, at least 40 dp tall. */
@Composable
fun FlatButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, accent: Boolean = false) {
    Box(modifier.heightIn(min = 40.dp).border(1.dp, if (accent) C.Sign else C.Line).background(if (accent) C.Sign.copy(alpha = .18f) else Color.Transparent)
        .clickable(onClick = onClick).padding(horizontal = 14.dp), contentAlignment = Alignment.Center) {
        Text(text.uppercase(), style = MaterialTheme.typography.labelMedium.copy(letterSpacing = 1.2.sp), color = if (accent) C.Hi else C.Tube)
    }
}

/** The dragged track, just above the finger (so what it's over stays visible). */
@Composable
private fun DragGhost(d: Drag, origin: Offset) {
    val lib by LocalApp.current.repo.lib.collectAsStateWithLifecycle()
    val t = lib?.get(d.track) ?: return
    val p = d.at - origin
    Box(Modifier.zIndex(10f).offset { IntOffset((p.x - 60.dp.toPx()).coerceAtLeast(0f).toInt(), (p.y - 56.dp.toPx()).toInt()) }
        .widthIn(max = 220.dp).background(C.Raised2).border(1.dp, C.Tube).padding(horizontal = 10.dp, vertical = 6.dp)) {
        Text(t.name, style = MaterialTheme.typography.labelMedium, color = C.Hi, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** While dragging: the playlists to drop on (most recently changed first), and "New playlist". */
@Composable
private fun DragTray(modifier: Modifier) {
    val ui = LocalPerform.current
    val playlists by LocalApp.current.repo.playlists.collectAsStateWithLifecycle()
    val shown = ui.ordered(playlists).take(7)
    Column(modifier.fillMaxWidth().background(C.Bg).navigationBarsPadding()) {
        Hairline()
        Text("DROP ON A DECK ABOVE, OR ADD TO A PLAYLIST", Modifier.padding(horizontal = PanelPad, vertical = 6.dp), style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp), color = C.Muted)
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow(Modifier.padding(horizontal = PanelPad).padding(bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (p in shown) TrayChip(p.name, DropTarget.Playlist(p.id, tray = true))
            TrayChip("＋ New playlist", DropTarget.NewPlaylist)
        }
    }
}

@Composable
private fun TrayChip(label: String, t: DropTarget) {
    val ui = LocalPerform.current
    val over = ui.over == t
    Box(Modifier.height(40.dp).widthIn(max = 150.dp).dropTarget(t).border(1.dp, if (over) C.Green else C.Line)
        .background(if (over) C.Green.copy(alpha = .22f) else Color.Transparent).padding(horizontal = 10.dp), contentAlignment = Alignment.Center) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = if (over) C.Hi else C.Tube, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
