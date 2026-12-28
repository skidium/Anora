package com.anora.music

import android.annotation.SuppressLint
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.PowerManager
import android.os.SystemClock
import android.system.Os
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.Locale
import kotlin.math.abs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

/** The app's own thread of work: lives as long as the process, on the screen's thread. */
val app = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        // The Rust side finds its folders through these, so they come before its first command.
        for ((name, folder) in listOf("HOME" to filesDir, "XDG_DATA_HOME" to filesDir, "XDG_CONFIG_HOME" to filesDir, "XDG_CACHE_HOME" to cacheDir, "TMPDIR" to cacheDir)) {
            Os.setenv(name, folder.path, true)
        }
        Vault.open(this)
        Settings.open(this)
        Core.start(this)
        Library.open(filesDir)
        Images.open(cacheDir)
        Player.start(this)
    }
}

/** Mirrors the Rust player for the screens, and ties it to the lock screen, headphones and other apps' sound. */
@SuppressLint("StaticFieldLeak") // It holds the application, which is never thrown away.
object Player {
    /** Without the position: that changes all the time, and every screen reading this would redraw with it. */
    var state by mutableStateOf(PlayerState()); private set
    var track by mutableStateOf<Track?>(null); private set
    var queue by mutableStateOf(emptyList<QueueEntry>()); private set
    var queueIndex by mutableIntStateOf(-1); private set
    var lyrics by mutableStateOf<Lyrics?>(null); private set
    var lyricsLoading by mutableStateOf(false); private set
    /** The Bluetooth device playing, if not the phone itself. */
    var output by mutableStateOf<String?>(null); private set
    /** Which way the last skip went, for the name to slide along. */
    var forward = true; private set
    /** Shown once as an alert. */
    var problem by mutableStateOf<String?>(null)
    /** Whether the app is on the screen. */
    private var seen by mutableStateOf(false)
    var visible
        get() = seen
        set(value) {
            seen = value
            // Out of sight, the connection to a computer rests.
            app.launch { runCatching { Core.call("remote_awake", "on" to value, "name" to phone) } }
        }
    /** What computers call this phone. */
    val phone: String get() = android.provider.Settings.Global.getString(context.contentResolver, "device_name") ?: android.os.Build.MODEL

    lateinit var context: Context; private set
    private lateinit var audio: AudioManager
    private lateinit var awake: PowerManager.WakeLock
    private var pending: Pair<Boolean, Long>? = null
    private var lyricsAsked: Job? = null
    /** The last entry kept in the history. */
    private var heard: String? = null
    /** Rust's count of changes to the phone's own songs. */
    private var files = -1
    private var sampled = 0.0
    private var sampledAt = 0L
    private var shown = 0.0
    /** Another app took the sound away for a moment; it goes on when that is over. */
    private var interrupted = false
    private var focused = false
    private var resuming = false
    /** Tells the lock screen; the service sets it while it runs. */
    var onChange: (() -> Unit)? = null
    /** Done once the song from last time is back. */
    val ready = Job()
    private var translating: Job? = null

    /** The play button follows the finger, not the network. */
    val playing get() = state.wantPlay && state.status != "error"
    val duration get() = state.duration
    val history get() = if (queueIndex > 0) queue.take(queueIndex) else emptyList()
    val upcoming get() = queue.drop(queueIndex + 1)
    /** What the song was started from. */
    val source get() = queue.getOrNull(queueIndex)?.source

    /** Whether a list's song is the one playing, also when its video was tapped. */
    fun isCurrent(id: String): Boolean {
        val track = track ?: return false
        return track.id == id || queue.getOrNull(queueIndex)?.let { it.track.id == track.id && it.picked == id } == true
    }

    /** Whether an album, playlist, artist or song is what's playing. */
    fun isPlaying(item: Item): Boolean {
        if (item.track != null) return isCurrent(item.id)
        val source = source?.takeIf { track != null && it.kind in listOf("album", "playlist", "artist") } ?: return false
        return source.id?.removePrefix("VL") == item.id.removePrefix("VL")
    }

    /** Smooth between the samples taken four times a second. */
    fun position(): Double {
        if (state.status != "playing") return sampled
        val now = sampled + (SystemClock.elapsedRealtime() - sampledAt) / 1000.0 * state.speed
        return if (duration > 0) minOf(now, duration) else now
    }

    fun start(context: Context) {
        this.context = context
        audio = context.getSystemService(AudioManager::class.java)
        awake = context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "anora:playing")
        awake.setReferenceCounted(false)
        observeSystem()
        context.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) { app.launch { runCatching { Core.call("network_changed") } } }
        })
        app.launch {
            Settings.sendAll()
            // The song from last time, paused where it was.
            runCatching { Core.call("restore", on = Core.player) }
            refresh()
            ready.complete()
            app.launch { runCatching { Playlists.load() }; Accounts.load(); Files.load(); Files.scan() }
            while (true) {
                refresh()
                // A paused app in the background has nothing to follow.
                delay(if (playing || visible) 250 else 2000)
            }
        }
    }

    // Commands

    fun play(tracks: List<Track>, start: Int, source: Source, shuffle: Boolean? = null) {
        val playable = tracks.filter { it.playable }
        if (playable.isEmpty()) return
        val first = tracks.getOrNull(start)?.let(playable::indexOf)?.coerceAtLeast(0) ?: 0
        begin("play_tracks", "tracks" to json(playable.map { it.json }), "start" to first, "source" to source.json, "shuffle" to shuffle)
    }

    fun shuffle(tracks: List<Track>, source: Source) {
        if (tracks.isNotEmpty()) play(tracks, tracks.indices.random(), source, true)
    }

    fun play(track: Track, source: Source) = begin("play_track", "track" to track.json, "source" to source.json)
    // Waits for the station's songs, so it stays off the player's queue.
    fun station(track: Track) = begin("radio", "track" to track.json, on = Dispatchers.IO)

    /** Only starts sound when nothing was queued before. */
    fun enqueue(tracks: List<Track>, next: Boolean) =
        begin("enqueue", "tracks" to json(tracks.filter { it.playable }.map { it.json }), "next" to next)

    fun resume() {
        state = state.copy(wantPlay = true)
        begin("play")
    }

    fun pause() {
        interrupted = false
        stop()
    }

    private fun stop() {
        sampled = position()
        state = state.copy(wantPlay = false, status = "paused")
        // `refresh` sees no change after this, and the lock screen would go on counting.
        changed()
        send("pause")
    }

    fun toggle() = if (playing) pause() else resume()
    fun next() = skip(true)
    fun back() = skip(false)
    private fun skip(forward: Boolean) {
        pending = forward to SystemClock.elapsedRealtime() + 2000
        begin(if (forward) "next" else "back")
    }
    fun jump(entry: QueueEntry) = queue.indexOf(entry).let { if (it >= 0) begin("jump", "index" to it) }
    fun remove(entry: QueueEntry) = queue.indexOf(entry).let { if (it >= 0) send("remove", "index" to it) }

    /** Moves an upcoming song; the rows count from the one after the playing song. */
    fun move(from: Int, to: Int) {
        val first = queueIndex + 1
        // Shown at once, so the row doesn't jump back until the answer comes.
        queue = queue.toMutableList().apply { add(first + to, removeAt(first + from)) }
        send("move", "from" to first + from, "to" to first + to)
    }

    fun seek(seconds: Double) {
        sampled = seconds
        sampledAt = SystemClock.elapsedRealtime()
        changed()
        send("seek", "to" to seconds)
    }

    fun toggleShuffle() = send("shuffle")
    fun cycleRepeat() = send("repeat")
    fun toggleAutoplay() = send("autoplay", "on" to !state.autoplay)

    /** For commands that may start sound: the phone wants to know before. */
    private fun begin(cmd: String, vararg args: Pair<String, Any?>, on: CoroutineDispatcher = Core.player) {
        interrupted = false
        // The sound comes out of the computer.
        if (state.device != null) return send(cmd, *args, on = on)
        if (!focused) focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        if (!focused) {
            state = state.copy(wantPlay = false)
            problem = "Another app is using the sound."
            return
        }
        PlaybackService.start(context)
        send(cmd, *args, on = on)
    }

    private fun send(cmd: String, vararg args: Pair<String, Any?>, on: CoroutineDispatcher = Core.player) {
        app.launch {
            try {
                Core.call(cmd, *args, on = on)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = e.message
            }
            refresh()
        }
    }

    // Following the Rust player

    private suspend fun refresh() {
        val json = runCatching { Core.call("state", on = Core.player) as JSONObject }.getOrNull() ?: return
        val new = PlayerState(json)
        val old = state
        sampled = json.optDouble("position", 0.0)
        sampledAt = SystemClock.elapsedRealtime()
        val changed = new.entryId != old.entryId || new.track?.id != old.track?.id
        if (changed) {
            val index = queue.indexOfFirst { it.id == new.entryId }
            forward = pending?.takeIf { it.second > SystemClock.elapsedRealtime() }?.first ?: (index < 0 || queueIndex < 0 || index >= queueIndex)
            pending = null
            new.track?.let(::loadLyrics)
        }
        val edited = new.track?.let(Settings::edited)
        if (edited != track) track = edited
        json.optInt("songs").let { if (it != files) { files = it; app.launch { Files.load() } } }
        if (new != old) state = new
        if (new.error != null && new.error != old.error) problem = new.error
        if (new.device != null && old.device == null) {
            // Other apps may have the sound again.
            audio.abandonAudioFocusRequest(focus)
            focused = false
            interrupted = false
            context.stopService(Intent(context, PlaybackService::class.java))
        }
        // The music came over from the computer: it's a start like any other.
        if (new.resume && !resuming) resume()
        resuming = new.resume
        if (new.wantPlay && new.device == null) awake.acquire(10 * 60 * 1000L) else if (awake.isHeld) awake.release()
        if (new.revision != old.revision) {
            (runCatching { Core.call("queue", on = Core.player) }.getOrNull() as? JSONObject)?.let { list ->
                queue = list.list("entries", ::QueueEntry)
                queueIndex = list.optInt("index", -1)
                // The neighbours' covers, so a skip has them at hand.
                for (near in listOfNotNull(upcoming.firstOrNull(), history.lastOrNull())) app.launch {
                    Images.load(near.track.thumbnail, 1200)
                    Images.blurred(near.track.thumbnail)
                }
            }
        }
        // Not the song from last time, until it is played.
        if (new.track != null && new.wantPlay && new.device == null && new.entryId != heard) {
            heard = new.entryId
            app.launch {
                // Home redraws for this, so not while the new name slides in.
                delay(1000)
                Library.played(new.track)
                if (!Settings.private) runCatching { Core.call("listened", "track" to new.track.json) }.onFailure { android.util.Log.e("Anora", "play not kept", it) }
            }
        }
        if (new.track != old.track || new.status != old.status || new.duration != old.duration || abs(sampled - shown) > 2) changed()
        shown = sampled
    }

    private fun changed() {
        onChange?.invoke()
        Widget.show(context)
        PlayTile.show()
    }

    fun reloadLyrics() { track?.let(::loadLyrics) }

    /** A song was renamed, or got its own name back. */
    fun edited(track: Track) {
        if (this.track?.id != track.id) return
        this.track = state.track?.let(Settings::edited)
        reloadLyrics()
        changed()
    }

    private fun loadLyrics(track: Track) {
        lyrics = null
        lyricsLoading = Settings.lyrics
        lyricsAsked?.cancel()
        if (Settings.lyrics) lyricsAsked = app.launch {
            val found = runCatching { Core.call("lyrics", "track" to Settings.edited(track).json, "sources" to org.json.JSONArray(Settings.lyricOrder - Settings.lyricsOff.toSet()), "prefer_syllables" to Settings.syllables) as? JSONObject }.getOrNull()?.let(::Lyrics)
            if (state.track?.id != track.id) return@launch
            lyrics = found
            lyricsLoading = false
            translate()
        }
    }

    fun translate() {
        translating?.cancel()
        val lyrics = lyrics ?: return
        lyrics.translated = emptyList()
        if (Settings.translate.isEmpty()) return
        translating = app.launch {
            try {
                lyrics.translated = translate(lyrics.lines.map { it.text }, translateTo())
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // The song's own words are there all the same.
                android.util.Log.w("Anora", "lyrics not translated", e)
            }
        }
    }

    // The system

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
        .setOnAudioFocusChangeListener { change ->
            when (change) {
                AudioManager.AUDIOFOCUS_GAIN -> {
                    focused = true
                    if (interrupted) resume()
                }
                AudioManager.AUDIOFOCUS_LOSS -> {
                    focused = false
                    if (playing && state.device == null) pause() else interrupted = false
                }
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> if (playing && state.device == null) {
                    stop()
                    interrupted = true
                }
                // Android lowers the sound itself for a short message.
                else -> {}
            }
        }.build()

    private fun observeSystem() {
        // Headphones pulled out: stop, as every player does.
        context.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) { if (playing && state.device == null) pause() }
        }, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        audio.registerAudioDeviceCallback(object : AudioDeviceCallback() {
            /** Android first names what was there all along. */
            private var known = false
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
                readOutput()
                if (known && Settings.playOnBluetooth && track != null && !playing && state.device == null && added.any { it.type in bluetooth }) resume()
                known = true
            }
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = readOutput()
        }, null)
    }

    private val bluetooth = listOf(AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, 26 /* TYPE_BLE_HEADSET */, 27 /* TYPE_BLE_SPEAKER */)
    private fun readOutput() {
        output = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).firstOrNull { it.type in bluetooth }?.productName?.toString()
    }

    var volume: Float
        get() = if (state.device != null) state.volume else audio.getStreamVolume(AudioManager.STREAM_MUSIC) / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).toFloat()
        set(value) {
            if (state.device == null) return audio.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(value * audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)), 0)
            state = state.copy(volume = value)
            send("volume", "to" to value)
        }

    /** The lock screen's picture. */
    suspend fun cover(track: Track): Bitmap? = Images.load(track.thumbnail, 544)
}
