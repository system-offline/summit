package com.willlauer.summit.perform

import org.junit.Assert.*
import org.junit.Test

class MidiFramerTest {
    private fun frame(vararg chunks: IntArray): List<String> {
        val out = mutableListOf<String>()
        val f = MidiFramer { out += hex(it) }
        for (c in chunks) f.feed(ByteArray(c.size) { c[it].toByte() })
        return out
    }

    @Test fun wholeMessages() = assertEquals(listOf("91 07 7F", "B0 00 40"), frame(intArrayOf(0x91, 0x07, 0x7F, 0xB0, 0x00, 0x40)))

    @Test fun runningStatus() = assertEquals(listOf("B1 0A 01", "B1 0A 01", "B1 0A 7F"), frame(intArrayOf(0xB1, 0x0A, 0x01, 0x0A, 0x01, 0x0A, 0x7F)))

    @Test fun splitAcrossPackets() = assertEquals(listOf("B1 08 40", "B1 28 10"), frame(intArrayOf(0xB1, 0x08), intArrayOf(0x40, 0x28), intArrayOf(0x10)))

    @Test fun realTimeInTheMiddle() = assertEquals(listOf("F8", "90 03 7F"), frame(intArrayOf(0x90, 0x03, 0xF8, 0x7F)))

    @Test fun sysexAndProgramChange() = assertEquals(listOf("F0 7E 01 F7", "C0 05", "C0 06"), frame(intArrayOf(0xF0, 0x7E, 0x01, 0xF7, 0xC0, 0x05, 0x06)))

    @Test fun strayDataIgnored() = assertEquals(listOf("92 06 00"), frame(intArrayOf(0x10, 0x20, 0x92, 0x06, 0x00)))
}
