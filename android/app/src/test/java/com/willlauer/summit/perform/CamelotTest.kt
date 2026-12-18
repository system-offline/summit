package com.willlauer.summit.perform

import org.junit.Assert.*
import org.junit.Test

class CamelotTest {
    @Test fun parsesCamelot() {
        assertEquals(Camelot(8, true), Camelot.parse("8A"))
        assertEquals(Camelot(12, false), Camelot.parse("12B"))
        assertEquals(Camelot(1, false), Camelot.parse("01b"))
        assertEquals(Camelot(10, true), Camelot.parse("10A"))
        assertNull(Camelot.parse("13A")); assertNull(Camelot.parse("")); assertNull(Camelot.parse(null)); assertNull(Camelot.parse("H"))
    }

    @Test fun parsesMusicalKeys() {
        assertEquals("8A", Camelot.parse("Am").toString())
        assertEquals("8B", Camelot.parse("C").toString())
        assertEquals("11A", Camelot.parse("F#m").toString())
        assertEquals("11A", Camelot.parse("Gbm").toString())
        assertEquals("6B", Camelot.parse("Bb").toString())
        assertEquals("3A", Camelot.parse("Bbm").toString())
        assertEquals("1B", Camelot.parse("B major").toString())
        assertEquals("10A", Camelot.parse("B minor").toString())
        assertEquals("4B", Camelot.parse("Ab").toString())
        assertEquals("5A", Camelot.parse("Cmin").toString())
    }

    @Test fun compatibility() {
        assertTrue(Camelot.compatible("8A", "8A"))
        assertTrue(Camelot.compatible("8A", "9A")); assertTrue(Camelot.compatible("8A", "7A"))
        assertTrue(Camelot.compatible("8A", "8B"))
        assertTrue(Camelot.compatible("12A", "1A")); assertTrue(Camelot.compatible("1B", "12B"))
        assertFalse(Camelot.compatible("8A", "10A")); assertFalse(Camelot.compatible("8A", "9B")); assertFalse(Camelot.compatible("8A", "3A"))
        assertTrue(Camelot.compatible("Am", "C")); assertTrue(Camelot.compatible("Am", "Em"))
        assertFalse(Camelot.compatible(null, "8A")); assertFalse(Camelot.compatible("8A", "?"))
    }

    @Test fun bpmWindow() {
        assertTrue(bpmMatch(124.0, 124.0)); assertTrue(bpmMatch(131.0, 124.0)); assertTrue(bpmMatch(117.0, 124.0))
        assertFalse(bpmMatch(132.0, 124.0)); assertFalse(bpmMatch(116.0, 124.0))
        assertFalse(bpmMatch(null, 124.0)); assertFalse(bpmMatch(124.0, null)); assertFalse(bpmMatch(0.0, 124.0))
    }
}
