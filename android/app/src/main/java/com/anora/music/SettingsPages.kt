package com.anora.music

import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private fun named(tag: String) = Locale.forLanguageTag(tag).let { it.getDisplayName(it).replaceFirstChar(Char::uppercase) }

@Composable
fun SettingsBody() {
    LaunchedEffect(Unit) { Accounts.load() }
    val languageNames = remember { listOf("" to "Same as Phone") + languages.split(' ').map { it to named(it) }.sortedBy { it.second.lowercase() } }
    val regionNames = remember { listOf("" to "Same as Phone") + regions.split(' ').map { it to Locale("", it).displayCountry }.sortedBy { it.second } }
    val context = LocalContext.current
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { if (it != null) Backup.save(context, it) }
    val restore = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) Backup.restore(context, it) }
    DetailList {
        title("Settings")
        item("anora") {
            val new = Updates.ready
            Group {
                if (new == null) Row("Check for Updates", value = Updates.current(context), onTap = { act { Updates.check(context); if (Updates.ready == null) Card.say("You're Up to Date", "Anora ${Updates.current(context)} is the newest version.") } })
                else if (Updates.progress >= 0) Row("Downloading Anora ${new.version}", value = "${Updates.progress}%")
                else Row("Update to Anora ${new.version}", "You have ${Updates.current(context)}", color = Ink.accent, icon = "lucide-download", onTap = { Updates.install(context) })
                Row("Discord", "Report bugs, ask for features and hear about new versions", icon = "brand-si-discord", arrow = true, onTap = { browse(context, DISCORD) })
            }
        }
        item("accounts") {
            Group("Accounts") {
                for (service in Service.entries) {
                    val account = Accounts.all[service]
                    Row(service.title, when { account == null -> service.about; account.expired -> "The sign-in has ended. Sign in again."; else -> account.name.ifEmpty { "Signed in" } }, icon = service.icon, arrow = true, onTap = {
                        Nav.open(Route.Account(service))
                    })
                }
            }
        }
        item("look") {
            Group("General", "The language and region decide what YouTube Music suggests.") {
                Pick("Theme", Settings.theme, listOf("system" to "Same as Phone", "light" to "Light", "dark" to "Dark")) { Settings.theme = it }
                Pick("Language", Settings.language, languageNames) { Settings.language = it }
                Pick("Region", Settings.region, regionNames) { Settings.region = it }
                Pick("Moving Album Covers", Settings.moving, listOf("wifi" to "On Wi-Fi", "on" to "Always", "off" to "Off"), "Some albums have one. Each is about 5 MB, loaded once.") { Settings.moving = it }
                Switch("Keep Screen On", Settings.keepOn, "While the player is open.") { Settings.keepOn = it }
                Switch("Hide Explicit Content", Settings.hideExplicit) { Settings.hideExplicit = it }
                Pick(
                    "Artist Photos", Settings.artistArt,
                    listOf("apple-music" to "Apple Music", "spotify" to "Spotify", "you-tube-music" to "YouTube Music", "deezer" to "Deezer", "yandex-music" to "Yandex Music"),
                    if (Settings.artistArt == "spotify" && Accounts.all[Service.Spotify] == null) "Sign in to Spotify for these." else null,
                ) { Settings.artistArt = it; for (stack in Nav.stacks.values) for (entry in stack) entry.artist.reset() }
            }
        }
        item("playback") {
            Group("Playback") {
                Switch("Normalize Volume", Settings.normalize) { Settings.normalize = it }
                Switch("Skip Silence", Settings.skipSilence) { Settings.skipSilence = it }
                Switch("Keep Pitch", Settings.keepPitch, "Voices sound the same at any speed.") { Settings.keepPitch = it }
                Slide("Speed", Settings.speed, 0.5f..2f, 0.05f, { "%.2f×".format(it) }) { Settings.speed = it }
                Switch("Automix", Settings.automix, "Blends songs into each other on the beat.") { Settings.automix = it }
                if (Settings.automix) Pick("Blend Bars", Settings.automixBars, listOf("4", "8", "16", "32").map { it to it }) { Settings.automixBars = it }
                else Slide("Crossfade", Settings.crossfade, 0f..12f, 1f, { if (it == 0f) "Off" else "${it.toInt()} s" }) { Settings.crossfade = it }
                Switch("Play When Bluetooth Connects", Settings.playOnBluetooth, "While Anora is still open in the background.") { Settings.playOnBluetooth = it }
                Switch("Stop When Closed", Settings.stopWhenClosed, "Swiping Anora away from the recent apps stops the music.") { Settings.stopWhenClosed = it }
                Row("Equalizer", value = if (Settings.equalizer) Settings.preset else "Off", arrow = true, onTap = { Nav.open(Route.Equalizer) })
                Row("Sleep Timer", value = SleepTimer.left?.let { "%d:%02d".format(it / 60, it % 60) } ?: "Off", arrow = true, onTap = { Nav.open(Route.Sleep) })
            }
        }
        item("lyrics") {
            Group("Lyrics") {
                Switch("Show Lyrics", Settings.lyrics) { Settings.lyrics = it }
                if (Settings.lyrics) {
                    Pick("Text Size", Settings.lyricsSize, listOf("small" to "Small", "medium" to "Medium", "large" to "Large")) { Settings.lyricsSize = it }
                    Switch("Dim Inactive Lines", Settings.dimLyrics) { Settings.dimLyrics = it }
                    Switch("Letter-by-Letter Lyrics", Settings.letters, "In word-by-word lyrics, each letter rises a little as it's sung.") { Settings.letters = it }
                    Switch("Prefer Syllable Timing", Settings.syllables, "Keep looking for word-by-word timing when a source only times whole lines.") { Settings.syllables = it }
                    Pick("Translation", Settings.translate, listOf("" to "Off", "phone" to "Phone's Language") + languageNames.drop(1), "Shown under each line. The words are sent to Google Translate.") { Settings.translate = it }
                    Slide("Timing", Settings.lyricsLate, -3f..3f, 0.1f, { if (kotlin.math.abs(it) < 0.05f) "On Time" else "%.1f s %s".format(kotlin.math.abs(it), if (it > 0) "later" else "earlier") }) { Settings.lyricsLate = it }
                    Row("Lyric Sources", arrow = true, onTap = { Nav.open(Route.LyricSources) })
                }
            }
        }
        item("songs") {
            Group("Downloads & Files", "Songs come from YouTube Music as AAC at 128 kbps, the only quality it offers.") {
                Switch("Download Only on Wi-Fi", Settings.wifiDownloads, "Anora asks before it uses mobile data.") { Settings.wifiDownloads = it }
                Switch("Download Songs I Add", Settings.downloadSaved, "A song you add to your library is also kept on this phone.") { Settings.downloadSaved = it }
                Switch("Artwork in Downloads", Settings.embedArtwork) { Settings.embedArtwork = it }
                Switch("Lyrics in Downloads", Settings.embedLyrics) { Settings.embedLyrics = it }
                Switch("Play My Own Files", Settings.ownFiles, "When a song is also in your music folders, play that file instead.") { Settings.ownFiles = it }
                Row("Music Folders", value = Settings.folders.size.takeIf { it > 0 }?.toString() ?: "None", arrow = true, onTap = { Nav.open(Route.LocalFiles) })
                Row("Edited Songs", value = Settings.edited.size.takeIf { it > 0 }?.toString() ?: "None", arrow = true, onTap = { Nav.open(Route.EditedSongs) })
            }
        }
        item("backup") {
            Group("Backup", "Your library, Anora playlists and settings in one file. Sign-ins and downloaded songs aren't in it.") {
                Row("Save a Backup", icon = "lucide-download", onTap = { save.launch("Anora backup.json") })
                Row("Restore a Backup", icon = "lucide-folder", onTap = { restore.launch(arrayOf("*/*")) })
            }
        }
        item("privacy") {
            Group("Privacy", "Private plays are left out of your listening history, Last.fm and ListenBrainz.") {
                Switch("Private Session", Settings.private) { Settings.private = it }
            }
        }
    }
}

@Composable
fun EqualizerBody() = DetailList {
    title("Equalizer")
    item("on") {
        Group {
            Switch("Equalizer", Settings.equalizer) { Settings.equalizer = it }
            Pick("Preset", Settings.preset, (presets.map { it.first } + "Custom").map { it to it }) { name ->
                presets.firstOrNull { it.first == name }?.let { Settings.bands = it.second.split(',') }
                Settings.preset = name
                Settings.equalizer = true
            }
        }
    }
    item("bands") {
        Group {
            fun gain(value: Float) = "%+.1f dB".format(value)
            Slide("Preamp", Settings.preamp, -12f..12f, 1f, ::gain) { Settings.preamp = it }
            listOf("31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz").forEachIndexed { i, name ->
                Slide(name, Settings.bands[i].toFloat(), -12f..12f, 0.5f, ::gain) { value ->
                    Settings.bands = Settings.bands.toMutableList().also { it[i] = value.toString() }
                    Settings.preset = "Custom"
                    Settings.equalizer = true
                }
            }
        }
    }
}

/** Fades the music out and pauses it after a while. */
object SleepTimer {
    /** Seconds to go, or null when it is off. */
    var left by mutableStateOf<Int?>(null); private set
    private var job: Job? = null

    fun start(minutes: Int) {
        job?.cancel()
        // The clock that goes on while the phone sleeps.
        val end = SystemClock.elapsedRealtime() + minutes * 60_000L
        job = app.launch {
            while (true) {
                val rest = (end - SystemClock.elapsedRealtime()) / 1000.0
                if (rest <= 0) break
                left = rest.toInt()
                if (rest < 30) gain(sin(rest / 30 * PI / 2))
                delay(1000)
            }
            Player.pause()
            // Not before the last sound is gone.
            delay(500)
            gain(1.0)
            left = null
        }
    }

    fun cancel() {
        job?.cancel()
        left = null
        app.launch { gain(1.0) }
    }

    private suspend fun gain(gain: Double) { runCatching { Core.call("sleep_gain", "gain" to gain, on = Core.player) } }
}

@Composable
fun SleepBody() {
    var minutes by remember { mutableStateOf(30f) }
    DetailList {
        title("Sleep Timer")
        item("timer") {
            Group(footer = "The music fades out during the last 30 seconds, then pauses.") {
                val left = SleepTimer.left
                if (left != null) Row("Time Left", value = "%d:%02d".format(left / 60, left % 60))
                else Slide("Pause After", minutes, 5f..240f, 5f, { "${it.toInt()} min" }) { minutes = it }
            }
        }
        item("button") {
            Capsule(if (SleepTimer.left == null) "Start Timer" else "Cancel Timer", Modifier.fillMaxWidth().padding(horizontal = 16.dp), plain = SleepTimer.left != null) {
                if (SleepTimer.left == null) SleepTimer.start(minutes.toInt()) else SleepTimer.cancel()
            }
        }
    }
}

@Composable
fun LyricSourcesBody() = DetailList {
    title("Lyric Sources")
    item("sources") {
        Group(footer = "Anora asks these from top to bottom. Tap an arrow to ask one sooner.") {
            val order = Settings.lyricOrder
            order.forEachIndexed { i, id ->
                val name = lyricSources.firstOrNull { it.first == id }?.second ?: return@forEachIndexed
                androidx.compose.foundation.layout.Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Box(Modifier.padding(start = 6.dp).size(40.dp, 48.dp).tap(i > 0, "Move $name up") { Settings.lyricOrder = order.toMutableList().also { it.add(i - 1, it.removeAt(i)) } }, androidx.compose.ui.Alignment.Center) {
                        if (i > 0) Icon("lucide-chevron-up", 20.dp, Ink.tertiary)
                    }
                    Box(Modifier.weight(1f)) { Switch(name, id !in Settings.lyricsOff) { on -> Settings.lyricsOff = if (on) Settings.lyricsOff - id else Settings.lyricsOff + id } }
                }
            }
        }
    }
}

@Composable
fun EditedSongsBody() {
    val songs = Settings.edited
    if (songs.isEmpty()) return Empty("No Edited Songs", "Hold a song and choose Edit to change its name, artist or album.")
    DetailList {
        title("Edited Songs")
        items(songs.size, { songs[it].id }) { i ->
            val track = songs[i]
            Column(Modifier.padding(horizontal = 20.dp)) {
                androidx.compose.foundation.layout.Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    TrackRow(track, Modifier.weight(1f)) { edit(track) }
                    Text("Revert", 15, Modifier.tap { Settings.revert(track); Player.edited(track) }.padding(10.dp), color = Ink.accent)
                }
                Divider(60.dp)
            }
        }
    }
}

/** Asks for a song's own name, artists and album. */
fun edit(track: Track) {
    val now = Settings.edited(track)
    Card.type("Edit Song", listOf("Title" to now.title, "Artists, separated by commas" to now.artists.joinToString(", ") { it.name }, "Album" to (now.album?.name ?: "")), "Save") { (title, artists, album) ->
        // A name left as it was keeps its page.
        fun ref(name: String, old: Ref?) = org.json.JSONObject().put("name", name).put("id", old?.id ?: org.json.JSONObject.NULL)
        val names = artists.split(',').map { it.trim() }.filter { it.isNotEmpty() }
        val refs = org.json.JSONArray(names.map { name -> ref(name, now.artists.firstOrNull { it.name == name }) })
        val new = now.with("title", title).with("artists", refs).with("album", if (album.isEmpty()) null else ref(album, now.album?.takeIf { it.name == album }))
        Settings.edit(new)
        Player.edited(new)
    }
}
