package com.anora.music

import com.anora.music.data.discord.DiscordRPC
import com.anora.music.data.model.Song
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class DiscordFieldTest {
    /** Discord refuses a line shorter than 2 or longer than 128 characters. */
    @Test
    fun `lines fit what Discord accepts`() {
        assertEquals(2, DiscordRPC.field("A").length)
        val long = DiscordRPC.field("\uD83C\uDFB5".repeat(200))
        assertEquals(128, long.codePointCount(0, long.length))
    }

    @Test
    fun `a private server's address is never sent`() {
        val song = Song(videoId = "navidrome:12", title = "T", artist = "A", thumbnailUrl = "http://home/cover?u=me&t=secret")
        assertFalse(DiscordRPC.watchUrl(song).contains("navidrome"))
        assert(DiscordRPC.isOnOwnServer(song))
    }

    /** A download's cover is a file on the phone, which Discord can't open. */
    @Test
    fun `a downloaded song still gets a cover`() {
        val song = Song(videoId = "ML63tY6uWFk", title = "T", artist = "A", thumbnailUrl = "file:///data/cover.jpg")
        assertEquals("https://i.ytimg.com/vi/ML63tY6uWFk/hqdefault.jpg", DiscordRPC.art(song))
        assert(DiscordRPC.art(song.copy(videoId = "navidrome:12")).endsWith("logo.png"))
    }
}
