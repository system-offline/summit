package com.willlauer.summit.perform

/**
 * Splits a MIDI byte stream (what Android's BLE MIDI port hands over: a packet's worth, possibly using running status)
 * into complete messages, each with its status byte, so the engine and the "why" log always see whole messages.
 * Real-time bytes (0xF8–0xFF) come out on their own; SysEx comes out whole (F0 … F7).
 */
class MidiFramer(private val out: (ByteArray) -> Unit) {
    private var status = 0
    private val buf = ByteArray(3)
    private var n = 0
    private var need = 0
    private var sysex: java.io.ByteArrayOutputStream? = null

    private fun dataLen(st: Int) = when (st and 0xF0) {
        0xC0, 0xD0 -> 1
        0x80, 0x90, 0xA0, 0xB0, 0xE0 -> 2
        else -> when (st) { 0xF1, 0xF3 -> 1; 0xF2 -> 2; else -> 0 }
    }

    fun feed(b: ByteArray, off: Int = 0, count: Int = b.size) {
        for (k in off until off + count) {
            val v = b[k].toInt() and 0xFF
            if (v >= 0xF8) { out(byteArrayOf(v.toByte())); continue }   // real-time: anywhere, no effect on running status
            sysex?.let { s ->
                if (v == 0xF7) { s.write(v); out(s.toByteArray()); sysex = null; continue }
                if (v < 0x80) { s.write(v); continue }
                sysex = null   // an unterminated SysEx: drop it, handle this status byte below
            }
            if (v == 0xF0) { sysex = java.io.ByteArrayOutputStream().apply { write(v) }; status = 0; continue }
            if (v >= 0x80) {
                val len = dataLen(v)
                if (len == 0) { out(byteArrayOf(v.toByte())); if (v >= 0xF0) status = 0; continue }
                status = if (v < 0xF0) v else 0
                buf[0] = v.toByte(); n = 1; need = len
                continue
            }
            // data byte
            if (n == 0) {
                if (status == 0) continue   // stray data with no status: ignore
                buf[0] = status.toByte(); n = 1; need = dataLen(status)
            }
            buf[n++] = v.toByte()
            if (n == need + 1) { out(buf.copyOf(n)); n = 0 }
        }
    }
}
