package com.anora.music.data.lyrics

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import okhttp3.HttpUrl.Companion.toHttpUrl

/**
 * Apple Music's lyrics from the hosts that file them by Apple's song id:
 * Paxsenix and LyricsFlow. The id comes from Apple's public catalogue search,
 * through `get`, so one lookup searches once for both.
 */
object AppleIdLyrics {

    private const val FLOW = "https://api.trylyricsflow.com/"

    suspend fun paxsenix(title: String, artist: String, durationMs: Long, get: suspend (String) -> String? = { lyricsGet(it) }): List<LyricLine>? =
        withContext(Dispatchers.IO) {
            val id = songId(title, artist, durationMs, get) ?: return@withContext null
            val body = lyricsGet("https://lyrics.paxsenix.org/apple-music/lyrics?id=$id&ttml=true")
            ttml(decode<Paxsenix>(body)?.content)
        }

    /** A listener's own sync where somebody made one, else Apple's. */
    suspend fun lyricsFlow(title: String, artist: String, durationMs: Long, get: suspend (String) -> String? = { lyricsGet(it) }): List<LyricLine>? =
        withContext(Dispatchers.IO) {
            val id = songId(title, artist, durationMs, get) ?: return@withContext null
            decode<Community>(lyricsGet("${FLOW}api/community/lyrics/$id"))?.available?.firstOrNull()?.stream_url
                ?.let { FLOW.toHttpUrl().resolve(it) }
                ?.toString()?.takeIf { it.startsWith(FLOW) }
                ?.let { ttml(lyricsGet(it)) }
                ?: ttml(decode<Flow>(lyricsGet("${FLOW}lyrics?song=$id&storefront=us"))?.syncedLyrics)
        }

    private suspend fun songId(title: String, artist: String, durationMs: Long, get: suspend (String) -> String?): Long? {
        val url = "https://itunes.apple.com/search".toHttpUrl().newBuilder()
            .addQueryParameter("term", "${LrcRed.coreOf(title)} $artist")
            .addQueryParameter("entity", "song")
            .addQueryParameter("limit", "15")
            .build()
        val songs = decode<Search>(get(url.toString()))?.results ?: return null
        return LrcRed.closest(songs, title, artist, durationMs) {
            LrcRed.Hit(title = it.trackName, artist = it.artistName, duration = it.trackTimeMillis?.div(1000.0))
        }?.trackId
    }

    private fun ttml(document: String?): List<LyricLine>? =
        document?.let(TtmlLyrics::parse)?.takeIf { it.isNotEmpty() }

    private inline fun <reified T> decode(body: String?): T? =
        body?.let { runCatching { lyricsJson.decodeFromString<T>(it) }.getOrNull() }

    @Serializable
    private data class Search(val results: List<Song>? = null)

    @Serializable
    private data class Song(
        val trackId: Long? = null,
        val trackName: String? = null,
        val artistName: String? = null,
        val trackTimeMillis: Long? = null,
    )

    @Serializable
    private data class Paxsenix(val content: String? = null)

    @Serializable
    private data class Community(val available: List<Entry>? = null)

    @Suppress("PropertyName")
    @Serializable
    private data class Entry(val stream_url: String? = null)

    @Serializable
    private data class Flow(val syncedLyrics: String? = null)
}
