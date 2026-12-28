package com.anora.music

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LinksTest {
    @Test
    fun addresses() {
        assertEquals("song" to "dQw4w9WgXcQ", linked("Listen: https://music.youtube.com/watch?v=dQw4w9WgXcQ&si=abc"))
        assertEquals("song" to "dQw4w9WgXcQ", linked("https://youtu.be/dQw4w9WgXcQ?si=abc"))
        assertEquals("song" to "dQw4w9WgXcQ", linked("https://www.youtube.com/watch?list=PL1&v=dQw4w9WgXcQ"))
        assertEquals("playlist" to "PL_a-1", linked("https://music.youtube.com/playlist?list=PL_a-1&si=x"))
        assertEquals("album" to "MPREb_x", linked("https://music.youtube.com/browse/MPREb_x"))
        assertEquals("artist" to "UCabc", linked("https://music.youtube.com/channel/UCabc"))
        assertNull(linked("https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ"))
        assertNull(linked("https://www.youtube.com/watch?v=short"))
        assertNull(linked("https://www.youtube.com/playlist"))
        assertNull(linked("no link"))
    }
}
