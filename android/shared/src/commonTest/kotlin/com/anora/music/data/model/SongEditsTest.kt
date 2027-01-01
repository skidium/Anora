package com.anora.music.data.model

import kotlin.test.Test
import kotlin.test.assertEquals

class SongEditsTest {
    @Test
    fun `an edit changes only its own song and can be undone`() {
        val song = Song(videoId = "a", title = "Old", artist = "Them", thumbnailUrl = null, albumName = "LP")
        val edits = mapOf("a" to SongEdit("New", "Me", null, "Old", "Them", "LP"))
        val edited = song.edited(edits)
        assertEquals(listOf("New", "Me", null), listOf(edited.title, edited.artist, edited.albumName))
        assertEquals(song, edited.unedited(edits))
        val other = song.copy(videoId = "b")
        assertEquals(other, other.edited(edits))
    }
}
