package com.anora.music

import org.junit.Assert.assertEquals
import org.junit.Test

class LyricsTest {
    @Test
    fun linesLightEarlyButNotOverTheOneAhead() =
        assertEquals(listOf(700.0, 1900.0, 2000.0, 4700.0), lightTimes(listOf(1000.0, 2000.0, 2000.0, 5000.0), listOf(1900.0, 2500.0, 3000.0, null)))

    @Test
    fun glideArrives() {
        assertEquals(1f, glideLeft(0f), 0f)
        assertEquals(0f, glideLeft(1.5f), 0.001f)
    }
}
