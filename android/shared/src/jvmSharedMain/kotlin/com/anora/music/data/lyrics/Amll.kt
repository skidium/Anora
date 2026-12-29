package com.anora.music.data.lyrics

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import okhttp3.HttpUrl.Companion.toHttpUrl

/** AMLL's community TTML database, filed by NetEase song id. */
object Amll {

    suspend fun lyrics(title: String, artist: String, durationMs: Long): List<LyricLine>? = withContext(Dispatchers.IO) {
        val url = "https://music.163.com/api/search/get".toHttpUrl().newBuilder()
            .addQueryParameter("s", "$title $artist")
            .addQueryParameter("type", "1")
            .addQueryParameter("limit", "20")
            .build()
        val songs = lyricsGet(url.toString())
            ?.let { runCatching { lyricsJson.decodeFromString<Search>(it) }.getOrNull() }
            ?.result?.songs ?: return@withContext null
        val id = LrcRed.closest(songs, title, artist, durationMs) { song ->
            LrcRed.Hit(
                title = song.name,
                artist = song.artists.orEmpty().mapNotNull { it.name }.joinToString(", "),
                duration = song.duration?.div(1000.0),
            )
        }?.id ?: return@withContext null
        // GitHub first, then the database's own mirror.
        listOf(
            "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/ncm-lyrics/$id.ttml",
            "https://amll-ttml-db.stevexmh.net/ncm/$id",
        ).firstNotNullOfOrNull { mirror ->
            lyricsGet(mirror)?.takeIf { "<tt" in it }?.let(TtmlLyrics::parse)?.takeIf { it.isNotEmpty() }
        }
    }

    @Serializable
    private data class Search(val result: Result? = null)

    @Serializable
    private data class Result(val songs: List<Song>? = null)

    @Serializable
    private data class Song(
        val id: Long? = null,
        val name: String? = null,
        val artists: List<Artist>? = null,
        val duration: Long? = null,
    )

    @Serializable
    private data class Artist(val name: String? = null)
}
