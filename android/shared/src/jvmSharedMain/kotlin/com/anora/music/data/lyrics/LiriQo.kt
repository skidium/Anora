package com.anora.music.data.lyrics

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import okhttp3.HttpUrl.Companion.toHttpUrl

/** LiriQo: asks several catalogues at once and answers with the best match. */
object LiriQo {

    suspend fun lyrics(title: String, artist: String, durationMs: Long): List<LyricLine>? = withContext(Dispatchers.IO) {
        val url = "https://api.liriqo-alfarrizi.my.id/v1/lyrics".toHttpUrl().newBuilder()
            .addQueryParameter("title", title)
            .addQueryParameter("artist", artist)
            .apply { if (durationMs >= 1000) addQueryParameter("duration", (durationMs / 1000).toString()) }
            .build()
        // Its terms ask for the app's real name and a fixed client id on every request.
        lyricsGet(url.toString(), "User-Agent" to "Anora/1.13.0", "X-Client-ID" to "anora")
            ?.let { parse(it, title, artist, durationMs) }
    }

    /**
     * `primary` where it is this song. Words come as bare pieces ("Woo-", "hoo"),
     * so the line's own text says which of them belong together.
     */
    fun parse(body: String, title: String, artist: String, durationMs: Long): List<LyricLine>? {
        val song = runCatching { lyricsJson.decodeFromString<Response>(body) }.getOrNull()?.primary ?: return null
        LrcRed.closest(listOf(song), title, artist, durationMs) {
            LrcRed.Hit(title = it.title, artist = it.artist, duration = it.duration)
        } ?: return null
        val lines = mutableListOf<LyricLine>()
        for (timed in song.timed.orEmpty()) {
            val start = timed.start?.toLong() ?: continue
            val text = timed.text?.trim().orEmpty()
            if (text.isEmpty() || timed.isInstrumental == true) continue
            val line = lineOf(timed, text, start)
            val lead = lines.lastOrNull()
            // An answer sung over the line before it, not one on its own later.
            if (timed.isBackground == true && lead != null && lead.background == null && line.timeMs <= endOf(lead) + 1000) {
                lines[lines.lastIndex] = lead.copy(background = line)
            } else {
                lines += line
            }
        }
        return lines.withInstrumentalGaps().takeIf { it.isNotEmpty() }
    }

    private fun endOf(line: LyricLine): Long = line.words.lastOrNull()?.endMs ?: line.sungUntilMs ?: line.timeMs

    private fun lineOf(timed: Timed, text: String, start: Long): LyricLine {
        var rest = text
        val runs = timed.words.orEmpty().mapNotNull { word ->
            val piece = word.text?.trim() ?: return@mapNotNull null
            val from = word.start?.toLong() ?: return@mapNotNull null
            val to = word.end?.toLong() ?: return@mapNotNull null
            rest = rest.trimStart().let { if (it.startsWith(piece)) it.removePrefix(piece) else "" }
            TimedRun(from, to, if (rest.isEmpty() || rest.first().isWhitespace()) "$piece " else piece)
        }
        val words = wordsFromRuns(runs, spacingIsExplicit = true)
        if (words.isEmpty()) return LyricLine(start, text, sungUntilMs = timed.end?.toLong()?.takeIf { it > start })
        return LyricLine(minOf(start, words.first().startMs), words.joinToString(" ") { it.text }, words)
    }

    @Serializable
    private data class Response(val primary: Song? = null)

    @Serializable
    private data class Song(
        val title: String? = null,
        val artist: String? = null,
        /** Seconds. */
        val duration: Double? = null,
        val timed: List<Timed>? = null,
    )

    @Serializable
    private data class Timed(
        val text: String? = null,
        val start: Double? = null,
        val end: Double? = null,
        val words: List<Word>? = null,
        val isBackground: Boolean? = null,
        val isInstrumental: Boolean? = null,
    )

    @Serializable
    private data class Word(val text: String? = null, val start: Double? = null, val end: Double? = null)
}
