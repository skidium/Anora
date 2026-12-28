package com.anora.music

import android.content.Context
import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject

/** The Rust side (crates/mobile): commands go in as JSON and answers come back as JSON. */
object Core {
    init { System.loadLibrary("anora_mobile") }

    /** Player commands run one after another; pages load side by side. */
    val player = Executors.newSingleThreadExecutor().asCoroutineDispatcher()

    @JvmStatic external fun start(context: Context)
    @JvmStatic private external fun answer(request: String): String
    @JvmStatic external fun levels(out: FloatArray)

    /** The answer: a JSONObject, a JSONArray, or null when there is nothing to say. Throws what went wrong. */
    suspend fun call(cmd: String, vararg args: Pair<String, Any?>, on: CoroutineDispatcher = Dispatchers.IO): Any? = withContext(on) {
        val request = JSONObject().put("cmd", cmd)
        for ((name, value) in args) request.put(name, value)
        val reply = JSONObject(answer(request.toString()))
        reply.text("error")?.let { error(it) }
        reply.opt("ok").takeUnless { it == JSONObject.NULL }
    }

    /** A page that has to be there. */
    suspend fun page(cmd: String, vararg args: Pair<String, Any?>) = call(cmd, *args) as? JSONObject ?: error("Nothing came back")
}

// The JSON helpers: a missing field and a null one are the same.

fun JSONObject.text(name: String): String? = if (isNull(name)) null else optString(name)
fun JSONObject.str(name: String): String = text(name) ?: ""
fun JSONObject.number(name: String): Double? = if (isNull(name)) null else optDouble(name)
fun <T> JSONObject.list(name: String, read: (JSONObject) -> T): List<T> = optJSONArray(name).map(read)
fun <T> JSONArray?.map(read: (JSONObject) -> T): List<T> = if (this == null) emptyList() else List(length()) { read(getJSONObject(it)) }
fun json(items: List<JSONObject>) = JSONArray(items)

// The shared data types (crates/model, crates/state). Each keeps the JSON it came from, which goes back to Rust as it is.

class Ref(json: JSONObject) {
    val name = json.str("name")
    val id = json.text("id")
}

val List<Ref>.line: String
    get() = when (size) {
        0 -> ""
        1 -> this[0].name
        else -> dropLast(1).joinToString(", ") { it.name } + " & " + last().name
    }

class Track(val json: JSONObject) {
    val id = json.str("video_id")
    val title = json.str("title")
    val artists = json.list("artists", ::Ref)
    val album = json.optJSONObject("album")?.let(::Ref)
    val duration = json.number("duration_sec")
    val explicit = json.optBoolean("explicit")
    val thumbnail = json.text("thumbnail")
    val index = json.number("index")?.toInt()
    val artistLine = artists.line
    val playable = json.text("unavailable").let { it == null || it == "greyed" }

    fun with(name: String, value: Any?) = Track(JSONObject(json.toString()).put(name, value))
    override fun equals(other: Any?) = other is Track && other.id == id && other.thumbnail == thumbnail && other.title == title
    override fun hashCode() = id.hashCode()
}

class Item(val json: JSONObject) {
    val kind = json.str("kind")
    val id = json.str("id")
    val title = json.str("title")
    val subtitle = json.str("subtitle")
    val artists = json.list("artists", ::Ref)
    val thumbnail = json.text("thumbnail")
    val wide = json.optBoolean("wide")
    val explicit = json.optBoolean("explicit")
    val isArtist = kind == "artist"

    val track: Track? = if (kind != "song" && kind != "video") null else Track(
        JSONObject().put("video_id", id).put("title", title).put("artists", json.optJSONArray("artists") ?: JSONArray()).put("album", json.opt("album"))
            .put("duration_sec", json.opt("duration_sec")).put("explicit", explicit).put("thumbnail", json.opt("thumbnail")).put("video", kind == "video")
    )
    val route: Route? = when (kind) {
        "album" -> Route.Album(id)
        "playlist" -> Route.Playlist(id)
        "artist" -> Route.Artist(id)
        else -> null
    }

    /** The second line: who it is by, or what else there is to say. */
    val line = if (artists.isNotEmpty()) artists.line else subtitle.substringAfter(" • ")

    companion object {
        fun of(kind: String, id: String, title: String, subtitle: String, artists: JSONArray, thumbnail: String?) = Item(
            JSONObject().put("kind", kind).put("id", id).put("title", title).put("subtitle", subtitle)
                .put("artists", artists).put("thumbnail", thumbnail).put("wide", false).put("explicit", false)
        )
    }
}

/** Without what Anora can't open, such as podcast episodes. */
fun JSONObject.items(name: String) = list(name, ::Item).filter { it.route != null || it.track != null }

class Link(json: JSONObject) {
    val id = json.str("browse_id")
    val params = json.text("params")
}

class Shelf(json: JSONObject) {
    val title = json.str("title")
    val strapline = json.text("strapline")
    val layout = json.str("layout")
    val items = json.items("items")
    val seeAll = json.optJSONObject("see_all")?.let(::Link)
}

fun JSONObject.shelves(name: String = "shelves") = list(name, ::Shelf).filter { it.items.isNotEmpty() }

class Header(json: JSONObject) {
    val title = json.str("title")
    val subtitle = json.str("subtitle")
    val meta = json.str("meta")
    val description = json.text("description")
    val thumbnail = json.text("thumbnail")
    val artistsJson = json.optJSONArray("artists") ?: JSONArray()
    val artists = artistsJson.map(::Ref)
}

/** An album or a playlist: both are a header and songs. */
class ListPage(json: JSONObject, album: Boolean) {
    val id = json.str("id")
    val header = Header(json.getJSONObject("header"))
    val tracks = json.list("tracks", ::Track).map { if (album && it.thumbnail == null) it.with("thumbnail", header.thumbnail) else it }
    val more = json.shelves("more")
}

class ArtistPage(json: JSONObject) {
    val id = json.str("id")
    val name = json.str("name")
    val description = json.text("description")
    val hero = json.text("hero_image")
    val songs = json.list("top_songs", ::Track)
    val songsSeeAll = json.optJSONObject("top_songs_see_all")?.let(::Link)
    val shelves = json.shelves()
}

class BrowsePage(json: JSONObject) {
    val title = json.str("title")
    val shelves = json.shelves()
    val grid = json.items("grid")
    val tracks = json.list("tracks", ::Track)
}

class Category(json: JSONObject) {
    val title = json.str("title")
    val color = json.optLong("color").toInt()
    val link = Link(json.getJSONObject("link"))
}

class CategoryGroup(json: JSONObject) {
    val title = json.str("title")
    val categories = json.list("categories", ::Category)
}

class SearchResults(json: JSONObject) {
    val songs = json.items("songs")
    val artists = json.items("artists")
    val albums = json.items("albums")
    val playlists = json.items("playlists")
    val top = (json.items("top") + songs.take(6) + artists.take(2) + albums.take(4) + playlists.take(3)).distinctBy { it.id }
}

/** Where a queue came from; `kind` is one of `SourceType`'s names. */
class Source(val title: String, val kind: String, val id: String? = null) {
    constructor(json: JSONObject) : this(json.str("title"), json.str("kind"), json.text("id"))

    val json get() = JSONObject().put("title", title).put("kind", kind).put("id", id)
}

class QueueEntry(json: JSONObject) {
    val id = json.str("entry_id")
    val track = Track(json.getJSONObject("track"))
    val source = json.optJSONObject("source")?.let(::Source)
    /** The song that was tapped, when another took its place. */
    val picked = json.text("picked")
}

data class PlayerState(
    val status: String = "idle",
    val wantPlay: Boolean = false,
    val error: String? = null,
    val entryId: String? = null,
    val track: Track? = null,
    val duration: Double = 0.0,
    val shuffle: Boolean = false,
    val repeat: String = "off",
    val autoplay: Boolean = true,
    val revision: Int = 0,
    /** The computer this is the player of, if not the phone. */
    val device: String? = null,
    val volume: Float = 1f,
    val speed: Double = 1.0,
    /** The music just came to the phone and waits for the app to start it. */
    val resume: Boolean = false,
) {
    constructor(json: JSONObject) : this(
        json.str("status"), json.optBoolean("want_play"), json.text("error"), json.text("entry_id"),
        json.optJSONObject("track")?.let(::Track), json.number("duration") ?: 0.0,
        json.optBoolean("shuffle"), json.str("repeat"), json.optBoolean("autoplay"), json.optInt("revision"),
        json.text("device"), json.optDouble("volume", 1.0).toFloat(), json.optDouble("speed", 1.0), json.optBoolean("resume"),
    )
}

class LyricWord(json: JSONObject) {
    val start = json.optDouble("start")
    val end = json.optDouble("end")
    val text = json.str("text")
}

class LyricLine(json: JSONObject) {
    val start = json.optDouble("start")
    val end = json.number("end")
    val text = json.str("text")
    val words = json.list("words", ::LyricWord)
    /** What answers the line from behind, in brackets. */
    val background = json.optJSONObject("background")
    val adlib = background?.str("text")?.trim('(', ')', ' ').orEmpty()
    val adlibWords = background?.list("words", ::LyricWord).orEmpty()
    val trailing = json.optBoolean("trailing")
    /** The first line still lit while this one is sung: itself, unless singers overlap. */
    val litFrom = json.optInt("lit_from")
}

class Lyrics(json: JSONObject) {
    val label = json.str("label")
    val synced = json.optBoolean("synced")
    val lines = json.list("lines", ::LyricLine)
    /** The same lines in the listener's language, empty where there is nothing to add. */
    var translated by mutableStateOf(emptyList<String>())
}
