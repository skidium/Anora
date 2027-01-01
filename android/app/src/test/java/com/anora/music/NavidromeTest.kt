package com.anora.music

import com.anora.music.data.navidrome.NavidromeAuth
import com.anora.music.data.navidrome.NavidromeLogin
import com.anora.music.data.navidrome.NavidromeRepository
import java.io.IOException
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class NavidromeTest {
    @After fun signOut() { NavidromeAuth.login = null }

    private fun addresses(typed: String) = NavidromeRepository.addresses(typed).map { it.toString() }

    @Test fun `home addresses try http first`() {
        assertEquals(listOf("http://192.168.1.5:4533/", "https://192.168.1.5:4533/"), addresses(" 192.168.1.5:4533/app/#/album "))
        assertEquals("http://my-pc:4533/", addresses("my-pc:4533").first())
        assertEquals(listOf("https://music.example.com/"), addresses("music.example.com/app"))
        assertEquals(listOf("http://music.example.com/sub"), addresses("http://music.example.com/sub/"))
        assertThrows(IOException::class.java) { addresses("ftp://nas") }
    }

    @Test fun `only the saved server is signed, and only once`() {
        assertEquals("26719a1196d2a940705a59634eb18eab", NavidromeAuth.token("sesame", "c19b2d"))
        assertNull(NavidromeAuth.signed("http://nas/rest/ping.view"))
        NavidromeAuth.login = NavidromeLogin("http://nas", "me", "tok", "salt")
        val signed = NavidromeAuth.signed("http://nas/rest/stream.view?id=1")!!
        assertTrue(signed.contains("id=1&u=me&t=tok&s=salt"))
        assertNull(NavidromeAuth.signed(signed))
        assertNull(NavidromeAuth.signed("http://nas.evil.com/rest/stream.view?id=1"))
    }

    @Test fun `replies are read`() {
        val ok = NavidromeRepository.reply("""{"subsonic-response":{"status":"ok"}}""")
        assertEquals(1, ok.size)
        assertThrows(IOException::class.java) { NavidromeRepository.reply("<html>") }
        val wrong = assertThrows(IOException::class.java) {
            NavidromeRepository.reply("""{"subsonic-response":{"error":{"code":40,"message":"x"}}}""")
        }
        assertEquals("The username or password is wrong", wrong.message)
    }
}
