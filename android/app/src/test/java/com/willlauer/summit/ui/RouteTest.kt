package com.willlauer.summit.ui

import com.willlauer.summit.data.*
import org.junit.Assert.*
import org.junit.Test

class RouteTest {
    @Test fun aStepAlongSimilarIsAnotherPage() {  // L63
        val here = filled("similar/{chain}") { "a%2Cb" }
        assertEquals("similar/a%2Cb", here)
        assertNotEquals(here, "similar/a%2Cb%2Cc")
        assertEquals("library", filled("library") { null })
    }

    @Test fun aPointOnTheMapNamesASongOfTheLibraryItWasDrawnFrom() {  // D126
        val ui = MapUi()
        assertNull(ui.songAt(1))
        ui.library = Library(LibraryPayload(listOf(Track("a"), Track("b"))))
        assertEquals("b", ui.songAt(1)); assertNull(ui.songAt(2)); assertNull(ui.songAt(null))
    }
}
