package com.anora.music

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject

/** The playlists made in Anora. Their ids start with "own:". */
object Playlists {
    class Own(json: JSONObject) {
        val id = json.str("id")
        val name = json.str("name")
        val count = json.optInt("count")
        val thumbnail = json.text("thumbnail")
    }

    var all by mutableStateOf(emptyList<Own>()); private set

    suspend fun load() { all = (Core.call("own_playlists") as? JSONArray).map(::Own) }

    fun create(tracks: List<Track> = emptyList(), name: String = "") = Card.type("New Playlist", listOf("Name" to name), "Create") { (typed) ->
        act { Core.call("save_playlist", "name" to typed, "tracks" to json(tracks.map { it.json })); load() }
    }

    fun rename(id: String, name: String) = Card.type("Rename Playlist", listOf("Name" to name), "Save") { (typed) ->
        act { Core.call("save_playlist", "id" to id, "name" to typed); changed(id) }
    }

    fun delete(id: String, name: String) = Card.ask("Delete “$name”?", "Its songs stay in your library. This can't be undone.", "Delete") {
        act { Core.call("delete_playlist", "id" to id); Settings.pinned.firstOrNull { it.id == id }?.let(Settings::pin); if ((Nav.stack.lastOrNull()?.route as? Route.Playlist)?.id == id) Nav.back(); load() }
    }

    fun add(id: String, tracks: List<Track>) = act {
        Core.call("add_to_playlist", "id" to id, "tracks" to json(tracks.map { it.json }))
        changed(id)
    }

    fun remove(id: String, track: Track) = act {
        val page = Core.page("playlist", "id" to id)
        Core.call("save_playlist", "id" to id, "tracks" to json(page.list("tracks", ::Track).filter { it.id != track.id }.map { it.json }))
        changed(id)
    }

    /** The menu's part: which playlist the songs go to. */
    fun choices(tracks: List<Track>) = listOf(Choice("New Playlist…", "lucide-plus") { create(tracks) }) + all.map { Choice(it.name) { add(it.id, tracks) } }

    private suspend fun changed(id: String) {
        for (stack in Nav.stacks.values) for (entry in stack) if ((entry.route as? Route.Playlist)?.id == id) entry.list.reset()
        load()
    }
}
