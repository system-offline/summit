package com.willlauer.summit.perform

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.media.midi.MidiDevice
import android.media.midi.MidiDeviceInfo
import android.media.midi.MidiInputPort
import android.media.midi.MidiManager
import android.media.midi.MidiOutputPort
import android.media.midi.MidiReceiver
import android.os.Handler
import android.os.Looper
import android.os.ParcelUuid
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import java.util.UUID

/**
 * The Hercules DJControl MIX over Bluetooth LE MIDI: scan for the BLE MIDI service, open the controller through
 * Android's MidiManager, hand every message to the engine untouched (the engine owns the mapping), and send bytes
 * back (LEDs, the "report all positions" request). Remembers the controller and reconnects when it comes back.
 * No OS-level pairing: BLE MIDI devices are opened by the app directly.
 */
class MidiLink(private val ctx: Context, private val onConnected: (Boolean) -> Unit, private val toEngine: (ByteArray) -> Unit) {
    sealed interface Status {
        data object Idle : Status
        data object NeedsPermission : Status
        data object BluetoothOff : Status
        data object NoBle : Status
        data class Scanning(val reconnecting: Boolean) : Status
        data class Connecting(val name: String) : Status
        data class Connected(val name: String, val address: String) : Status
        data class Failed(val message: String) : Status
    }

    data class Found(val name: String, val address: String, val rssi: Int, val djControl: Boolean)
    data class Raw(val atMs: Long, val bytes: String, val out: Boolean = false)

    val status = MutableStateFlow<Status>(Status.Idle)
    val found = MutableStateFlow<List<Found>>(emptyList())
    /** Bytes in and out, newest last: proves messages arrive even when the engine doesn't map them. */
    val raw = MutableStateFlow<List<Raw>>(emptyList())
    val log = MutableStateFlow<List<String>>(emptyList())   // connection events, newest last

    private val prefs = ctx.getSharedPreferences("perform", Context.MODE_PRIVATE)
    val rememberedName: String? get() = prefs.getString("midiName", null)
    val rememberedAddress: String? get() = prefs.getString("midiAddress", null)

    private val main = Handler(Looper.getMainLooper())
    private val midi = ctx.getSystemService(Context.MIDI_SERVICE) as MidiManager?
    private val bt = (ctx.getSystemService(Context.BLUETOOTH_SERVICE) as BluetoothManager?)?.adapter
    private var device: MidiDevice? = null
    private var output: MidiOutputPort? = null
    private var input: MidiInputPort? = null
    private var scanning = false
    private var attempt = 0      // the connection being made: an answer to an older one is ignored
    private var wanted = false   // keep the controller connected (reconnect when it drops)

    private val framer = MidiFramer { msg ->
        toEngine(msg)
        note(Raw(SystemClock.elapsedRealtime(), hex(msg)))
    }

    private val receiver = object : MidiReceiver() {
        override fun onSend(msg: ByteArray, offset: Int, count: Int, timestamp: Long) {
            synchronized(framer) { framer.feed(msg, offset, count) }
        }
    }

    @Synchronized private fun note(r: Raw) {
        val l = raw.value   // the last 24, for the controller panel
        raw.value = (if (l.size >= 24) l.drop(l.size - 23) else l) + r
    }

    private fun event(s: String) {
        val t = java.text.SimpleDateFormat("HH:mm:ss", java.util.Locale.US).format(java.util.Date())
        log.value = (log.value + "$t  $s").takeLast(20)
    }

    fun hasPermission() = listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
        .all { ctx.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    private fun ready(): Boolean {
        when {
            midi == null || !ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_MIDI) -> { status.value = Status.Failed("This device has no MIDI support"); return false }
            bt == null || !ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE) -> { status.value = Status.NoBle; return false }
            !hasPermission() -> { status.value = Status.NeedsPermission; return false }
            !bt.isEnabled -> { status.value = Status.BluetoothOff; return false }
        }
        return true
    }

    /** Connect to the remembered controller, else the first DJControl the scan finds. Called when Perform starts. */
    fun start() {
        wanted = true
        if (device != null) return
        if (!ready()) return
        scan(reconnecting = rememberedAddress != null)
    }

    // ---- scanning ----
    private val scanCb = object : ScanCallback() {
        override fun onScanResult(callbackType: Int, r: ScanResult) = seen(r)
        override fun onBatchScanResults(results: MutableList<ScanResult>) = results.forEach { seen(it) }
        override fun onScanFailed(errorCode: Int) { scanning = false; status.value = Status.Failed("Bluetooth scan failed (code $errorCode)"); event("scan failed $errorCode"); if (rememberedAddress != null) retryLater() }
    }

    @SuppressLint("MissingPermission")
    private fun seen(r: ScanResult) {
        val name = r.scanRecord?.deviceName ?: runCatching { r.device.name }.getOrNull() ?: "(no name)"
        val f = Found(name, r.device.address, r.rssi, name.contains("DJControl", ignoreCase = true))
        found.value = (found.value.filter { it.address != f.address } + f).sortedWith(compareBy({ !it.djControl }, { -it.rssi }))
        val remembered = rememberedAddress
        val pick = if (remembered != null) f.address == remembered else f.djControl
        if (pick && device == null && status.value is Status.Scanning) connect(r.device, name)
    }

    @SuppressLint("MissingPermission")
    fun scan(reconnecting: Boolean = false) {
        wanted = true
        if (!ready()) return
        attempt++
        val sc = bt!!.bluetoothLeScanner ?: run { status.value = Status.BluetoothOff; return }
        stopScan()
        if (!reconnecting) found.value = emptyList()
        val filter = ScanFilter.Builder().setServiceUuid(ParcelUuid(MIDI_SERVICE)).build()
        val settings = ScanSettings.Builder().setScanMode(if (reconnecting) ScanSettings.SCAN_MODE_BALANCED else ScanSettings.SCAN_MODE_LOW_LATENCY).build()
        runCatching { sc.startScan(listOf(filter), settings, scanCb) }.onFailure { status.value = Status.Failed("Can't scan: ${it.message}"); return }
        scanning = true
        status.value = Status.Scanning(reconnecting)
        event(if (reconnecting) "looking for ${rememberedName ?: "the controller"}" else "scanning for BLE MIDI")
        // A first scan stops after 20 s (battery); reconnecting keeps looking, in gentler bursts.
        main.removeCallbacks(scanTimeout)
        main.postDelayed(scanTimeout, if (reconnecting) 30_000 else 20_000)
    }

    private val scanTimeout = Runnable {
        if (device != null || !scanning) return@Runnable
        stopScan()
        if (wanted && rememberedAddress != null) { event("not found, retrying in 10 s"); status.value = Status.Scanning(true); main.postDelayed({ if (wanted && device == null) scan(true) }, 10_000) }
        else { status.value = Status.Idle; event(if (found.value.any { it.djControl }) "scan done" else "no DJControl found") }
    }

    @SuppressLint("MissingPermission")
    private fun stopScan() {
        if (!scanning) return
        scanning = false
        runCatching { bt?.bluetoothLeScanner?.stopScan(scanCb) }
    }

    // ---- connection ----
    /** Connect to a device the scan found (the controller panel's list). */
    fun connect(address: String) {
        wanted = true
        if (!ready()) return
        val f = found.value.firstOrNull { it.address == address }
        connect(bt!!.getRemoteDevice(address), f?.name ?: address)
    }

    private fun connect(d: BluetoothDevice, name: String) {
        stopScan()
        main.removeCallbacks(scanTimeout)
        close(sendOff = false)
        status.value = Status.Connecting(name)
        event("connecting to $name")
        // Android doesn't always answer: give up after a while and look again. An answer that comes later is closed unused.
        val mine = ++attempt
        val giveUp = Runnable { if (attempt == mine && device == null) { attempt++; status.value = Status.Failed("$name didn't answer"); event("no answer, looking again in 5 s"); retryLater() } }
        main.postDelayed(giveUp, CONNECT_TIMEOUT_MS)
        midi!!.openBluetoothDevice(d, { md ->
            main.removeCallbacks(giveUp)
            if (attempt != mine) { runCatching { md?.close() }; return@openBluetoothDevice }
            if (md == null) { status.value = Status.Failed("Couldn't open $name"); event("open failed"); retryLater(); return@openBluetoothDevice }
            val out = md.openOutputPort(0)   // the controller's output = what we receive
            val inp = md.openInputPort(0)
            if (out == null) { runCatching { md.close() }; status.value = Status.Failed("$name has no MIDI output"); return@openBluetoothDevice }
            device = md; output = out; input = inp
            out.connect(receiver)
            prefs.edit().putString("midiAddress", d.address).putString("midiName", name).apply()
            status.value = Status.Connected(name, d.address)
            event("connected to $name")
            onConnected(true)   // the engine queues B0 7F 7F (report every knob and fader) and a full LED refresh
        }, main)
    }

    private fun retryLater() { if (wanted) main.postDelayed({ if (wanted && device == null) scan(true) }, 5_000) }

    /** The device went away (out of range, switched off): look for it again. */
    private val deviceCb = object : MidiManager.DeviceCallback() {
        override fun onDeviceRemoved(info: MidiDeviceInfo) {
            val d = device ?: return
            if (info.id != d.info.id) return
            event("controller disconnected")
            close(sendOff = false)
            status.value = Status.Idle
            if (wanted) scan(reconnecting = true)
        }
    }
    /** Bluetooth went off and on again (by hand, or Android restarting it): the scan and the controller are gone, start over. */
    private val radio = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            when (i.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR)) {
                BluetoothAdapter.STATE_TURNING_OFF, BluetoothAdapter.STATE_OFF -> {
                    scanning = false; attempt++
                    main.removeCallbacks(scanTimeout)
                    if (device != null) { event("Bluetooth went off"); close(sendOff = false) }
                    if (wanted) status.value = Status.BluetoothOff
                }
                BluetoothAdapter.STATE_ON -> if (wanted && device == null) { event("Bluetooth is on"); scan(reconnecting = rememberedAddress != null) }
            }
        }
    }
    init {
        register()
        ctx.registerReceiver(radio, IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED))  // the app's lifetime, like deviceCb
    }
    @Suppress("DEPRECATION")  // the Executor form is API 33; the JM21 is 31+
    private fun register() { runCatching { midi?.registerDeviceCallback(deviceCb, main) } }

    /** Bytes as if the controller sent them (debug builds: adb, see [Perform]). */
    fun inject(bytes: ByteArray) = synchronized(framer) { framer.feed(bytes) }

    /** Send bytes to the controller (LEDs). */
    fun send(bytes: ByteArray) {
        val p = input ?: return
        runCatching { p.send(bytes, 0, bytes.size) }
        note(Raw(SystemClock.elapsedRealtime(), hex(bytes), out = true))
    }

    val connected get() = input != null

    private fun close(sendOff: Boolean) {
        if (device != null) onConnected(false)
        if (sendOff) send(byteArrayOf(0xB0.toByte(), 0x7F, 0x00))   // LEDs off
        runCatching { output?.disconnect(receiver) }
        runCatching { output?.close() }
        runCatching { input?.close() }
        runCatching { device?.close() }
        output = null; input = null; device = null
    }

    /** Stop: LEDs off, disconnect, stop looking. */
    fun stop() {
        wanted = false
        attempt++
        main.removeCallbacksAndMessages(null)
        stopScan()
        close(sendOff = true)
        status.value = Status.Idle
        event("disconnected")
    }

    /** Forget the remembered controller (the next scan picks the first DJControl again). */
    fun forget() {
        stop()
        prefs.edit().remove("midiAddress").remove("midiName").apply()
        event("forgot the controller")
    }

    companion object {
        private const val CONNECT_TIMEOUT_MS = 15_000L
        /** Bluetooth LE MIDI service (MIDI Manufacturers Association). */
        val MIDI_SERVICE: UUID = UUID.fromString("03B80E5A-EDE8-4B33-A751-6CE34EC4C700")
    }
}
