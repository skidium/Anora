package com.anora.music.data.discord

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import com.anora.music.data.model.Song
import com.anora.music.data.model.artworkAt
import com.anora.music.data.model.youTubeThumbnailFallback
import com.discord.socialsdk.DiscordSocialSdkInit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.Locale

/**
 * Publishes what's playing to Discord as a Rich Presence activity, through
 * Discord's official Social SDK.
 *
 * Nobody signs in: the SDK passes the card to the Discord app on this phone,
 * which shows it on whichever account is signed in there. That is the only
 * route Discord allows, so without its app installed ([isSupported]) nothing
 * is shown.
 */
class DiscordRPC(private val context: Context) {
    private var pumping: Job? = null

    /** Sends the last card again, until Discord has said it took it. */
    private var unanswered: (() -> Unit)? = null
    private var sentAt = 0L
    private var tries = 0

    /**
     * Pushes [song] to Discord as the current activity.
     *
     * [currentPlaybackTimeMillis] and [durationMillis] are turned into a
     * start/end timestamp pair rather than a progress value, because Discord
     * counts the bar down on its own clock from those two instants. So a
     * presence set once stays correct for the rest of the track, and the only
     * reason to send another is that something about the track *changed* —
     * which is also why [playbackSpeed] has to be divided out of both: at 1.5x
     * the wall-clock time left is not the media time left, and a presence that
     * ignored it would finish its countdown while the song was still playing.
     */
    suspend fun updateSong(
        song: Song,
        currentPlaybackTimeMillis: Long,
        durationMillis: Long,
        playbackSpeed: Float = 1.0f,
        useDetails: Boolean = false,
        button1Text: String = "",
        button1Visible: Boolean = true,
        button2Text: String = "",
        button2Visible: Boolean = true,
        activityType: String = "listening",
        audioQuality: String? = null,
    ) = runCatching {
        if (!isSupported(context)) return@runCatching
        load(context)
        val now = System.currentTimeMillis()
        val title = if (playbackSpeed != 1.0f) {
            "${song.title} [${String.format(Locale.ROOT, "%.2fx", playbackSpeed)}]"
        } else {
            song.title
        }
        val start = now - (currentPlaybackTimeMillis / playbackSpeed).toLong()
        val end = if (durationMillis > 0) start + (durationMillis / playbackSpeed).toLong() else 0L

        val art = art(song)

        val fields = buildList {
            add(field(title))
            add(field(song.artist))
            add(watchUrl(song))
            add(art)
            add(audioQuality?.let(::field))
            if (button1Visible) {
                add(buttonLabel(button1Text, DEFAULT_BUTTON_1, song))
                add(watchUrl(song))
            }
            if (button2Visible) {
                add(buttonLabel(button2Text, DEFAULT_BUTTON_2, song))
                add(PROJECT_URL)
            }
        }
        val type = when (activityType) {
            "playing" -> 0
            "watching" -> 3
            "competing" -> 5
            else -> 2
        }
        withContext(sdkThread) {
            val bytes = fields.map { it?.toByteArray() }.toTypedArray()
            val send = { nativeUpdate(APPLICATION_ID, type, useDetails, start, end, bytes) }
            send()
            unanswered = send
            sentAt = SystemClock.elapsedRealtime()
            tries = 0
            if (pumping?.isActive != true) {
                pumping = sdkScope.launch {
                    while (isActive) {
                        pump()
                        delay(PUMP_MS)
                    }
                }
            }
        }
    }.onFailure { if (it !is CancellationException) _said.value = it.toString() }

    /** Takes the card down. */
    suspend fun close() = withContext(sdkThread) {
        if (pumping == null) return@withContext
        unanswered = null
        nativeClear()
        // Long enough for the clear to reach Discord before the loop stops.
        repeat(4) {
            pump()
            delay(PUMP_MS)
        }
        pumping?.cancel()
        pumping = null
        _said.value = null
    }

    /** Lets go of the Discord app. */
    fun closeRPC() {
        sdkScope.launch {
            if (!loaded) return@launch
            pumping?.cancel()
            pumping = null
            unanswered = null
            _said.value = null
            nativeClose()
        }
    }

    private external fun nativeUpdate(
        appId: Long,
        type: Int,
        leadWithSong: Boolean,
        start: Long,
        end: Long,
        fields: Array<ByteArray?>,
    )

    private external fun nativeClear()
    private fun pump() {
        nativePump()?.decodeToString()?.let {
            _said.value = it
            if (it == "ok") unanswered = null
        }
        // Discord may still have been starting, or been closed by the phone. A new
        // connection each time, as the old one doesn't come back by itself.
        val again = unanswered ?: return
        if (SystemClock.elapsedRealtime() - sentAt < retryAfter(tries)) return
        nativeClose()
        again()
        sentAt = SystemClock.elapsedRealtime()
        tries++
    }

    private external fun nativePump(): ByteArray?
    private external fun nativeClose()

    companion object {
        /** Anora's own application on Discord; public, not a secret. */
        private const val APPLICATION_ID = 1587182678476726466L
        private const val LOGO_URL = "https://skidium.github.io/Anora/assets/logo.png"
        private const val PUMP_MS = 250L

        /** How long Discord gets to answer: 5 seconds, doubling to 80. */
        internal fun retryAfter(tries: Int): Long = 5_000L shl tries.coerceIn(0, 4)

        /** The SDK is not thread-safe, so everything it does happens here. */
        @OptIn(ExperimentalCoroutinesApi::class)
        private val sdkThread = Dispatchers.IO.limitedParallelism(1)
        private val sdkScope = CoroutineScope(SupervisorJob() + sdkThread)

        private val _said = MutableStateFlow<String?>(null)

        /** What Discord last answered: "ok", or why the card isn't up. Null before it has. */
        val said: StateFlow<String?> = _said

        @Volatile
        private var loaded = false

        /** Whether a Discord app new enough to take a card is installed. */
        fun isSupported(context: Context): Boolean =
            context.packageManager.resolveService(
                Intent("com.discord.socialsdk.rpc.IDiscordRpcService").setPackage("com.discord"),
                0,
            ) != null

        /**
         * The SDK binds to Discord through whatever Activity it is given, and
         * loses that binding when the Activity goes, which here is the moment
         * the app is swiped away with music still on. So it gets one that is
         * never shown and only stands for the application.
         */
        private suspend fun load(context: Context) = withContext(Dispatchers.Main) {
            if (loaded) return@withContext
            DiscordSocialSdkInit.setEngineActivity(ApplicationActivity(context.applicationContext))
            System.loadLibrary("anora_discord")
            loaded = true
        }

        private class ApplicationActivity(app: Context) : Activity() {
            init {
                attachBaseContext(app)
            }
        }

        /** Discord turns away a whole card over a line outside 2 to 128 characters. */
        internal fun field(text: String): String {
            val line = text.trim()
            if (line.codePointCount(0, line.length) <= 128) return line.padEnd(2, '\u200B')
            return line.substring(0, line.offsetByCodePoints(0, 127)) + "…"
        }

        const val PROJECT_URL = "https://github.com/skidium/Anora"

        const val DEFAULT_BUTTON_1 = "Listen on YouTube Music"
        const val DEFAULT_BUTTON_2 = "Visit Anora"

        /** Discord draws the sleeve at roughly 96dp; 480px covers it on any density. */
        private const val ART_PX = 480

        fun watchUrl(song: Song): String =
            if (':' in song.videoId) PROJECT_URL else "https://music.youtube.com/watch?v=${song.videoId}"

        /**
         * The cover's address. Discord fetches it with no fallback, so a YouTube
         * cover goes at the size every video has rather than one an old upload
         * 404s on. A download's cover is on the phone, where Discord can't fetch
         * it, so that song gets the video's picture.
         */
        internal fun art(song: Song): String =
            song.takeUnless { isOnOwnServer(it) }?.artworkAt(ART_PX)
                ?.let { youTubeThumbnailFallback(it) ?: it }
                ?.takeIf { it.startsWith("http") }
                ?: if (YOUTUBE_ID.matches(song.videoId)) "https://i.ytimg.com/vi/${song.videoId}/hqdefault.jpg" else LOGO_URL

        private val YOUTUBE_ID = Regex("[A-Za-z0-9_-]{11}")

        /** A song from the listener's own server, whose addresses are nobody else's to see. */
        internal fun isOnOwnServer(song: Song): Boolean =
            listOf("navidrome:", "webdav:", "smb:", "shared:").any(song.videoId::startsWith)

        /**
         * Resolves template variables in text.
         * Supported: {song_name}, {artist_name}, {album_name}
         */
        fun resolveVariables(text: String, song: Song): String {
            return text
                .replace("{song_name}", song.title)
                .replace("{artist_name}", song.artist)
                .replace("{album_name}", song.albumName ?: "")
        }

        /** Discord drops a whole activity whose button label isn't 1 to 32 characters. */
        const val BUTTON_LABEL_MAX = 32

        /**
         * A button's label with its variables filled in, kept to what Discord
         * accepts: cut to fit with an ellipsis, and [fallback] when it comes
         * out empty (an {album_name} for a single), so a long song name never
         * takes the whole card down (#1258).
         */
        fun buttonLabel(text: String, fallback: String, song: Song): String {
            val label = resolveVariables(text.ifEmpty { fallback }, song).trim()
            if (label.isEmpty()) return fallback
            if (label.codePointCount(0, label.length) <= BUTTON_LABEL_MAX) return label
            // By code point, so an emoji is never cut in half.
            val end = label.offsetByCodePoints(0, BUTTON_LABEL_MAX - 1)
            return label.substring(0, end).trimEnd() + "…"
        }
    }
}
