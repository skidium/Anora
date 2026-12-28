package com.anora.music

import android.Manifest
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.Calendar
import org.json.JSONArray
import org.json.JSONObject

private val edge = Modifier.padding(horizontal = 20.dp)

@Composable
fun DownloadsBody() {
    LaunchedEffect(Unit) { Files.load() }
    val coming = Files.coming
    val songs = Files.downloads
    if (coming.isEmpty() && songs.isEmpty()) return Empty("No Downloads", "Hold a song and choose Download to keep it on this phone.")
    val source = Source("Downloads", "library")
    DetailList {
        title("Downloads")
        items(coming.size, { "coming ${coming[it].track.id}" }) { i ->
            val one = coming[i]
            Row(edge.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Cover(one.track.thumbnail, 48.dp, 6.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text(one.track.title, 17)
                    Text(one.text, 13, color = if (one.failed) Ink.accent else Ink.secondary, lines = 3)
                }
                if (!one.failed) Spinner(20.dp, Ink.secondary)
                else Text("Retry", 15, Modifier.tap { Files.download(listOf(one.track)) }.padding(6.dp), color = Ink.accent)
                Box(Modifier.size(36.dp).tap(label = "Cancel") { Files.cancel(one.track.id) }, Alignment.Center) { Icon("lucide-x", 18.dp, Ink.secondary) }
            }
        }
        if (songs.isNotEmpty()) item("play") { PlayButtons(songs, source, edge.padding(vertical = 10.dp)) }
        tracks(songs, source)
    }
}

/** The folder behind a pick, as a path: songs are read straight from it. */
fun folderPath(id: String, main: String): String? {
    if (':' !in id) return null
    val (disk, inside) = id.split(':', limit = 2)
    val root = if (disk == "primary") main else if (Regex("[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}").matches(disk)) "/storage/$disk" else return null
    return if (inside.isEmpty()) root else "$root/$inside"
}

@Composable
fun LocalFilesBody() {
    LaunchedEffect(Unit) { Files.load() }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri: Uri? ->
        val path = uri?.let { runCatching { folderPath(DocumentsContract.getTreeDocumentId(it), Environment.getExternalStorageDirectory().path) }.getOrNull() }
        if (path != null) Settings.folders = (Settings.folders + path).distinct()
        else if (uri != null) Card.say("Can't Use This Folder", "Choose a folder on the phone itself or on its memory card.")
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes ->
        if (yes) choose.launch(null) else Card.say("Anora Can't See Your Music", "Allow music and audio for Anora in the phone's settings, then try again.")
    }
    val songs = Files.files
    val source = Source("Local Files", "library")
    DetailList {
        title("Local Files")
        item("folders") {
            Group("Music Folders") {
                for (folder in Settings.folders) Row(File(folder).name, folder, icon = "lucide-folder") {
                    Box(Modifier.size(36.dp).tap(label = "Remove") { Settings.folders = Settings.folders - folder }, Alignment.Center) { Icon("lucide-x", 18.dp, Ink.secondary) }
                }
                Row("Add Folder", color = Ink.accent, icon = "lucide-plus", onTap = { ask.launch(if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE) })
                if (Settings.folders.isNotEmpty()) {
                    Row("Scan Again", color = Ink.accent, icon = "lucide-search", onTap = { Files.scan() }) { if (Files.scanning) Spinner(18.dp, Ink.secondary) }
                    Pick("Sort By", Settings.localSort, listOf("artist" to "Artist", "title" to "Title", "album" to "Album", "newest" to "Newest", "oldest" to "Oldest")) { Settings.localSort = it }
                }
            }
        }
        if (songs.isNotEmpty()) item("play") { PlayButtons(songs, source, edge.padding(bottom = 10.dp)) }
        else if (Settings.folders.isNotEmpty() && !Files.scanning) item("none") { Text("No songs found in these folders.", 15, edge, color = Ink.secondary) }
        tracks(songs, source)
    }
}

/** The songs the computer shares while Start Sharing is on there. */
@Composable
fun SharedBody() {
    val shared = remember { Loader { (Core.call("shared") as? JSONArray).map(::Track) } }
    Loaded(shared) { songs ->
        if (songs.isEmpty()) return@Loaded Empty("No Songs", "On This Computer has no songs yet. Add a folder there first.")
        val source = Source("Shared Files", "library")
        DetailList {
            title("Shared Files")
            item("play") { PlayButtons(songs, source, edge.padding(bottom = 10.dp)) }
            tracks(songs, source)
        }
    }
}

class History {
    val page = Loader { (Core.call("history") as? JSONArray).map(::Track) }
}

@Composable
fun HistoryBody() {
    val history = remember { History() }
    Loaded(history.page) { songs ->
        if (songs.isEmpty()) return@Loaded Empty("Nothing Played Yet", "Songs you play show up here.")
        DetailList {
            title("Listening History")
            item("clear") {
                Text("Clear History", 17, Modifier.tap { Card.ask("Clear Listening History?", "Your Wrapped is made from it and starts over too. This can't be undone.", "Clear") { act { Core.call("clear_history"); history.page.reset() } } }.then(edge).padding(bottom = 10.dp), color = Ink.accent)
            }
            tracks(songs, Source("Listening History", "library"))
        }
    }
}

class Wrapped(json: JSONObject) {
    class Top(json: JSONObject) {
        val name = json.str("name")
        val id = json.text("id")
        val artist = json.text("artist")
        val plays = json.optInt("plays")
        val thumbnail = json.text("thumbnail")
    }

    val plays = json.optInt("plays")
    val minutes = json.optInt("minutes")
    val songs = json.optInt("songs")
    val artists = json.optInt("artists")
    val streak = json.optInt("streak")
    val month = json.getJSONArray("months").let { all -> (0 until all.length()).maxByOrNull { all.optInt(it) } ?: 0 }
    val topSongs = json.list("top_songs", ::Track)
    val topArtists = json.list("top_artists", ::Top)
    val topAlbums = json.list("top_albums", ::Top)
}

@Composable
fun WrappedBody() {
    var year by remember { mutableIntStateOf(Calendar.getInstance().get(Calendar.YEAR)) }
    val loader = remember(year) { Loader { Wrapped(Core.page("wrapped", "year" to year)) } }
    Loaded(loader) { wrapped ->
        val source = Source("Wrapped $year", "library")
        DetailList {
            title("Wrapped")
            item("year") {
                Row(edge.fillMaxWidth().padding(bottom = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    RoundButton("lucide-chevron-left", "Year Before") { year-- }
                    Text("$year", 22, weight = Bold)
                    if (year < Calendar.getInstance().get(Calendar.YEAR)) RoundButton("lucide-chevron-right", "Year After") { year++ }
                }
            }
            if (wrapped.plays == 0) return@DetailList item("none") { Text("Nothing was played on this phone in $year.", 15, edge, color = Ink.secondary, lines = 2) }
            item("numbers") {
                Group {
                    Row("Plays", value = "%,d".format(wrapped.plays))
                    Row("Estimated Minutes", value = "%,d".format(wrapped.minutes))
                    Row("Songs", value = "%,d".format(wrapped.songs))
                    Row("Artists", value = "%,d".format(wrapped.artists))
                    Row("Longest Streak", value = if (wrapped.streak == 1) "1 day" else "${wrapped.streak} days")
                    Row("Biggest Month", value = java.text.DateFormatSymbols().months[wrapped.month].replaceFirstChar(Char::uppercase))
                }
            }
            tops("Top Artists", wrapped.topArtists, true) { Nav.open(Route.Artist(it.id ?: "name:${it.name}")) }
            item("songs") { Text("Top Songs", 22, edge.padding(top = 20.dp, bottom = 10.dp), Bold) }
            tracks(wrapped.topSongs, source)
            tops("Top Albums", wrapped.topAlbums, false) { top -> top.id?.let { Nav.open(Route.Album(it)) } }
            item("save") {
                Capsule("Save Top Songs as Playlist", edge.fillMaxWidth().padding(top = 24.dp)) {
                    act { Core.call("save_playlist", "name" to "Wrapped $year", "tracks" to json(wrapped.topSongs.take(50).map { it.json })); Playlists.load(); Card.say("Playlist Saved", "“Wrapped $year” is in Anora Playlists.") }
                }
            }
        }
    }
}

private fun LazyListScope.tops(title: String, tops: List<Wrapped.Top>, round: Boolean, open: (Wrapped.Top) -> Unit) {
    if (tops.isEmpty()) return
    item(title) { Text(title, 22, edge.padding(top = 20.dp, bottom = 10.dp), Bold) }
    items(tops.size, { "$title $it" }) { i ->
        val top = tops[i]
        Column(edge.tap { open(top) }) {
            Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Cover(top.thumbnail, 48.dp, 6.dp, round = round)
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text(top.name, 17)
                    Text(listOfNotNull(top.artist, if (top.plays == 1) "1 play" else "${top.plays} plays").joinToString(" · "), 13, color = Ink.secondary)
                }
            }
            Divider(60.dp)
        }
    }
}

@Composable
fun OwnPlaylistsBody() {
    LaunchedEffect(Unit) { act { Playlists.load() } }
    val all = Playlists.all
    if (all.isEmpty()) return Empty("No Playlists", "Tap + to make one.")
    DetailList {
        title("Anora Playlists")
        items(all.size, { all[it].id }) { i ->
            val one = all[i]
            Column(edge.tap { Nav.open(Route.Playlist(one.id)) }) {
                Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    if (one.thumbnail == null) Box(Modifier.size(64.dp).background(Ink.fill, RoundedCornerShape(8.dp)), Alignment.Center) { Icon("lucide-list-music", 26.dp, Ink.tertiary) }
                    else Cover(one.thumbnail, 64.dp, 8.dp)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Text(one.name, 17)
                        Text(if (one.count == 1) "1 song" else "${one.count} songs", 13, color = Ink.secondary)
                    }
                    Icon("lucide-chevron-right", 18.dp, Ink.tertiary)
                }
                Divider(78.dp)
            }
        }
    }
}

@Composable
fun AccountPlaylistsBody(entry: Entry, service: Service) = Loaded(entry.saved) { items ->
    if (items.isEmpty()) return@Loaded Empty("No Playlists", "Your ${service.title} account has no playlists, or it isn't signed in. You sign in from Settings.")
    DetailList {
        title("${service.title} Playlists")
        grid(items)
    }
}
