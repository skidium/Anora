package com.anora.music

import com.anora.music.data.OldAnora
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OldAnoraTest {
    @Test fun readsAValueSavedInPieces() {
        val saved = mapOf(
            "short" to "abc",
            "a" to "bitchord-chunked:2", "a#0" to "one", "a#1" to "two",
            "b" to "bitchord-chunked:5f:2", "b#5f.0" to "three", "b#5f.1" to "four",
            "c" to "bitchord-chunked:5f:2", "c#5f.0" to "half",
        )
        assertEquals("abc", OldAnora.joined("short", saved::get))
        assertEquals("onetwo", OldAnora.joined("a", saved::get))
        assertEquals("threefour", OldAnora.joined("b", saved::get))
        assertNull(OldAnora.joined("c", saved::get))
        assertNull(OldAnora.joined("missing", saved::get))
    }
}
