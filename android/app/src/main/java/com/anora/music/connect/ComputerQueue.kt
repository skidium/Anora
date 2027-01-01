package com.anora.music.connect

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

/**
 * A computer's queue and player as it last reported them, and how to ask it
 * for a change: the phone thinks in whole queues, the computer in single edits.
 */
internal class ComputerQueue {
    private var tracks: List<ConnectTrack> = emptyList()
    private var index = -1
    var state: State? = null
        private set
    var autoplay: Boolean? = null
        private set

    /** Null when the song playing there is a file only the computer has. */
    fun heardQueue(json: JsonObject): Queue? {
        tracks = (json["entries"] as? JsonArray).orEmpty().map { (it as? JsonObject)?.get("track").toTrack() }
        index = json["index"].int() ?: -1
        return shown()
    }

    fun shown(): Queue? {
        if (tracks.getOrNull(index)?.let { isPortable(it.id) } != true) return null
        return Queue(tracks.filter { isPortable(it.id) }, tracks.take(index).count { isPortable(it.id) })
    }

    fun heardState(json: JsonObject): State {
        val status = json["status"].text()
        val track = (json["track"] as? JsonObject)?.toTrack()
        autoplay = json["autoplay"].bool() ?: autoplay
        return State(
            active = track != null && status != "idle",
            playing = json["want_play"].bool() == true,
            buffering = status == "loading",
            track = track?.takeIf { isPortable(it.id) },
            positionMs = json["position"].ms(),
            durationMs = json["duration"].ms(),
            volume = (json["volume"] as? JsonPrimitive)?.floatOrNull ?: 1f,
            repeat = json["repeat"].text() ?: "off",
            shuffle = json["shuffle"].bool() == true,
            rate = (json["speed"] as? JsonPrimitive)?.floatOrNull ?: 1f,
        ).also { state = it }
    }

    /** Hands the music over; from now on this is the computer's queue. */
    fun load(load: Load, autoplay: Boolean): JsonObject {
        tracks = load.tracks
        index = load.index
        state = state?.copy(repeat = load.repeat, shuffle = load.shuffle)
        return buildJsonObject { put("hand", handoff(load, autoplay)) }
    }

    /** What makes the songs after the playing one those of [wanted]. */
    fun change(wanted: Queue, autoplay: Boolean, positionMs: Long): List<JsonObject> {
        val current = tracks.getOrNull(index) ?: return emptyList()
        if (wanted.tracks.getOrNull(wanted.index)?.id != current.id) return emptyList()
        val first = index + 1
        // Where each song the phone knows of stands in the computer's queue.
        val places = (first until tracks.size).filter { isPortable(tracks[it].id) }
        val old = places.map { tracks[it].id }
        var next = wanted.tracks.drop(wanted.index + 1)
        if (next.size >= ConnectProtocol.QUEUE_AHEAD) {
            // The phone's list is cut here, the computer's goes on.
            next = next + places.drop(old.lastIndexOf(next.last().id).takeIf { it >= 0 }?.plus(1) ?: old.size).map { tracks[it] }
        }
        val new = next.map { it.id }
        val same = old.zip(new).takeWhile { (a, b) -> a == b }.size
        val sameEnd = old.drop(same).asReversed().zip(new.drop(same).asReversed()).takeWhile { (a, b) -> a == b }.size
        val gone = places.subList(same, old.size - sameEnd)
        val come = next.subList(same, new.size - sameEnd)
        if (gone.isEmpty() && come.isEmpty()) return emptyList()
        val at = if (same == 0) first else places[same - 1] + 1
        val moves = if (at == first) 0 else come.size
        if (gone.size + moves > MAX_STEPS) {
            val s = state
            return listOf(
                load(
                    Load(wanted.tracks.take(wanted.index + 1) + next, wanted.index, positionMs, s?.playing == true, s?.repeat ?: "off", s?.shuffle == true),
                    autoplay,
                ),
            )
        }
        return buildList {
            if (come.isNotEmpty()) {
                add(order("enqueue") { put("tracks", buildJsonArray { come.forEach { add(it.toJson()) } }); put("next", true) })
                // They arrive right after the playing song: each goes on to its place.
                repeat(moves) { add(order("move") { put("from", first); put("to", at + come.size - 1) }) }
            }
            gone.asReversed().forEach { add(order("remove") { put("index", it + come.size) }) }
            tracks = tracks.toMutableList().also { list ->
                gone.asReversed().forEach(list::removeAt)
                list.addAll(at, come)
            }
        }
    }

    /** Null when the computer's queue doesn't hold the song [control] jumps to. */
    fun control(control: Control): List<JsonObject>? = when (control.action) {
        "play" -> listOf(order("play"))
        "pause", "stop" -> listOf(order("pause"))
        "seek" -> listOf(order("seek") { put("to", (control.positionMs ?: 0L) / 1000.0) })
        "volume" -> listOf(order("volume") { put("to", control.volume ?: 1f) })
        "autoplay" -> listOf(order("autoplay") { put("on", control.autoplay == true) })
        "jump" -> {
            val songs = tracks.indices.filter { tracks[it].id == control.id }
            (songs.firstOrNull { it > index } ?: songs.lastOrNull())?.let {
                index = it
                listOf(order("jump") { put("index", it) })
            }
        }
        "repeat" -> {
            val now = REPEATS.indexOf(state?.repeat ?: "off")
            val steps = (REPEATS.indexOf(control.repeat) - now).mod(REPEATS.size)
            state = state?.copy(repeat = control.repeat ?: "off")
            List(steps) { order("repeat") }
        }
        "shuffle" -> if (state?.shuffle == control.shuffle) {
            emptyList()
        } else {
            state = state?.copy(shuffle = control.shuffle == true)
            listOf(order("shuffle"))
        }
        else -> emptyList()
    }

    companion object {
        /** More single edits than this are sent as one new queue, which the ear can notice. */
        private const val MAX_STEPS = 30
        private val REPEATS = listOf("off", "all", "one")

        fun handoff(load: Load, autoplay: Boolean): JsonObject = buildJsonObject {
            put("queue", buildJsonArray {
                load.tracks.forEach { track ->
                    add(buildJsonObject {
                        put("entry_id", ComputerLink.randomHex(8))
                        put("track", track.toJson())
                        put("tier", "context")
                        put("source", JsonNull)
                    })
                }
            })
            put("index", load.index)
            put("shuffle", load.shuffle)
            put("repeat", load.repeat)
            put("autoplay", autoplay)
            put("position", load.positionMs / 1000.0)
            put("play", load.playing)
        }

        /** Music a computer hands to this phone; null when none of it can play here. */
        fun received(hand: JsonObject): Load? {
            val all = (hand["queue"] as? JsonArray).orEmpty().map { (it as? JsonObject)?.get("track").toTrack() }
            val at = hand["index"].int() ?: 0
            val index = all.take(at.coerceAtLeast(0)).count { isPortable(it.id) }
            if (all.getOrNull(at)?.let { isPortable(it.id) } != true) return null
            return Load(
                all.filter { isPortable(it.id) }, index, hand["position"].ms(), hand["play"].bool() == true,
                hand["repeat"].text() ?: "off", hand["shuffle"].bool() == true,
            )
        }

        private fun order(name: String, more: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit = {}): JsonObject =
            buildJsonObject { put("do", buildJsonObject { put("cmd", name); more() }) }
    }
}

internal fun ConnectTrack.toJson(): JsonObject = buildJsonObject {
    put("video_id", id)
    put("title", title)
    put("artists", buildJsonArray {
        if (artist.isNotBlank()) add(buildJsonObject { put("name", artist); put("id", artistId) })
    })
    put("album", album?.let { buildJsonObject { put("name", it); put("id", albumId) } } ?: JsonNull)
    put("duration_sec", durationMs?.div(1000))
    put("explicit", explicit)
    put("thumbnail", thumbnail)
    put("index", JsonNull)
    put("plays", JsonNull)
    put("video", video)
}

internal fun JsonElement?.toTrack(): ConnectTrack {
    val track = this as? JsonObject ?: JsonObject(emptyMap())
    val artists = (track["artists"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
    val album = track["album"] as? JsonObject
    return ConnectTrack(
        id = track["video_id"].text().orEmpty(),
        title = track["title"].text().orEmpty(),
        artist = artists.joinToString(", ") { it["name"].text().orEmpty() },
        artistId = artists.firstOrNull()?.get("id").text()?.takeUnless { it.startsWith("name:") },
        album = album?.get("name").text(),
        albumId = album?.get("id").text(),
        durationMs = track["duration_sec"].int()?.let { it * 1000L },
        thumbnail = track["thumbnail"].text(),
        explicit = track["explicit"].bool() == true,
        video = track["video"].bool() == true,
    )
}

private fun JsonElement?.text(): String? = (this as? JsonPrimitive)?.contentOrNull
private fun JsonElement?.int(): Int? = (this as? JsonPrimitive)?.intOrNull
private fun JsonElement?.bool(): Boolean? = (this as? JsonPrimitive)?.booleanOrNull
private fun JsonElement?.ms(): Long = (((this as? JsonPrimitive)?.doubleOrNull ?: 0.0) * 1000).toLong().coerceAtLeast(0L)
