package com.anora.music

import android.content.Context
import android.net.Uri
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject

/** The library, Anora's own playlists and the settings in one file. Sign-ins and downloaded songs stay out of it. */
object Backup {
    fun save(context: Context, to: Uri) = act {
        Playlists.load()
        val playlists = Playlists.all.map { JSONObject().put("name", it.name).put("tracks", Core.page("playlist", "id" to it.id).getJSONArray("tracks")) }
        val all = JSONObject().put("anora", 1).put("settings", Settings.saved()).put("library", Library.saved()).put("playlists", json(playlists))
        withContext(Dispatchers.IO) {
            (context.contentResolver.openOutputStream(to, "wt") ?: throw IOException("The file can't be written.")).use { it.write(all.toString().toByteArray()) }
        }
        Card.say("Backup Saved", "${Library.songs.size} songs, ${Library.items.size} albums, artists and playlists, ${playlists.size} playlists of your own and your settings.")
    }

    fun restore(context: Context, from: Uri) = act {
        val all = withContext(Dispatchers.IO) {
            val text = (context.contentResolver.openInputStream(from) ?: throw IOException("The file can't be read.")).use { it.readBytes().decodeToString() }
            try { JSONObject(text).takeIf { it.optInt("anora") == 1 } } catch (_: JSONException) { null }
        } ?: throw IOException("This isn't a backup from Anora.")
        Card.ask("Restore This Backup?", "What's in it is added to your library. Your settings are replaced.", "Restore") {
            act {
                all.optJSONObject("library")?.let(Library::add)
                Playlists.load()
                for (list in all.list("playlists") { it }) {
                    val name = list.str("name")
                    if (Playlists.all.none { it.name == name }) Core.call("save_playlist", "name" to name, "tracks" to list.getJSONArray("tracks"))
                }
                Playlists.load()
                all.optJSONObject("settings")?.let { Settings.restore(it) }
                Card.say("Backup Restored", "Your library and settings are back. Sign in to your accounts again if you need them.")
            }
        }
    }
}
