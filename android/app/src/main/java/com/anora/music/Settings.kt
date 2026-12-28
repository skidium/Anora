package com.anora.music

import android.content.Context
import android.content.SharedPreferences
import android.os.Environment
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.util.Locale
import kotlin.reflect.KProperty
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** What the listener chose, kept on the phone. Rust hears of each change. */
object Settings {
    private lateinit var saved: SharedPreferences
    private val all = mutableListOf<Pref<*>>()

    /** One choice. `then` tells whoever has to know. Lists are kept as one text, a line each. */
    class Pref<T : Any>(val name: String, first: T, private val then: () -> Unit) {
        private var now by mutableStateOf(first)
        operator fun getValue(owner: Any?, property: KProperty<*>): T = now
        operator fun setValue(owner: Any?, property: KProperty<*>, value: T) {
            if (value == now) return
            now = value
            saved.edit().apply {
                when (value) {
                    is Boolean -> putBoolean(name, value)
                    is Float -> putFloat(name, value)
                    is String -> putString(name, value)
                    is List<*> -> putString(name, value.joinToString("\n"))
                }
            }.apply()
            then()
        }

        @Suppress("UNCHECKED_CAST") // Each kind is read back as what it was.
        fun load() {
            if (!saved.contains(name)) return
            now = when (now) {
                is Boolean -> saved.getBoolean(name, false)
                is Float -> saved.getFloat(name, 0f)
                is String -> saved.getString(name, "")
                else -> saved.getString(name, "")!!.split('\n').filter { it.isNotEmpty() }
            } as T
        }

        fun save(to: JSONObject) { to.put(name, now.let { if (it is List<*>) JSONArray(it) else if (it is Float) it.toDouble() else it }) }

        /** From a backup: only what is of the right kind. */
        @Suppress("UNCHECKED_CAST")
        fun restore(from: JSONObject) {
            val value: Any = when (now) {
                is Boolean -> from.opt(name) as? Boolean
                is Float -> (from.opt(name) as? Number)?.toFloat()
                is String -> from.opt(name) as? String
                else -> from.optJSONArray(name)?.let { list -> List(list.length()) { list.optString(it) } }
            } ?: return
            this.setValue(null, ::now, value as T)
        }
    }

    /** What belongs to this phone alone stays out of a backup. */
    private val here = setOf("folders", "told_version")
    fun saved() = JSONObject().also { to -> all.filter { it.name !in here }.forEach { it.save(to) } }
    fun restore(from: JSONObject) = all.filter { it.name !in here }.forEach { it.restore(from) }

    private fun <T : Any> pref(name: String, first: T, then: () -> Unit = {}) = Pref(name, first, then).also { all += it }

    var theme by pref("theme", "system")
    /** Empty: the phone's own. */
    var language by pref("language", "", ::newPlace)
    var region by pref("region", "", ::newPlace)

    /** The album covers that move: "wifi", "on" or "off". */
    var moving by pref("moving_covers", "wifi")
    var keepOn by pref("keep_screen_on", false)
    /** Albums, artists and playlists at the top of the Library, each a JSON object on a line of its own. */
    private var pins by pref("pinned", emptyList<String>())
    val pinned get() = pins.map { Item(JSONObject(it)) }
    fun pin(item: Item) { pins = if (pinned.any { it.id == item.id }) pins.filter { Item(JSONObject(it)).id != item.id } else pins + item.json.toString() }

    var stopWhenClosed by pref("stop_when_closed", false)
    var playOnBluetooth by pref("play_on_bluetooth", false)
    var wifiDownloads by pref("wifi_downloads", false)
    var downloadSaved by pref("download_saved", false)

    var hideExplicit: Boolean by pref("hide_explicit", false) { app.launch { options(); Feeds.reset() } }
    var artistArt by pref("artist_art", "apple-music", ::tell)
    var favouritesOnYouTube by pref("favourites_on_youtube", true, ::tell)

    var folders: List<String> by pref("folders", emptyList<String>()) { app.launch { options(); Files.scan() } }
    var ownFiles by pref("own_files", false, ::tell)
    var localSort: String by pref("local_sort", "artist") { app.launch { options(); Files.load() } }
    var embedArtwork by pref("embed_artwork", true, ::tell)
    var embedLyrics by pref("embed_lyrics", true, ::tell)

    var lyrics by pref("lyrics", true) { Player.reloadLyrics() }
    var lyricsSize by pref("lyrics_size", "medium")
    var dimLyrics by pref("dim_lyrics", true)
    var letters by pref("letters", false)
    var syllables by pref("syllables", false, ::newLyrics)
    /** Empty: off. "phone": the phone's language. */
    var translate: String by pref("translate", "") { Player.translate() }
    /** Seconds the words come later than the song says, for headphones that lag. */
    var lyricsLate by pref("lyrics_late", 0f)
    var lyricOrder by pref("lyric_order", lyricSources.map { it.first }, ::newLyrics)
    var lyricsOff by pref("lyrics_off", emptyList<String>(), ::newLyrics)

    var lastfm by pref("lastfm", true, ::tell)
    var listenBrainz by pref("listenbrainz", true, ::tell)
    var nowPlaying by pref("now_playing", true, ::tell)
    var private: Boolean by pref("private", false) { app.launch { sendPrivate() } }

    var normalize by pref("normalize", false, ::sound)
    var skipSilence by pref("skip_silence", false, ::sound)
    var keepPitch by pref("keep_pitch", true, ::sound)
    var speed by pref("speed", 1f, ::sound)
    var automix by pref("automix", false, ::sound)
    var automixBars by pref("automix_bars", "16", ::sound)
    var crossfade by pref("crossfade", 0f, ::sound)
    var equalizer by pref("equalizer", false, ::sound)
    var preset by pref("preset", "Flat", ::sound)
    var bands by pref("bands", List(10) { "0" }, ::sound)
    var preamp by pref("preamp", 0f, ::sound)

    /** Edited songs as they are now, each a JSON object on a line of its own. */
    private var edits by pref("edits", emptyList<String>())
    val edited get() = edits.map { Track(JSONObject(it)) }
    fun edited(track: Track): Track {
        // Most have none, and this runs for every row.
        if (edits.isEmpty()) return track
        val edit = edited.firstOrNull { it.id == track.id } ?: return track
        return Track(JSONObject(track.json.toString()).put("title", edit.title).put("artists", edit.json.opt("artists")).put("album", edit.json.opt("album")))
    }
    fun edit(track: Track) { edits = edits.filter { Track(JSONObject(it)).id != track.id } + track.json.toString() }
    fun revert(track: Track) { edits = edits.filter { Track(JSONObject(it)).id != track.id } }

    var askedToSignIn by pref("asked_to_sign_in", false)
    var askedDiscord by pref("asked_discord", false)
    /** The new version the person was told about; Settings keeps showing it. */
    var toldVersion by pref("told_version", "")

    private lateinit var downloads: File

    fun open(context: Context) {
        saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
        all.forEach { it.load() }
        // A source added by an update joins at the end.
        lyricOrder = lyricOrder + (lyricSources.map { it.first } - lyricOrder.toSet())
        // The shared Music folder where Android lets an app write there: its songs then outlive Anora.
        val shared = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "Anora")
        downloads = if ((shared.isDirectory || shared.mkdirs()) && shared.canWrite()) shared else context.getExternalFilesDir(Environment.DIRECTORY_MUSIC) ?: File(context.filesDir, "Music")
    }

    /** Before anything plays or loads. */
    suspend fun sendAll() {
        sendPlace()
        options()
        configure()
        sendPrivate()
    }

    private suspend fun send(cmd: String, vararg args: Pair<String, Any?>) {
        runCatching { Core.call(cmd, *args, on = Core.player) }.onFailure { android.util.Log.e("Anora", "$cmd not taken", it) }
    }

    private fun tell() { app.launch { options() } }
    private fun sound() { app.launch { configure() } }
    private fun newLyrics() { app.launch { options(); Player.reloadLyrics() } }
    private fun newPlace() { app.launch { sendPlace(); Feeds.reset() } }

    private suspend fun sendPlace(): Unit {
        val here = Locale.getDefault()
        send("locale", "hl" to language.ifEmpty { here.language }, "gl" to region.ifEmpty { here.country })
    }

    private suspend fun sendPrivate(): Unit = send("private", "on" to private)

    private suspend fun options(): Unit = send(
        "options",
        "options" to JSONObject()
            .put("content", JSONObject().put("hide_explicit", hideExplicit).put("artist_art", artistArt))
            .put("library", JSONObject().put("folders", JSONArray(folders)).put("local_everywhere", ownFiles).put("favourites_on_youtube", favouritesOnYouTube).put("local_sort", localSort))
            .put("lyrics", JSONObject().put("providers", JSONArray(lyricOrder)).put("disabled", JSONArray(lyricsOff)).put("prefer_syllables", syllables))
            .put("scrobble", JSONObject().put("lastfm_enabled", lastfm).put("listenbrainz_enabled", listenBrainz).put("send_now_playing", nowPlaying))
            .put("downloads", JSONObject().put("folder", downloads.path).put("embed_artwork", embedArtwork).put("embed_lyrics", embedLyrics)),
    )

    private suspend fun configure() = send(
        "configure",
        "settings" to JSONObject().put("normalize", normalize).put("skip_silence", skipSilence).put("keep_pitch", keepPitch).put("speed", speed.toDouble())
            .put("automix", automix).put("automix_bars", automixBars.toInt()).put("crossfade_sec", crossfade.toDouble())
            .put("equalizer", JSONObject().put("enabled", equalizer).put("preset", if (preset == "Custom") "custom" else "flat").put("bands_db", JSONArray(bands.map { it.toDouble() })).put("preamp_db", preamp.toDouble())),
    )
}

/** Anora's own light or dark, or the phone's. */
@Composable
fun isDark() = when (Settings.theme) {
    "light" -> false
    "dark" -> true
    else -> isSystemInDarkTheme()
}

val lyricSources = listOf(
    "local" to "Local Lyrics", "lrc-red" to "lrc.red", "bini" to "BiniLyrics", "zarz" to "Zarz Apple Music", "better-lyrics" to "BetterLyrics",
    "better-lyrics-portato" to "BetterLyrics Portato", "lyrics-plus" to "LyricsPlus", "unison" to "Unison", "amll" to "AMLL TTML DB", "spicy-lyrics" to "Spicy Lyrics",
    "netease" to "NetEase Cloud Music", "petit-lyrics" to "PetitLyrics", "youtube-captions" to "YouTube captions", "youtube-music" to "YouTube Music",
    "kugou" to "KuGou", "lrclib" to "LRCLIB", "genius" to "Genius",
)

val presets = listOf(
    "Flat" to "0,0,0,0,0,0,0,0,0,0", "Bass Booster" to "6,5,4,2.5,1,0,0,0,0,0", "Treble Booster" to "0,0,0,0,0,1,2.5,4,5,6", "Vocal Booster" to "-2,-2,-1,1,3,3.5,3,1.5,0,-1",
    "Rock" to "4.5,3.5,2,0.5,-1,-0.5,1,2.5,3.5,4", "Pop" to "-1,0,1.5,3,3.5,2.5,1,0,-0.5,-1", "Jazz" to "3,2,1,1.5,-1,-1,0,1,2,3", "Classical" to "4,3,2,1,-1,-1,0,2,3,3.5",
    "Electronic" to "4.5,4,1,0,-2,2,1,1.5,4,5", "Loudness" to "6,4,0,0,-2,0,-1,-5,5,1",
)

const val languages = "af am ar as az be bg bn bs ca cs da de el en en-GB en-IN en-US es es-419 es-US et eu fa fi fil fr fr-CA gl gu he hi hr hu hy id is it ja ka kk km kn ko ky lo lt lv mk ml mn mr ms my nb ne nl or pa pl pt-BR pt-PT ro ru si sk sl sq sr sr-Latn sv sw ta te th tr uk ur uz vi zh-CN zh-HK zh-TW zu"
const val regions = "AE AM AR AT AU AZ BA BD BE BG BH BO BR BY CA CH CL CO CR CY CZ DE DK DO DZ EC EE EG ES FI FR GB GE GH GR GT HK HN HR HU ID IE IL IN IQ IS IT JM JO JP KE KH KR KW KZ LA LB LI LK LT LU LV LY MA MD ME MK MT MX MY NG NI NL NO NP NZ OM PA PE PG PH PK PL PR PT PY QA RO RS RU SA SE SG SI SK SN SV TH TN TR TW TZ UA UG US UY VE VN YE ZA ZW"
