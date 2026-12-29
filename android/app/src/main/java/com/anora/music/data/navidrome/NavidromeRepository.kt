package com.anora.music.data.navidrome

import com.anora.music.connect.formatDuration
import com.anora.music.data.Http
import com.anora.music.data.LocalGroup
import com.anora.music.data.model.BrowseType
import com.anora.music.data.model.PlaybackSourceType
import com.anora.music.data.model.Song
import com.anora.music.data.sources.cleartextPermitted
import com.anora.music.data.sources.isLocalNetworkHost
import java.io.IOException
import java.security.SecureRandom
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request

/** The listener's own Navidrome server: its songs and playlists. */
object NavidromeRepository {
    const val BROWSE_ID = "local:navidrome"
    const val PLAYLIST_PREFIX = "local:navidrome-playlist:"
    private const val ID_PREFIX = "navidrome:"
    private const val PAGE = 500

    private class WrongLogin : IOException("The username or password is wrong")

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Signs in, trying each address [typed] could mean. Nothing is saved here. */
    suspend fun login(typed: String, user: String, password: String): Result<NavidromeLogin> = runCatching {
        val salt = ByteArray(8).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
        val token = NavidromeAuth.token(password, salt)
        var failure: IOException? = null
        for (address in addresses(typed)) {
            if (!address.isHttps && !isHomeName(address.host) && !cleartextPermitted(address.toString())) {
                throw IOException("That server is on the internet, so its address has to start with https://")
            }
            val login = NavidromeLogin(address.toString().trimEnd('/'), user, token, salt)
            try {
                fetch(NavidromeAuth.sign("${login.server}/rest/ping.view".toHttpUrl(), login))
                return@runCatching login
            } catch (e: WrongLogin) {
                throw e
            } catch (e: IOException) {
                if (failure == null) failure = e
            }
        }
        throw failure ?: IOException("Enter your server's address")
    }

    suspend fun testConnection(): Result<Unit> = runCatching { call("ping"); Unit }

    suspend fun getSongs(): List<Song> = buildList {
        do {
            val page = call(
                "search3", "query" to "", "artistCount" to "0", "albumCount" to "0",
                "songCount" to "$PAGE", "songOffset" to "$size",
            ).obj("searchResult3").list("song")
            page.mapNotNullTo(this) { song(it, server()) }
        } while (page.size == PAGE)
    }

    suspend fun getPlaylists(): List<LocalGroup> =
        call("getPlaylists").obj("playlists").list("playlist").mapNotNull { list ->
            val id = list.text("id") ?: return@mapNotNull null
            LocalGroup(
                browseId = PLAYLIST_PREFIX + id,
                title = list.text("name").orEmpty(),
                subtitle = (list.text("songCount") ?: "0").let { if (it == "1") "1 song" else "$it songs" },
                thumbnailUrl = cover(list, server()),
                type = BrowseType.PLAYLIST,
                songs = emptyList(),
            )
        }

    suspend fun getPlaylist(browseId: String): List<Song> =
        call("getPlaylist", "id" to browseId.removePrefix(PLAYLIST_PREFIX))
            .obj("playlist").list("entry").mapNotNull { song(it, server()) }

    /** Counts a play on the server; anything that isn't a Navidrome song is ignored. */
    fun played(videoId: String) {
        if (!videoId.startsWith(ID_PREFIX)) return
        scope.launch {
            runCatching { call("scrobble", "id" to videoId.removePrefix(ID_PREFIX), "submission" to "true") }
        }
    }

    /**
     * The addresses [typed] could mean, best first. A home address without a
     * scheme tries http before https, since that is how Navidrome starts out.
     */
    internal fun addresses(typed: String): List<HttpUrl> {
        val base = typed.trim().trimEnd('/').substringBefore("/app/").removeSuffix("/app")
        if (base.isEmpty()) return emptyList()
        if ("://" in base) {
            return listOf(base.toHttpUrlOrNull() ?: throw IOException("The address starts with http:// or https://"))
        }
        val https = "https://$base".toHttpUrlOrNull() ?: throw IOException("That address isn't right")
        if (!isHomeName(https.host) && !isLocalNetworkHost(https.host)) return listOf(https)
        return listOf("http://$base".toHttpUrl(), https)
    }

    /** Names such as `my-pc` or `nas.lan`, which only a home network can answer. */
    private fun isHomeName(host: String): Boolean =
        host.none { it == '.' || it == ':' } || host.endsWith(".lan")

    internal fun reply(text: String): JsonObject {
        val response = runCatching { (Json.parseToJsonElement(text) as JsonObject)["subsonic-response"] as JsonObject }
            .getOrElse { throw IOException("That address isn't a Navidrome server") }
        val error = response["error"] as? JsonObject ?: return response
        if (error.text("code") == "40") throw WrongLogin()
        throw IOException("Navidrome: ${error.text("message") ?: "it refused the request"}")
    }

    internal fun song(json: JsonObject, server: String): Song? {
        val id = json.text("id") ?: return null
        val artists = json.list("artists").mapNotNull { it.text("name") }
        return Song(
            videoId = ID_PREFIX + id,
            title = json.text("title") ?: return null,
            artist = artists.joinToString(", ").ifEmpty { json.text("artist").orEmpty() },
            thumbnailUrl = cover(json, server),
            durationText = json.text("duration")?.toLongOrNull()?.let { formatDuration(it * 1000) },
            albumName = json.text("album"),
            trackNumber = json.text("track")?.toIntOrNull(),
            isExplicit = json.text("explicitStatus") == "explicit",
            localUri = address(server, "stream", "id" to id, "format" to "raw").toString(),
            playbackSource = "Navidrome",
            playbackSourceType = PlaybackSourceType.BROWSE,
            playbackSourceId = BROWSE_ID,
        )
    }

    private fun cover(json: JsonObject, server: String): String? =
        json.text("coverArt")?.let { address(server, "getCoverArt", "id" to it, "size" to "800").toString() }

    private fun server(): String =
        NavidromeAuth.login?.server ?: throw IOException("Connect your Navidrome server under Sources")

    private fun address(server: String, method: String, vararg query: Pair<String, String>): HttpUrl =
        "$server/rest/$method.view".toHttpUrl().newBuilder()
            .apply { query.forEach { (name, value) -> addQueryParameter(name, value) } }
            .build()

    /** The app's client adds the sign-in to anything aimed at the saved server. */
    private suspend fun call(method: String, vararg query: Pair<String, String>): JsonObject =
        fetch(address(server(), method, *query))

    private suspend fun fetch(url: HttpUrl): JsonObject = withContext(Dispatchers.IO) {
        val text = try {
            Http.client.newCall(Request.Builder().url(url).build()).execute().use { it.body?.string().orEmpty() }
        } catch (_: IOException) {
            throw IOException(
                "Anora couldn’t reach your Navidrome server. Check that it is on, and its address. " +
                    "On a Windows computer its firewall may be blocking other devices.",
            )
        }
        reply(text)
    }

    private fun JsonObject.text(key: String): String? =
        (get(key) as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }

    private fun JsonObject.obj(key: String): JsonObject = get(key) as? JsonObject ?: JsonObject(emptyMap())

    private fun JsonObject.list(key: String): List<JsonObject> =
        (get(key) as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
}
