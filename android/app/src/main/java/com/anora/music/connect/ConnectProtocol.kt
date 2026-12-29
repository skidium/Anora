package com.anora.music.connect

import kotlinx.serialization.json.Json

/**
 * What the player and a computer's Anora tell each other. [ComputerLink]
 * carries it and [ComputerQueue] puts it in the computer's own words.
 */
object ConnectProtocol {
    /** Tracks sent ahead of the playing one; a queue past it is cut. */
    const val QUEUE_AHEAD = 150
    /** And behind it, so "previous" has somewhere to go. */
    const val QUEUE_BEHIND = 20

    val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        explicitNulls = false
    }
}

sealed interface ConnectMessage

/** A track either side can play: [id] is a YouTube video id when the desktop is to play it. */
data class ConnectTrack(
    val id: String,
    val title: String,
    val artist: String = "",
    val artistId: String? = null,
    val album: String? = null,
    val albumId: String? = null,
    val durationMs: Long? = null,
    val thumbnail: String? = null,
    val explicit: Boolean = false,
    val video: Boolean = false,
)

data class State(
    /** Something is loaded and this device is the one playing it. */
    val active: Boolean,
    val playing: Boolean,
    val buffering: Boolean = false,
    /** It played the last track and stopped. */
    val ended: Boolean = false,
    val track: ConnectTrack? = null,
    /** As of the moment the frame was sent. */
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    /** 0..1. */
    val volume: Float = 1f,
    /** off, all, one. */
    val repeat: String = "off",
    val shuffle: Boolean = false,
    /**
     * How fast the track's own clock runs: 1, except while automix
     * tempo-matches two tracks. The other device runs its playhead at this
     * rate between frames, so its bar keeps step through a mix.
     */
    val rate: Float = 1f,
) : ConnectMessage

data class Queue(
    /** A window of the queue: [index] is the playing track's place in it. */
    val tracks: List<ConnectTrack>,
    val index: Int,
) : ConnectMessage

/** "Play this here": the sender stops being the speaker and becomes the remote. */
data class Load(
    val tracks: List<ConnectTrack>,
    val index: Int,
    val positionMs: Long,
    val playing: Boolean,
    val repeat: String = "off",
    val shuffle: Boolean = false,
) : ConnectMessage

data class Control(
    /**
     * play, pause, seek, next, previous, jump, volume, repeat, shuffle, stop;
     * sync: change nothing, only report State and Queue now (the desktop
     * republishes after every Control, and ignores an action it doesn't know).
     */
    val action: String,
    val positionMs: Long? = null,
    /** jump: the track to move to, by id, as the last [Queue] listed it. */
    val id: String? = null,
    /** jump: its place in that [Queue], to tell repeats of one track apart. */
    val index: Int? = null,
    /** volume: 0..1. */
    val volume: Float? = null,
    /** repeat: off, all, one. */
    val repeat: String? = null,
    /** shuffle: on or off. */
    val shuffle: Boolean? = null,
    /** autoplay: AutoPlay on or off; a setting both devices share, sent whenever either changes it. */
    val autoplay: Boolean? = null,
) : ConnectMessage

object Repeat {
    fun fromPlayer(mode: Int): String = when (mode) {
        androidx.media3.common.Player.REPEAT_MODE_ALL -> "all"
        androidx.media3.common.Player.REPEAT_MODE_ONE -> "one"
        else -> "off"
    }

    fun toPlayer(mode: String?): Int = when (mode) {
        "all" -> androidx.media3.common.Player.REPEAT_MODE_ALL
        "one" -> androidx.media3.common.Player.REPEAT_MODE_ONE
        else -> androidx.media3.common.Player.REPEAT_MODE_OFF
    }
}
