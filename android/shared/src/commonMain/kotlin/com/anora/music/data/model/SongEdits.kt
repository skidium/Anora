package com.anora.music.data.model

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.serialization.Serializable

/** The names a listener gave a song, and the ones it came with. */
@Serializable
data class SongEdit(
    val title: String,
    val artist: String,
    val album: String?,
    val originalTitle: String,
    val originalArtist: String,
    val originalAlbum: String?,
)

/** Every edited song by its id. Saved by the app's settings. */
object SongEdits {
    val all = MutableStateFlow<Map<String, SongEdit>>(emptyMap())
}

/** This song under the listener's own names, where they gave it any. */
fun Song.edited(edits: Map<String, SongEdit> = SongEdits.all.value): Song {
    val edit = edits[videoId] ?: return this
    return copy(
        title = edit.title,
        artist = edit.artist,
        albumName = edit.album,
        artists = if (edit.artist == edit.originalArtist) artists else emptyList(),
    )
}

/** This song under the names it came with, which is what a stream is matched on. */
fun Song.unedited(edits: Map<String, SongEdit> = SongEdits.all.value): Song {
    val edit = edits[videoId] ?: return this
    return copy(title = edit.originalTitle, artist = edit.originalArtist, albumName = edit.originalAlbum)
}
