package com.willlauer.summit.perform

import org.junit.Assert.*
import org.junit.Test

class PerformStateTest {
    private val sample = """
    {"sample_rate":48000,"decks":[
      {"path":"/storage/X/Music/a.m4a","status":"ready","error":null,"duration":312.5,"position":61.25,"playing":true,
       "bpm":124.0,"rate":1.02,"effective_bpm":126.48,"keylock":true,"pitch_range":8,"volume":0.9,
       "eq":{"low":0.5,"mid":0.4,"high":0.6},"filter":0.5,"pfl":true,"cue_point":32.0,
       "hotcues":[1.5,null,null,null,null,null,null,null],"loop":{"start":64.0,"end":72.0},"beat_offset":0.12,"future":"ignored"},
      {"path":null,"status":"empty","duration":0,"position":0,"playing":false,"bpm":null,"rate":1.0,"effective_bpm":null,
       "hotcues":[null,null,null,null,null,null,null,null],"loop":null}],
     "crossfader":0.25,"master_volume":0.8,"headphone_volume":0.7,"cue_mix":0.3,"headphone_mode":"split",
     "levels":{"master":[0.5,0.4],"cue":[0.1,0.2]},
     "midi":{"connected":true,"port":"DJControl Mix","recent":[{"bytes":[177,10,1],"command":{"type":"jog","deck":0,"delta":1,"mode":"scratch"}},
       {"bytes":"B0 00 40","command":"crossfader 0.5"}, 7]},
     "seq":42,"time":1234.5}
    """.trimIndent()

    @Test fun parsesState() {
        val s = parseState(sample)
        assertEquals(48000, s.sampleRate)
        val a = s.deck(0)
        assertEquals("ready", a.status); assertTrue(a.playing); assertTrue(a.ready)
        assertEquals(126.48, a.effectiveBpm!!, 1e-9)
        assertEquals(2.0, a.pitchPercent, 1e-9)
        assertEquals(.4, a.eq.mid, 1e-9)
        assertEquals(8, a.hotcues.size); assertEquals(1.5, a.hotcues[0]!!, 1e-9); assertNull(a.hotcues[1])
        assertEquals(72.0, a.loop!!.end, 1e-9)
        val b = s.deck(1)
        assertEquals("empty", b.status); assertNull(b.path); assertNull(b.bpm); assertNull(b.loop)
        assertEquals("split", s.headphoneMode)
        assertEquals(listOf(.5, .4), s.levels.master)
        assertEquals(42L, s.seq); assertEquals(1234.5, s.time, 1e-9)
        val ev = s.midi.events
        assertEquals("B1 0A 01", ev[0].bytes)
        assertTrue(ev[0].command.contains("\"jog\""))
        assertEquals("B0 00 40", ev[1].bytes); assertEquals("crossfader 0.5", ev[1].command)
        assertEquals("7", ev[2].command)
    }

    @Test fun emptyAndPartialState() {
        val s = parseState("{}")
        assertEquals(2, s.decks.size)
        assertEquals("empty", s.deck(0).status)
        assertEquals("blend", s.headphoneMode)
        assertEquals("empty", parseState("""{"decks":[]}""").deck(1).status)
    }

    @Test fun fakeEngineStateParses() {
        val e = FakeEngine { 200.0 }
        e.load(0, "x", 128.0)
        e.command(Cmd.of("play", 0))
        e.command(Cmd.of("headphone_mode", null, "mode" to "split"))
        e.midi(byteArrayOf(0xB0.toByte(), 0x00, 0x7F))   // crossfader full B
        val s = parseState(e.state())
        assertTrue(s.deck(0).playing)
        assertEquals("split", s.headphoneMode)
        assertEquals(1.0, s.crossfader, 1e-9)
        assertEquals("B0 00 7F", s.midi.events.last().bytes)
        assertTrue(describe(s.midi.events.last().command).startsWith("crossfader value 1.00"))
        val w = Waveform.parse(e.waveform(0))!!
        assertEquals(60, w.binsPerSecond); assertEquals(200 * 60, w.bins)
    }

    @Test fun snapshotInterpolates() {
        val s = parseState(sample)
        val snap = Snapshot(s, 0L)
        // 1 s later at rate 1.02
        assertEquals(62.27, snap.position(0, 1_000_000_000L), 1e-9)
        // stopped deck doesn't move
        assertEquals(0.0, snap.position(1, 5_000_000_000L), 1e-9)
        // the loop wraps: 64..72, 12 s on from 61.25 at 1.02 → 73.49 → 65.49
        assertEquals(65.49, snap.position(0, 12_000_000_000L), 1e-6)
    }

    @Test fun waveformBytes() {
        val b = byteArrayOf(100, 0, 0, 0, 1, 2, 3, (200).toByte(), (255).toByte(), 0, 9)
        val w = Waveform.parse(b)!!
        assertEquals(100, w.binsPerSecond)
        assertEquals(2, w.bins)   // the trailing partial bin is dropped
        assertEquals(1, w.low(0)); assertEquals(2, w.mid(0)); assertEquals(3, w.high(0))
        assertEquals(200, w.low(1)); assertEquals(255, w.mid(1)); assertEquals(0, w.high(1))
        assertNull(Waveform.parse(ByteArray(0)))
        assertNull(Waveform.parse(byteArrayOf(0, 0, 0, 0)))
        assertEquals(0x01020304, Waveform.parse(byteArrayOf(4, 3, 2, 1))!!.binsPerSecond)
    }

    @Test fun commandsAreJson() {
        assertEquals("""{"type":"cue","deck":1,"down":true}""", Cmd.of("cue", 1, "down" to true))
        assertEquals("""{"type":"crossfader","value":0.25}""", Cmd.of("crossfader", null, "value" to .25))
        assertEquals("""{"type":"eq","deck":0,"band":"low","value":0.5}""", Cmd.of("eq", 0, "band" to "low", "value" to .5))
    }
}
