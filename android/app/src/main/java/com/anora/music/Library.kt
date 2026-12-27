package com.anora.music

import android.util.AtomicFile
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.util.concurrent.Executors
import org.json.JSONObject

/** What the listener saved and played, kept in one file on the phone. */
object Library {
    var songs by mutableStateOf(emptyList<Track>()); private set
    /** Newest first. */
    var items by mutableStateOf(emptyList<Item>()); private set
    var recent by mutableStateOf(emptyList<Track>()); private set

    private lateinit var file: File
    /** One write after another, away from the screen's thread. */
    private val disk = Executors.newSingleThreadExecutor()

    fun open(folder: File) {
        file = File(folder, "library.json")
        // AtomicFile's backup is there when a write was cut short.
        val atomic = AtomicFile(file)
        val text = try { atomic.readFully().decodeToString() } catch (_: java.io.FileNotFoundException) { return }
        try {
            val saved = JSONObject(text)
            songs = saved.list("songs", ::Track)
            items = saved.list("items", ::Item)
            recent = saved.list("recent", ::Track)
        } catch (e: org.json.JSONException) {
            // Never write over a library that can't be read: set it aside.
            Log.e("Anora", "library not read", e)
            file.renameTo(File(folder, "library.json.${System.currentTimeMillis() / 1000}.bad"))
        }
    }

    fun items(kind: String) = items.filter { it.kind == kind }
    fun has(track: Track) = songs.any { it.id == track.id }
    fun has(id: String) = items.any { it.id == id }

    fun toggle(track: Track) {
        songs = if (has(track)) songs.filter { it.id != track.id } else listOf(track) + songs
        save()
        if (track.id.isVideo) act { Core.call("like", "id" to track.id, "liked" to has(track)) }
        // The star in the notification.
        Player.onChange?.invoke()
    }

    fun toggle(item: Item) {
        items = if (has(item.id)) items.filter { it.id != item.id } else listOf(item) + items
        save()
    }

    fun played(track: Track) {
        recent = (listOf(track) + recent.filter { it.id != track.id }).take(50)
        save()
    }

    private fun save() {
        val songs = songs.map { it.json }
        val items = items.map { it.json }
        val recent = recent.map { it.json }
        disk.execute {
            val atomic = AtomicFile(file)
            var out: java.io.FileOutputStream? = null
            try {
                val saved = JSONObject().put("songs", json(songs)).put("items", json(items)).put("recent", json(recent))
                out = atomic.startWrite()
                out.write(saved.toString().toByteArray())
                atomic.finishWrite(out)
            } catch (e: java.io.IOException) {
                atomic.failWrite(out)
                Log.e("Anora", "library not saved", e)
            }
        }
    }
}
