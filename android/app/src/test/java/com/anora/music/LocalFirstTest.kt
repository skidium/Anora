package com.anora.music

import com.anora.music.connect.ConnectTrack
import com.anora.music.connect.isPortable
import com.anora.music.connect.sentId
import com.anora.music.connect.toConnect
import com.anora.music.connect.toSong
import com.anora.music.data.LocalFirst
import com.anora.music.data.model.Song
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalFirstTest {
    private val file = Song(
        videoId = "content://media/1", title = "Song (Official Audio)", artist = "Someone",
        thumbnailUrl = "content://media/1/albumart", durationText = "3:00", localUri = "content://media/1",
    )

    private fun streamed(title: String = "Song", artist: String = "Someone, Other", length: String? = "3:02") =
        Song(videoId = "dQw4w9WgXcQ", title = title, artist = artist, thumbnailUrl = null, durationText = length)

    @After fun clear() = LocalFirst.setFiles(emptyList())

    @Test fun findsThePhonesOwnFile() {
        assertNull("off", LocalFirst.fileOf(streamed()))
        LocalFirst.setFiles(listOf(file))
        assertEquals(file, LocalFirst.fileOf(streamed()))
        assertNotNull(LocalFirst.fileOf(streamed(length = null)))
        assertNull(LocalFirst.fileOf(streamed(length = "3:09")))
        assertNull(LocalFirst.fileOf(streamed(artist = "Nobody")))
        assertNull(LocalFirst.fileOf(streamed(title = "Song (Live)")))
        assertNull("a file already", LocalFirst.fileOf(file))
        LocalFirst.forget(file.localUri)
        assertNull("deleted", LocalFirst.fileOf(streamed()))
    }

    /** The computer gets a file by what it is, and the phone knows it again when it comes back. */
    @Test fun sendsItsFilesToTheComputer() {
        val sent = file.toConnect()
        assertTrue(sent.id, Regex("spotify:file:[0-9a-f]{16}").matches(sent.id))
        assertTrue(isPortable(sent.id))
        assertNull(sent.thumbnail)
        assertEquals(sent.id, file.sentId())
        assertEquals(file, sent.toSong())
        assertEquals("spotify:file:other", ConnectTrack("spotify:file:other", "Other").toSong().videoId)
    }
}
