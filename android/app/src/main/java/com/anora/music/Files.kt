package com.anora.music

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

/** A song on its way to the phone. */
class Coming(json: JSONObject) {
    val track = Track(json.getJSONObject("track"))
    private val progress = json.getJSONObject("progress")
    val failed = progress.str("state") == "failed"
    val text = when (progress.str("state")) { "waiting" -> "Waiting"; "failed" -> progress.text("detail") ?: "Couldn't download"; else -> "Downloading" }
}

/** The songs on the phone: those downloaded with Anora, and those in the folders the listener chose. */
object Files {
    var downloads by mutableStateOf(emptyList<Track>()); private set
    var files by mutableStateOf(emptyList<Track>()); private set
    var coming by mutableStateOf(emptyList<Coming>()); private set
    var scanning by mutableStateOf(false); private set

    suspend fun load() {
        val list = runCatching { Core.call("songs") as JSONObject }.getOrNull() ?: return
        downloads = list.list("downloads", ::Track)
        files = list.list("files", ::Track)
        coming = list.list("coming", ::Coming)
        scanning = list.optBoolean("scanning")
    }

    fun saved(id: String) = downloads.firstOrNull { it.id == id }
    fun scan() = act { Core.call("scan") }

    // shortcut: a download runs on while Anora is open or playing; give it a service of its own if long lists stop halfway
    fun download(tracks: List<Track>) {
        val new = tracks.filter { it.playable && it.id.isVideo && saved(it.id) == null }
        if (new.isEmpty()) return Card.say("Nothing to Download", "These songs are already on this phone, or can't be downloaded.")
        if (Settings.wifiDownloads && !freeNetwork(Player.context)) Card.ask("You're Not on Wi-Fi", "Download with mobile data this time?", "Download") { start(new) } else start(new)
    }

    /** A song added to the library, when the listener wants those kept on the phone. */
    fun downloadSaved(track: Track) {
        if (track.playable && track.id.isVideo && saved(track.id) == null && (!Settings.wifiDownloads || freeNetwork(Player.context))) start(listOf(track))
    }

    private fun start(tracks: List<Track>) = act { Core.call("download", "tracks" to json(tracks.map { Settings.edited(it).json })) }

    fun cancel(id: String) = act { Core.call("cancel_download", "id" to id) }
    fun delete(track: Track) = act { track.json.text("local_path")?.let { Core.call("delete_song", "path" to it) } }
}

/** Does it, and says what went wrong. */
fun act(run: suspend () -> Unit) {
    app.launch {
        try {
            run()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Card.say("That Didn't Work", e.message ?: "Something went wrong.")
        }
    }
}

/** A song on YouTube, not one of the phone's own files or another service's. */
val String.isVideo get() = length == 11 && ':' !in this
