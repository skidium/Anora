package com.anora.music.data.navidrome

import java.security.MessageDigest
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

/** What a Navidrome sign-in leaves behind. The password itself is never kept. */
data class NavidromeLogin(val server: String, val user: String, val token: String, val salt: String)

/**
 * In-memory Navidrome sign-in, published by AppSettings, so songs and covers
 * can carry plain addresses and be signed only as they are fetched.
 */
object NavidromeAuth {
    @Volatile var login: NavidromeLogin? = null

    /** [url] with the sign-in added, or null when it isn't an unsigned address on the saved server. */
    fun signed(url: String): String? {
        val login = login ?: return null
        if (!url.startsWith("${login.server}/rest/")) return null
        val parsed = url.toHttpUrlOrNull() ?: return null
        if (parsed.queryParameter("t") != null) return null
        return sign(parsed, login).toString()
    }

    fun sign(url: HttpUrl, login: NavidromeLogin): HttpUrl = url.newBuilder()
        .addQueryParameter("u", login.user)
        .addQueryParameter("t", login.token)
        .addQueryParameter("s", login.salt)
        .addQueryParameter("v", "1.16.1")
        .addQueryParameter("c", "Anora")
        .addQueryParameter("f", "json")
        .build()

    /** Subsonic's sign-in proof: md5 of the password and a random salt. */
    fun token(password: String, salt: String): String =
        MessageDigest.getInstance("MD5").digest((password + salt).toByteArray())
            .joinToString("") { "%02x".format(it) }
}
