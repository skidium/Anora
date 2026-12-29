package com.anora.music.data

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import com.anora.music.auth.AuthStore
import com.anora.music.data.model.Song
import com.anora.music.data.spotify.LocalPlaylistStore
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Carries the YouTube sign-in and the playlists over from Anora 1.11 and older,
 * which kept them elsewhere. Only reads the old files, so nothing in them is lost.
 */
object OldAnora {
    private const val SERVICE = "app.anora.desktop/"
    private const val COOKIES = "google.cookies"
    // How the old app marked a value saved in pieces; the word is part of what is on the phone.
    private const val PIECES = "bitchord-chunked:"

    /** Before the session is read at startup. */
    fun bringSignIn(context: Context, auth: AuthStore) = once(context, "sign_in") {
        if (auth.cookie != null) return@once
        val vault = context.getSharedPreferences("vault", Context.MODE_PRIVATE)
        val login = JSONObject(joined(COOKIES) { name -> vault.getString(SERVICE + name, null)?.let(::unlock) } ?: return@once)
        auth.selectChannel(null, null, null, login.optInt("authUser").toString())
        auth.cookie = login.getString("cookie")
    }

    /** After [LocalPlaylistStore.init]. */
    fun bringPlaylists(context: Context) = once(context, "playlists") {
        val file = context.filesDir.resolve("Anora/library.db")
        if (!file.exists()) return@once
        SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.OPEN_READWRITE).use { db ->
            db.rawQuery("SELECT id, name FROM anora_playlists ORDER BY id", null).use { lists ->
                while (lists.moveToNext()) {
                    val songs = mutableListOf<Song>()
                    db.rawQuery("SELECT track FROM anora_playlist_tracks WHERE playlist_id = ? ORDER BY id", arrayOf(lists.getString(0))).use {
                        while (it.moveToNext()) song(it.getString(0))?.let(songs::add)
                    }
                    LocalPlaylistStore.savePlaylist(lists.getString(1), songs, id = "old_anora_${lists.getLong(0)}")
                }
            }
        }
    }

    /** A value too long for one entry names its pieces: `<n>`, or `<name>:<n>`. */
    internal fun joined(key: String, read: (String) -> String?): String? {
        val head = read(key) ?: return null
        if (!head.startsWith(PIECES)) return head
        val rest = head.removePrefix(PIECES)
        val prefix = rest.substringBeforeLast(':', "").let { if (it.isEmpty()) "$key#" else "$key#$it." }
        val count = rest.substringAfterLast(':').toIntOrNull() ?: return null
        return (0 until count).map { read(prefix + it) ?: return null }.joinToString("")
    }

    /** shortcut: songs from the phone's files or Navidrome are left out, their ids mean nothing here; match them by name if anyone misses them. */
    internal fun song(json: String): Song? {
        val track = JSONObject(json)
        val id = track.getString("video_id")
        if (!Regex("[\\w-]{11}").matches(id)) return null
        fun JSONObject.text(key: String) = if (isNull(key)) null else optString(key).ifBlank { null }
        val artists = track.getJSONArray("artists").let { list -> (0 until list.length()).map(list::getJSONObject) }
        val album = track.optJSONObject("album")
        val seconds = track.optInt("duration_sec")
        return Song(
            videoId = id,
            title = track.getString("title"),
            artist = artists.joinToString(", ") { it.getString("name") },
            thumbnailUrl = track.text("thumbnail"),
            durationText = if (seconds > 0) "%d:%02d".format(java.util.Locale.ROOT, seconds / 60, seconds % 60) else null,
            artistId = artists.firstOrNull()?.text("id")?.takeIf { it.startsWith("UC") },
            albumId = album?.text("id"),
            albumName = album?.text("name"),
            isVideo = track.optBoolean("video"),
        )
    }

    private fun unlock(value: String): String {
        val bytes = Base64.decode(value, Base64.NO_WRAP)
        val key = KeyStore.getInstance("AndroidKeyStore").run { load(null); getKey("anora", null) as SecretKey }
        val cipher = Cipher.getInstance("${KeyProperties.KEY_ALGORITHM_AES}/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
        return String(cipher.doFinal(bytes, 12, bytes.size - 12))
    }

    /** A failure is not tried again: the old files stay, and the app has to open. */
    private fun once(context: Context, what: String, work: () -> Unit) {
        val done = context.getSharedPreferences("anora_old_app", Context.MODE_PRIVATE)
        if (done.getBoolean(what, false)) return
        runCatching(work).onFailure { Log.w("Anora", "couldn't bring over $what: ${it.javaClass.simpleName}") }
        done.edit().putBoolean(what, true).apply()
    }
}
