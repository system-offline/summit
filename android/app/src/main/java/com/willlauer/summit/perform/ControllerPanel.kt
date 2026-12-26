package com.willlauer.summit.perform

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.willlauer.summit.ui.C
import com.willlauer.summit.ui.IconButton
import com.willlauer.summit.ui.PI
import com.willlauer.summit.ui.PxSmall

/**
 * The mixer (crossfader, levels, headphone mode), then the controller and engine, and why things happen: connection state and actions, the BLE MIDI devices in range,
 * the last messages from the controller with the command each became (the engine's own account, state.midi.recent),
 * the raw bytes in and out, and how to pair.
 */
@Composable
fun MixerSheet(s: PerformState, onClose: () -> Unit) {
    val link = Perform.midi
    val app = com.willlauer.summit.ui.LocalApp.current
    val status by link.status.collectAsStateWithLifecycle()
    val found by link.found.collectAsStateWithLifecycle()
    val raw by link.raw.collectAsStateWithLifecycle()
    val log by link.log.collectAsStateWithLifecycle()
    val note by Perform.engineNote.collectAsStateWithLifecycle()
    val pollMs by Perform.pollMs.collectAsStateWithLifecycle()
    val err by Perform.lastError.collectAsStateWithLifecycle()
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { link.start() }
    val mono = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace, fontSize = 10.sp, letterSpacing = 0.sp)

    Column(Modifier.fillMaxSize().background(C.Bg).statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onClose) { Icon(PI.Close, "Close", tint = C.Muted) }
            Text("MIXER", style = MaterialTheme.typography.titleMedium)
        }
        Hairline()
        Mixer(s)
        Hairline()
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = PanelPad)) {
            Section("Controller")
            // connection
            val (line, color) = when (val st = status) {
                is MidiLink.Status.Connected -> "Connected: ${st.name}" to C.Green
                is MidiLink.Status.Connecting -> "Connecting to ${st.name}…" to C.Tube
                is MidiLink.Status.Scanning -> (if (st.reconnecting) "Looking for ${link.rememberedName ?: "the controller"}…" else "Scanning for BLE MIDI…") to C.Tube
                MidiLink.Status.NeedsPermission -> "Needs permission to use Bluetooth" to Color(0xFFFFB14D)
                MidiLink.Status.BluetoothOff -> "Bluetooth is off" to Color(0xFFFFB14D)
                MidiLink.Status.NoBle -> "This device has no Bluetooth LE" to Color(0xFFFFB14D)
                is MidiLink.Status.Failed -> st.message to Color(0xFFFFB14D)
                MidiLink.Status.Idle -> (link.rememberedName?.let { "Not connected (remembers $it)" } ?: "Not connected") to C.Muted
            }
            Text(line, style = MaterialTheme.typography.bodyMedium, color = color)
            if (s.midi.port != null) Text("Engine sees: ${s.midi.port}${if (s.midi.connected) "" else " (not connected)"}", style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                when (status) {
                    MidiLink.Status.NeedsPermission -> FlatButton("Allow Bluetooth", { ask.launch(arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)) }, accent = true)
                    is MidiLink.Status.Connected -> FlatButton("Disconnect", { link.stop() })
                    else -> FlatButton("Scan", { link.scan() }, accent = true)
                }
                if (link.rememberedAddress != null) FlatButton("Forget", { link.forget() })
            }
            if (found.isNotEmpty()) {
                Section("In range")
                found.forEach { f ->
                    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable { link.connect(f.address) }, verticalAlignment = Alignment.CenterVertically) {
                        Text(f.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = if (f.djControl) C.Hi else C.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text("${f.rssi} dBm", style = mono, color = C.Muted)
                    }
                }
            }

            // why: controller message → engine command
            Section("Why: controller → command")
            val events = s.midi.events
            if (events.isEmpty()) Text(if (raw.none { !it.out }) "Nothing from the controller yet. Move a knob." else "The engine doesn't report what it did with messages (state.midi.recent is empty); raw bytes below.",
                style = MaterialTheme.typography.bodySmall)
            events.takeLast(12).asReversed().forEach { e ->
                Row(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
                    Text(e.bytes, Modifier.width(76.dp), style = mono, color = C.Tube)
                    val what = describe(e.command)
                    val none = e.command == "unmapped" || e.command.startsWith("(")
                    Text(if (e.note != null) (if (none) e.note else "$what · ${e.note}") else what, Modifier.weight(1f), style = mono,
                        color = if (none) C.Faint else C.Text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }

            Section("Raw MIDI")
            if (raw.isEmpty()) Text("No bytes yet.", style = MaterialTheme.typography.bodySmall)
            raw.takeLast(10).asReversed().forEach { r -> Text("${if (r.out) "→ out" else "← in "}  ${r.bytes}", style = mono, color = if (r.out) C.Muted else C.Text) }

            if (log.isNotEmpty()) {
                Section("Connection log")
                log.asReversed().forEach { Text(it, style = mono, color = C.Muted) }
            }

            Section("Engine")
            Text(if (note == null) "Rust engine (libperform_jni) · ${s.sampleRate} Hz" else "Stand-in engine: no audio. $note",
                style = MaterialTheme.typography.bodySmall, color = if (note == null) C.Text else Color(0xFFFFB14D))
            val o = s.output
            if (note == null) Text("Output: ${o.device ?: "?"}${o.bufferFrames?.let { " · $it-frame buffer" } ?: ""} · audio load ${(o.load * 100).toInt()}% (worst ${(o.loadMax * 100).toInt()}%)",
                style = MaterialTheme.typography.bodySmall, color = if (o.loadMax > .8) Color(0xFFFFB14D) else C.Muted)
            o.error?.let { Text("Output error: $it", style = MaterialTheme.typography.bodySmall, color = Color(0xFFFFB14D)) }
            Text("State read in $pollMs ms · seq ${s.seq} · headphones ${s.headphoneMode}${if (s.midi.shift) " · SHIFT" else ""}", style = MaterialTheme.typography.bodySmall)
            err?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = Color(0xFFFFB14D)) }
            Spacer(Modifier.height(8.dp))
            FlatButton("End session", { onClose(); Perform.end(); app.nav.popBackStack() })
            Text("Stops both decks, turns the controller's lights off and gives audio back to Summit.", Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall)

            Section("Pairing the DJControl MIX")
            Text("1. Switch the controller on; its Bluetooth light blinks.\n" +
                "2. If it's connected to a phone or another app (djay, the Hercules app), disconnect it there: it talks to one host at a time.\n" +
                "3. Tap Scan. Summit connects to the first DJControl it finds and remembers it; from then on it reconnects by itself when Perform is open.\n" +
                "4. Don't pair it in Android's Bluetooth settings: BLE MIDI is opened by the app.\n" +
                "Headphones go in the player's own jack. Shift + the headphone button switches Blend / Split.",
                style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(16.dp))
        }
    }
}

@Composable
private fun Section(t: String) {
    Text(t.uppercase(), Modifier.padding(top = 16.dp, bottom = 4.dp), style = MaterialTheme.typography.labelMedium, color = C.Tube)
    Hairline()
    Spacer(Modifier.height(4.dp))
}

/** {"type":"volume","deck":0,"value":0.5} → "volume A 0.50". */
fun describe(cmd: String): String {
    if (!cmd.startsWith("{")) return cmd
    val o = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(cmd) as kotlinx.serialization.json.JsonObject }.getOrNull() ?: return cmd
    val type = (o["type"] as? kotlinx.serialization.json.JsonPrimitive)?.content ?: return cmd
    val parts = mutableListOf(type)
    (o["deck"] as? kotlinx.serialization.json.JsonPrimitive)?.content?.toIntOrNull()?.let { parts += "AB".getOrNull(it)?.toString() ?: "$it" }
    for ((k, v) in o) if (k != "type" && k != "deck") {
        val p = v as? kotlinx.serialization.json.JsonPrimitive
        val d = p?.content?.toDoubleOrNull()
        parts += if (p != null && !p.isString && d != null && p.content.contains('.')) "$k %.2f".format(d) else "$k ${p?.content ?: v}"
    }
    return parts.joinToString(" ")
}
