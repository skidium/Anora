package com.anora.music.connect

import android.content.ComponentName
import android.content.Context
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.util.Log
import android.widget.Toast
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.anora.music.BuildConfig
import com.anora.music.R
import com.anora.music.data.innertube.StreamResolver
import com.anora.music.data.model.Song
import com.anora.music.data.settings.AppSettings
import com.anora.music.playback.PlaybackService
import com.anora.music.playback.QueueShuffle
import com.anora.music.playback.cast.CastController
import com.anora.music.playback.cast.RemoteSpeaker
import com.anora.music.playback.playSongs
import com.anora.music.playback.toSong
import com.anora.music.playback.toggleAutoplay
import com.anora.music.playback.toggleShuffle
import com.anora.music.wear.WearBridge
import java.security.MessageDigest
import java.security.interfaces.ECPublicKey
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.guava.await
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put

/**
 * Connect to PC: Anora on a computer in the same network, as a speaker this
 * phone can send its music to and as a place its music can come from. See
 * [ComputerLink] for the connection and [PcSpeaker] for the phone driving it.
 *
 * The computer is the side that listens. This phone looks for it while the app
 * is open or music plays, and stays connected to those it is paired with.
 *
 * Main thread for everything a listener can see; the sockets run on IO.
 */
object LanConnect {
    private const val TAG = "AnoraConnect"

    /** The computer takes eight silent seconds for a phone that left. */
    private const val HEARTBEAT_MS = 2_000L

    /** How long after a computer is found playing before this phone follows it. */
    private const val FOLLOW_DELAY_MS = 400L

    private const val FIND_MS = 2_400L

    /** A desktop that is connected right now. */
    data class Peer(
        val id: String,
        val name: String,
        /** What it last said it is playing; null until it says. */
        val state: State? = null,
        /** elapsedRealtime when [state] arrived, to run its playhead on from. */
        val stateAt: Long = 0L,
        val queue: Queue? = null,
    ) {
        /** Its playhead now, run on from the last report. */
        fun positionNow(): Long {
            val s = state ?: return 0L
            if (!s.playing || s.buffering) return s.positionMs
            val ran = android.os.SystemClock.elapsedRealtime() - stateAt
            return (s.positionMs + ran).let { if (s.durationMs > 0) it.coerceAtMost(s.durationMs) else it }
        }
    }

    private val _peers = MutableStateFlow<List<Peer>>(emptyList())
    val peers: StateFlow<List<Peer>> = _peers.asStateFlow()

    private val _nearby = MutableStateFlow<List<FoundComputer>>(emptyList())
    /** Computers on this network that can still be paired with. */
    val nearby: StateFlow<List<FoundComputer>> = _nearby.asStateFlow()

    private val _pairingWith = MutableStateFlow<String?>(null)
    /** The computer being asked right now; someone has to click Allow there. */
    val pairingWith: StateFlow<String?> = _pairingWith.asStateFlow()

    private val _paired = MutableStateFlow<List<PairedDevice>>(emptyList())
    val paired: StateFlow<List<PairedDevice>> = _paired.asStateFlow()

    private val _enabled = MutableStateFlow(false)
    /** Off, or no secure storage to keep keys in. */
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    private val _name = MutableStateFlow("")
    val name: StateFlow<String> = _name.asStateFlow()

    /** The desktop the music is on, while this phone is its remote; null while it plays here. */
    private val _speakerPeer = MutableStateFlow<String?>(null)
    val speakerPeer: StateFlow<String?> = _speakerPeer.asStateFlow()

    private val _speakerVolume = MutableStateFlow<Float?>(null)
    /** That desktop's volume, 0..1, while it is the speaker. */
    val speakerVolume: StateFlow<Float?> = _speakerVolume.asStateFlow()

    private lateinit var app: Context
    private var store: ConnectStore? = null
    // Logged rather than thrown: nothing Connect does is worth the app.
    private val scope = CoroutineScope(
        SupervisorJob() + Dispatchers.IO +
            CoroutineExceptionHandler { _, e -> Log.w(TAG, "connect: ${e.message}", e) },
    )
    private val main = Handler(Looper.getMainLooper())

    /** The computers connected right now. Main thread, like everything they hold. */
    private val links = HashMap<String, Link>()
    /** Paired once, but forgotten at the computer since: these can be paired with again. */
    private val forgotten = mutableSetOf<String>()
    private var keeper: Job? = null
    /** Cuts the keeper's rest short. */
    private val nudge = Channel<Unit>(Channel.CONFLATED)

    private var speaker: PcSpeaker? = null

    fun init(context: Context) {
        if (::app.isInitialized) return
        app = context.applicationContext
        store = ConnectStore.open(app)
        val s = store
        if (s == null) {
            Log.w(TAG, "no secure storage for pairing keys; Connect stays off")
            return
        }
        _name.value = s.customName ?: ConnectStore.systemName(app)
        _paired.value = s.paired()
        if (s.enabled) start()
        main.post {
            ProcessLifecycleOwner.get().lifecycle.addObserver(object : androidx.lifecycle.DefaultLifecycleObserver {
                override fun onStart(owner: androidx.lifecycle.LifecycleOwner) {
                    nudge.trySend(Unit)
                }
            })
        }
    }

    // ---- Settings ---------------------------------------------------------------

    fun setEnabled(on: Boolean) {
        val s = store ?: return
        s.enabled = on
        if (on) start() else stop()
    }

    fun rename(name: String?) {
        val s = store ?: return
        s.customName = name
        _name.value = s.customName ?: ConnectStore.systemName(app)
        // The name travels in the hello, so everyone gets a new one.
        links.values.toList().forEach { it.link.close() }
        nudge.trySend(Unit)
    }

    fun forget(id: String) {
        val s = store ?: return
        s.forget(id)
        _paired.value = s.paired()
        if (speaker?.peerId == id) leavePeer(resumeHere = false)
        links[id]?.link?.close()
    }

    /** Keeps [nearby] fresh until cancelled. */
    suspend fun searchNearby() {
        while (_enabled.value) {
            lookAround()
            delay(1_000)
        }
    }

    private suspend fun lookAround() {
        if (!_enabled.value) return
        val found = withContext(Dispatchers.IO) { ComputerLink.find(FIND_MS) }
        val known = _paired.value.map { it.id } - forgotten
        _nearby.value = found.filter { it.id !in known }.sortedBy { it.name }
    }

    /** Asks [computer] to let this phone in and waits for the click there. */
    fun pair(computer: FoundComputer) {
        val s = store ?: return
        if (_pairingWith.value != null) return
        _pairingWith.value = computer.id
        scope.launch(Dispatchers.Main) {
            val asked = runCatching {
                withContext(Dispatchers.IO) { ComputerLink.pair(computer.address, ComputerLink.PORT, s.deviceId, _name.value) }
            }
            _pairingWith.value = null
            asked.onSuccess { (id, name, key) ->
                s.remember(PairedDevice(id, name, key, System.currentTimeMillis(), computer.address))
                _paired.value = s.paired()
                forgotten -= id
                _nearby.update { list -> list.filterNot { it.id == id } }
                nudge.trySend(Unit)
            }.onFailure { e ->
                Log.w(TAG, "pairing: ${e.message}")
                toast(
                    app.getString(
                        when (e) {
                            is DeclinedException -> R.string.connect_declined
                            is OldComputerException -> R.string.connect_old_pc
                            else -> R.string.connect_unreachable
                        },
                        computer.name,
                    ),
                )
            }
        }
    }

    // ---- The speaker: this phone driving a desktop ---------------------------------

    /** Built by the playback service alongside the Cast and watch speakers. */
    fun createSpeaker(
        localPlayer: () -> ExoPlayer?,
        onChanged: () -> Unit,
    ): RemoteSpeaker = PcSpeaker(
        localPlayer = localPlayer,
        send = { peer, message -> links[peer]?.tell(message) == true },
        notPortable = { peer ->
            val name = _peers.value.firstOrNull { it.id == peer }?.name ?: "PC"
            toast(app.getString(R.string.connect_track_not_portable, name))
        },
        onChanged = {
            val active = speaker?.takeIf { it.active }
            _speakerPeer.value = active?.peerId
            _speakerVolume.value = active?.let { it.deviceVolume / 100f }
            onChanged()
        },
    ).also { speaker = it }

    fun releaseSpeaker() {
        speaker?.takeIf { it.active }?.stop(resumeHere = false)
        speaker = null
        _speakerPeer.value = null
        _speakerVolume.value = null
    }

    /** The output drawer's row for a desktop. Main thread. */
    fun selectPeer(id: String) {
        if (speaker?.peerId == id && speaker?.active == true) return
        // One speaker at a time: a receiver lets go first, and the desktop
        // picks the queue up from where the phone's player is.
        if (CastController.state.value.casting) CastController.disconnect(resumeHere = false)
        if (WearBridge.watchOutput.value.active) WearBridge.leaveWatchOutput()
        val s = speaker
        if (s == null) {
            // The playback service isn't up (nothing has played yet): wake it
            // and try again once its speaker exists.
            withController { main.post { speaker?.start(id) } }
            return
        }
        s.start(id)
    }

    /**
     * A desktop playing music of its own while this phone is idle: the phone
     * becomes its remote by itself, showing the desktop's track and queue,
     * with nothing sent to it. A moment late, so the queue that follows the
     * report has arrived too.
     */
    private fun followPeerSoon(id: String) {
        main.postDelayed({ followPeer(id) }, FOLLOW_DELAY_MS)
    }

    private fun followPeer(id: String) {
        val peer = _peers.value.firstOrNull { it.id == id } ?: return
        val state = peer.state?.takeIf { it.active && it.playing } ?: return
        if (speaker?.active == true) return
        if (CastController.state.value.casting || WearBridge.watchOutput.value.active) return
        if (com.anora.music.data.listentogether.ListenTogether.state.value.inParty) return
        val s = speaker
        if (s == null) {
            // Nothing has played here yet: wake the playback service, and
            // follow once its speaker exists, if the desktop still plays.
            withController {
                main.post {
                    val now = _peers.value.firstOrNull { it.id == id }
                    val st = now?.state?.takeIf { it.active && it.playing } ?: return@post
                    if (speaker?.active != true) speaker?.attach(id, st, now.queue)
                }
            }
            return
        }
        s.attach(id, state, peer.queue)
    }

    /** Take the music back from the desktop onto this phone. */
    fun leavePeer(resumeHere: Boolean = true) {
        speaker?.takeIf { it.active }?.stop(resumeHere)
    }

    fun setPeerVolume(fraction: Float) {
        speaker?.takeIf { it.active }?.setVolume(fraction)
    }

    // ---- Connecting ---------------------------------------------------------------------

    private fun start() {
        _enabled.value = true
        if (keeper?.isActive == true) return
        keeper = scope.launch(Dispatchers.Main) {
            var rest = 2_000L
            while (true) {
                if (!wanted()) {
                    links.values.toList().forEach { it.link.close() }
                } else if (connectMissing()) {
                    rest = 2_000L
                } else {
                    rest = (rest * 2).coerceAtMost(20_000L)
                }
                // Opened, paired or a computer lost: no reason to wait any longer.
                if (withTimeoutOrNull(rest) { nudge.receive() } != null) rest = 2_000L
            }
        }
    }

    private fun stop() {
        _enabled.value = false
        keeper?.cancel()
        keeper = null
        _nearby.value = emptyList()
        leavePeer(resumeHere = false)
        // A moment for that pause to reach the computer.
        val open = links.values.toList()
        main.postDelayed({ open.forEach { it.link.close() } }, 300)
    }

    /** A phone in a pocket with nothing playing has no use for a connection. */
    private fun wanted(): Boolean =
        ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) ||
            speaker?.active == true ||
            controller?.takeIf { it.isConnected }?.playWhenReady == true

    /** Connects to every paired computer that isn't; true when none is left. */
    private suspend fun connectMissing(): Boolean {
        val s = store ?: return true
        val missing = _paired.value.filter { it.id !in links }
        if (missing.isEmpty()) return true
        val me = s.deviceId
        val name = _name.value
        withContext(Dispatchers.IO) {
            if (ComputerLink.homeAddresses().isEmpty()) return@withContext
            val left = missing.filterNot { device -> device.address?.let { connect(device, it, me, name) } == true }
            if (left.isEmpty()) return@withContext
            // Not where it was: it may have another address today.
            val found = ComputerLink.find(FIND_MS).associateBy { it.id }
            left.forEach { device -> found[device.id]?.let { connect(device, it.address, me, name) } }
        }
        return _paired.value.all { it.id in links }
    }

    /** A line for [SharedFiles]' questions to [device], wherever it is today. Blocks. */
    internal fun openFiles(device: PairedDevice): ComputerLink {
        val s = store ?: throw NotPairedException()
        fun at(address: String) =
            ComputerLink.open(address, ComputerLink.PORT, s.deviceId, _name.value, device.key.unhex(), device.id, files = true)
        val known = s.find(device.id)?.address
        try {
            if (known != null) return at(known)
        } catch (e: OldComputerException) {
            throw e
        } catch (_: java.io.IOException) {
            // Not where it was; looked for below.
        }
        return at(ComputerLink.find(FIND_MS).firstOrNull { it.id == device.id }?.address ?: throw java.io.IOException("not found"))
    }

    private suspend fun connect(device: PairedDevice, address: String, me: String, name: String): Boolean {
        val link = try {
            ComputerLink.open(address, ComputerLink.PORT, me, name, device.key.unhex(), device.id)
        } catch (e: Exception) {
            if (e is NotPairedException) withContext(Dispatchers.Main) { forgotten += device.id }
            Log.d(TAG, "no connection: ${e.message}")
            return false
        }
        withContext(NonCancellable + Dispatchers.Main) {
            // Switched off or forgotten while it was connecting.
            if (!_enabled.value || store?.find(device.id) == null) return@withContext link.close()
            forgotten -= device.id
            store?.remember(device.copy(name = link.name, address = address))
            _paired.value = store?.paired().orEmpty()
            Link(link).also { links[device.id] = it }.run()
            _peers.update { list -> list.filterNot { it.id == device.id } + Peer(device.id, link.name) }
            startPublishing()
        }
        return true
    }

    /** One connected computer. */
    private class Link(val link: ComputerLink) {
        private val outbox = Channel<JsonObject>(Channel.UNLIMITED)
        private val computer = ComputerQueue()
        /** The queue this phone last wanted there. */
        private var wanted: List<ConnectTrack> = emptyList()

        fun run() {
            scope.launch {
                try {
                    for (message in outbox) link.send(message)
                } catch (e: java.io.IOException) {
                    Log.d(TAG, "sending: ${e.message}")
                }
            }
            scope.launch {
                try {
                    while (true) {
                        val message = link.receive()
                        main.post { if (links[link.id] === this@Link) hear(message) }
                    }
                } catch (e: Exception) {
                    Log.d(TAG, "connection ended: ${e.message}")
                } finally {
                    link.close()
                    outbox.close()
                    main.post { gone(this@Link) }
                }
            }
        }

        fun send(message: JsonObject): Boolean = outbox.trySend(message).isSuccess

        /** Puts what [PcSpeaker] wants in the computer's words. */
        fun tell(message: ConnectMessage): Boolean {
            val autoplay = computer.autoplay ?: AppSettings.autoplay.value
            val orders = when (message) {
                is Load -> {
                    wanted = message.tracks
                    listOf(computer.load(message, AppSettings.autoplay.value))
                }
                is Queue -> {
                    wanted = message.tracks
                    computer.change(message, autoplay, speaker?.positionMs ?: 0L)
                }
                is Control -> computer.control(message) ?: run {
                    val index = wanted.indexOfFirst { it.id == message.id }
                    if (index < 0) return true
                    val s = computer.state
                    listOf(computer.load(Load(wanted, index, 0L, true, s?.repeat ?: "off", s?.shuffle == true), autoplay))
                }
                is State -> emptyList()
            }
            return orders.all(::send)
        }

        private fun hear(message: JsonObject) {
            (message["queue"] as? JsonObject)?.let { json -> computer.heardQueue(json)?.let { dispatch(link.id, it) } }
            (message["state"] as? JsonObject)?.let { dispatch(link.id, computer.heardState(it)) }
            (message["hand"] as? JsonObject)?.let { hand -> ComputerQueue.received(hand)?.let { receiveLoad(link.id, it) } }
            if ((message["take"] as? JsonPrimitive)?.booleanOrNull == true) handOver(this)
            (message["do"] as? JsonObject)?.let(::obey)
        }
    }

    /** A paired computer's buttons for the music on this phone. */
    private fun obey(order: JsonObject) = withController { c ->
        if (speaker?.active == true) return@withController
        when ((order["cmd"] as? JsonPrimitive)?.contentOrNull) {
            "play" -> c.play()
            "pause" -> c.pause()
            "next" -> c.seekToNext()
            "back" -> c.seekToPrevious()
            "seek" -> (order["to"] as? JsonPrimitive)?.doubleOrNull?.let { c.seekTo((it * 1000).toLong().coerceAtLeast(0L)) }
            "shuffle" -> c.toggleShuffle()
            "repeat" -> {
                val next = when (c.repeatMode) {
                    Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
                    Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
                    else -> Player.REPEAT_MODE_OFF
                }
                AppSettings.setRepeatMode(next)
                c.repeatMode = next
            }
        }
        publishSoon()
    }

    private fun gone(link: Link) {
        val id = link.link.id
        if (links[id] !== link) return
        links -= id
        _peers.update { list -> list.filterNot { it.id == id } }
        if (speaker?.peerId == id && speaker?.active == true) speaker?.onPeerGone()
        if (links.isEmpty()) stopPublishing()
        nudge.trySend(Unit)
    }

    private fun updatePeer(id: String, change: (Peer) -> Peer) {
        _peers.update { list -> list.map { if (it.id == id) change(it) else it } }
    }

    private fun dispatch(from: String, message: ConnectMessage) {
        when (message) {
            is State -> {
                val before = _peers.value.firstOrNull { it.id == from }?.state
                updatePeer(from) { it.copy(state = message, stateAt = android.os.SystemClock.elapsedRealtime()) }
                speaker?.takeIf { it.peerId == from }?.onState(message)
                // Just found playing, or just started: follow it. Only on the
                // change, so taking the music back here isn't undone by the
                // computer's next report.
                val wasPlaying = before?.active == true && before.playing
                if (message.active && message.playing && !wasPlaying) followPeerSoon(from)
            }
            is Queue -> {
                updatePeer(from) { it.copy(queue = message) }
                speaker?.takeIf { it.peerId == from }?.onQueue(message)
            }
            else -> Unit
        }
    }

    /** A desktop handing its music to this phone. */
    private fun receiveLoad(from: String, load: Load) {
        if (speaker?.active == true) speaker?.stop(resumeHere = false)
        if (CastController.state.value.casting) CastController.disconnect(resumeHere = false)
        if (WearBridge.watchOutput.value.active) WearBridge.leaveWatchOutput()
        val songs = load.tracks.map { it.toSong() }
        if (songs.isEmpty()) return
        val name = _peers.value.firstOrNull { it.id == from }?.name
        withController { c ->
            scope.launch(Dispatchers.Main) {
                c.repeatMode = Repeat.toPlayer(load.repeat)
                c.playSongs(songs, load.index.coerceIn(songs.indices))
                c.seekTo(c.currentMediaItemIndex, load.positionMs.coerceAtLeast(0L))
                if (!load.playing) c.pause()
                publish()
                if (name != null) toast(app.getString(R.string.connect_now_playing_here, name))
            }
        }
    }

    /** "Play Here" at the computer: it gets this phone's music, which stops here. */
    private fun handOver(link: Link) {
        val c = controller?.takeIf { it.isConnected }
        val current = c?.currentMediaItem?.toSong()
        if (c == null || current == null || speaker?.active == true) {
            link.send(buildJsonObject { put("hand", JsonNull) })
            return
        }
        if (!isPortable(current.sentId())) {
            link.send(buildJsonObject { put("hand", JsonNull) })
            toast(app.getString(R.string.connect_track_not_portable, link.link.name))
            return
        }
        val at = c.currentMediaItemIndex
        val start = (at - ConnectProtocol.QUEUE_BEHIND).coerceAtLeast(0)
        val end = (at + ConnectProtocol.QUEUE_AHEAD).coerceAtMost(c.mediaItemCount - 1)
        val songs = (start..end).map { it to c.getMediaItemAt(it).toSong() }.filter { isPortable(it.second.sentId()) }
        val load = Load(
            songs.map { it.second.toConnect() }, songs.indexOfFirst { it.first == at }, c.currentPosition.coerceAtLeast(0L),
            c.playWhenReady, Repeat.fromPlayer(c.repeatMode), QueueShuffle.enabled.value,
        )
        link.send(buildJsonObject { put("hand", ComputerQueue.handoff(load, AppSettings.autoplay.value)) })
        c.pause()
    }

    // ---- Telling the computers what plays here ----------------------------------------------

    private var controller: MediaController? = null
    private var connecting = false
    private val waiting = mutableListOf<(MediaController) -> Unit>()
    private var publisher: Job? = null

    /** The session's own controller, connecting (and so starting the service) if it has to. Main thread. */
    private fun withController(block: (MediaController) -> Unit) {
        controller?.takeIf { it.isConnected }?.let { return block(it) }
        waiting += block
        if (connecting) return
        connecting = true
        scope.launch(Dispatchers.Main) {
            val c = runCatching {
                MediaController.Builder(app, SessionToken(app, ComponentName(app, PlaybackService::class.java)))
                    .setApplicationLooper(Looper.getMainLooper())
                    .buildAsync()
                    .await()
            }.getOrNull()
            connecting = false
            controller = c
            c?.addListener(playerEvents)
            val pending = waiting.toList()
            waiting.clear()
            if (c != null) pending.forEach { it(c) }
        }
    }

    /** What plays here changed: told at once, not a tick later. */
    private val playerEvents = object : Player.Listener {
        override fun onPositionDiscontinuity(
            oldPosition: Player.PositionInfo,
            newPosition: Player.PositionInfo,
            reason: Int,
        ) = publishSoon()

        override fun onMediaItemTransition(mediaItem: androidx.media3.common.MediaItem?, reason: Int) = publishSoon()
        override fun onIsPlayingChanged(isPlaying: Boolean) = publishSoon()
        override fun onPlaybackStateChanged(playbackState: Int) = publishSoon()
        override fun onRepeatModeChanged(repeatMode: Int) = publishSoon()
    }

    private var publishQueued = false

    /** Coalesces a burst of player events (a transition fires several) into one message. */
    private fun publishSoon() {
        if (publishQueued || links.isEmpty()) return
        publishQueued = true
        main.postDelayed({
            publishQueued = false
            publish()
        }, 40)
    }

    private fun startPublishing() {
        publish()
        if (publisher?.isActive == true) return
        withController { publish() }
        publisher = scope.launch(Dispatchers.Main) {
            launch {
                // Changed here (the player, the notification, a setting): the computer playing follows.
                AppSettings.autoplay.drop(1).collect { on ->
                    speaker?.takeIf { it.active }?.peerId?.let { links[it] }?.tell(Control("autoplay", autoplay = on))
                }
            }
            launch { QueueShuffle.enabled.drop(1).collect { publishSoon() } }
            while (true) {
                delay(HEARTBEAT_MS)
                publish()
            }
        }
    }

    private fun stopPublishing() {
        publisher?.cancel()
        publisher = null
        if (speaker?.active != true) {
            controller?.removeListener(playerEvents)
            controller?.release()
            controller = null
        }
    }

    private fun publish() {
        if (links.isEmpty()) return
        val c = controller?.takeIf { it.isConnected }
        val remote = speaker?.active == true || CastController.state.value.casting || WearBridge.watchOutput.value.active
        val item = c?.currentMediaItem?.takeIf { !remote }
        val playing = item != null && c.playWhenReady && c.playbackState != Player.STATE_ENDED
        val state = buildJsonObject {
            put("status", if (item == null) "idle" else if (playing) "playing" else "paused")
            put("want_play", playing)
            put("track", item?.toSong()?.toConnect()?.toJson() ?: JsonNull)
            put("position", (c?.currentPosition ?: 0L).coerceAtLeast(0L) / 1000.0)
            put("duration", (c?.duration ?: 0L).coerceAtLeast(0L) / 1000.0)
            put("shuffle", QueueShuffle.enabled.value)
            put("repeat", Repeat.fromPlayer(c?.repeatMode ?: Player.REPEAT_MODE_OFF))
        }
        val message = buildJsonObject { put("state", state) }
        links.values.forEach { it.send(message) }
    }

    internal fun toast(message: String) {
        main.post { Toast.makeText(app, message, Toast.LENGTH_SHORT).show() }
    }
}

/** This phone's files as they were sent to the computer, by [sentId]: how they come back as the same songs. */
// shortcut: lost when Anora is closed, and then the computer's copy plays on; save it if people hand over for that long.
private val sentFiles = ConcurrentHashMap<String, Song>()

private fun isFile(id: String) = id.startsWith("content://") || id.startsWith("file://")

/**
 * What the computer calls this song. One of this phone's own files goes by what it is, not by
 * where it lies here: the computer plays its own file of it, or finds it on YouTube Music.
 */
internal fun Song.sentId(): String {
    if (!isFile(videoId)) return videoId
    val about = MessageDigest.getInstance("SHA-256").digest("$title\n$artist\n$durationText".toByteArray())
    return StreamResolver.OTHERS_FILE + about.take(8).joinToString("") { "%02x".format(it) }
}

internal fun MediaItem.sentId(): String = if (isFile(mediaId)) toSong().sentId() else mediaId

/** What a desktop needs to find and show one of this phone's tracks. */
internal fun Song.toConnect() = ConnectTrack(
    id = sentId().also { if (it != videoId) sentFiles[it] = this },
    title = title,
    artist = artist,
    artistId = artistId,
    album = albumName,
    albumId = albumId,
    durationMs = durationText?.let(::parseDurationMs),
    thumbnail = thumbnailUrl?.takeUnless(::isFile),
    explicit = isExplicit == true,
    video = isVideo,
)

internal fun ConnectTrack.toSong() = sentFiles[id] ?: Song(
    videoId = id,
    title = title,
    artist = artist,
    thumbnailUrl = thumbnail,
    durationText = durationMs?.let(::formatDuration),
    artistId = artistId,
    albumId = albumId,
    albumName = album,
    isVideo = video,
    isExplicit = explicit,
    localUri = id.takeIf(SharedFiles::isShared)?.let(SharedFiles::uri),
)

/** "3:45" or "1:02:03" to milliseconds. */
internal fun parseDurationMs(text: String): Long? {
    val parts = text.trim().split(':').map { it.toLongOrNull() ?: return null }
    if (parts.isEmpty() || parts.size > 3) return null
    return parts.fold(0L) { acc, n -> acc * 60 + n } * 1000
}

internal fun formatDuration(ms: Long): String {
    val total = ms / 1000
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

/** What both the phone and the computer can play: a YouTube video, a song the computer shares, or a file by [sentId]. */
internal fun isPortable(id: String): Boolean = Regex("^[A-Za-z0-9_-]{11}$").matches(id) || SharedFiles.isShared(id) ||
    id.startsWith(StreamResolver.OTHERS_FILE)
