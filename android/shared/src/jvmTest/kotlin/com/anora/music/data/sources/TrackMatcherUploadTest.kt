package com.anora.music.data.sources

import com.anora.music.data.model.Song
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class TrackMatcherUploadTest {
    private val target = TrackMatcher.Target("Tell the Reaper I'm Sorry", "Lil Revive", durationSec = 161)

    private fun taken(title: String, by: String, length: String) = TrackMatcher.uploadOf(
        listOf(Song(videoId = "x", title = title, artist = by, thumbnailUrl = null, durationText = length)),
        target,
    ) != null

    @Test
    fun takesOnlyTheSameSongFromAVideo() {
        assertTrue(taken("Lil Revive - Tell The Reaper I'm Sorry (Lyrics)", "Arcade Motion", "2:42"))
        assertTrue(taken("Tell The Reaper I'm Sorry", "Lil Revive", "2:41"))
        assertFalse(taken("Tell The Reaper I'm Sorry", "Someone Else", "2:41"))
        assertFalse(taken("Lil Revive - Tell The Reaper I'm Sorry", "Arcade Motion", "3:10"))
        assertFalse(taken("Lil Revive - Tell The Reaper I'm Sorry (Slowed)", "Arcade Motion", "2:41"))
        assertFalse(taken("Lil Revive - Grim Peaks", "Arcade Motion", "2:41"))
    }
}
