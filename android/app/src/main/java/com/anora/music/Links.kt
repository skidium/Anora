package com.anora.music

import android.content.Intent

/** What a YouTube address leads to: a song, playlist, album or artist, with its id. */
fun linked(text: String): Pair<String, String>? {
    val (host, path, query) = Regex("""https?://([\w.]+)/([^\s?#]*)\??([^\s#]*)""").find(text)?.destructured ?: return null
    fun value(name: String) = query.split('&').firstOrNull { it.startsWith("$name=") }?.substringAfter('=')
    val parts = path.split('/')
    val (kind, id) = when {
        host == "youtu.be" -> "song" to parts[0]
        host != "youtube.com" && !host.endsWith(".youtube.com") -> return null
        path == "watch" -> "song" to value("v")
        path == "playlist" -> "playlist" to value("list")
        parts[0] == "shorts" -> "song" to parts.getOrNull(1)
        parts[0] == "channel" -> "artist" to parts.getOrNull(1)
        parts[0] == "browse" -> parts.getOrNull(1).let { (if (it?.startsWith("MPRE") == true) "album" else if (it?.startsWith("UC") == true) "artist" else "playlist") to it }
        else -> return null
    }
    if (id == null || !Regex("[\\w-]+").matches(id) || kind == "song" && id.length != 11) return null
    return kind to id
}

/** A link shared to Anora, or tapped somewhere else. */
fun openLink(intent: Intent?) {
    val text = when (intent?.action) {
        Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
        Intent.ACTION_VIEW -> intent.dataString
        else -> null
    } ?: return
    val (kind, id) = linked(text) ?: run { Player.problem = "Anora can only open YouTube and YouTube Music links."; return }
    when (kind) {
        "playlist" -> Nav.open(Route.Playlist(id))
        "album" -> Nav.open(Route.Album(id))
        "artist" -> Nav.open(Route.Artist(id))
        else -> act {
            val track = Track(Core.page("track", "id" to id))
            Player.play(track, Source("Shared Link", "search"))
            Nav.player = true
        }
    }
}
