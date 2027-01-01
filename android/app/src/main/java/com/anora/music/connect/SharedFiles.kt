package com.anora.music.connect

import android.content.Context
import android.net.Uri
import android.util.Base64
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSourceException
import androidx.media3.datasource.DataSpec
import coil3.ImageLoader
import coil3.decode.ImageSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.request.Options
import com.anora.music.R
import com.anora.music.data.NerdStats
import com.anora.music.data.model.Song
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import okio.Buffer
import okio.FileSystem

/**
 * Shared Files: the songs a paired computer shares after Start Sharing on its
 * On This Computer page, listed and played over the Wi-Fi. Questions go over a
 * connection of their own, one at a time, beside the one for the controls.
 */
object SharedFiles {
    const val BROWSE_ID = "local:computer"
    const val SCHEME = "shared"
    private const val SONG = "shared:"
    private const val COVER = "shared:cover:"

    /** After a computer couldn't be reached, covers and songs don't each wait for it again. */
    private const val REST_MS = 5_000L

    private class Line {
        var link: ComputerLink? = null
        var restUntil = 0L
    }

    private val lines = ConcurrentHashMap<String, Line>()

    /** Which computer a song or cover was listed by. */
    private val owners = ConcurrentHashMap<String, String>()

    fun isShared(id: String): Boolean = id.startsWith(SONG)

    /** What the player opens for the song with this id. */
    fun uri(id: String): String = "$SCHEME://song/${id.removePrefix(SONG)}"

    suspend fun getSongs(context: Context): List<Song> = withContext(Dispatchers.IO) {
        val problems = mutableListOf<String>()
        val songs = LanConnect.paired.value.flatMap { device ->
            try {
                lines.getOrPut(device.id, ::Line).restUntil = 0
                val tracks = ask(device, buildJsonObject { put("list", true) })["tracks"] as? JsonArray
                if (tracks == null) problems += context.getString(R.string.shared_files_off, device.name)
                tracks.orEmpty().map { it.toTrack().toSong() }.onEach { owners[it.videoId.removePrefix(SONG)] = device.id }
            } catch (e: Exception) {
                problems += when (e) {
                    is OldComputerException -> context.getString(R.string.connect_old_pc, device.name)
                    else -> context.getString(R.string.connect_unreachable, device.name)
                }
                emptyList()
            }
        }
        if (songs.isEmpty() && problems.isNotEmpty()) throw IOException(problems.joinToString("\n"))
        songs
    }

    /** Asks the computer that listed [id], or each in turn after a restart. */
    private fun askAbout(id: String, question: JsonObject): JsonObject {
        val devices = LanConnect.paired.value.sortedByDescending { it.id == owners[id] }
        var problem: IOException? = null
        for (device in devices) {
            try {
                return ask(device, question).also { owners[id] = device.id }
            } catch (e: IOException) {
                problem = problem ?: e
            }
        }
        throw problem ?: NotPairedException()
    }

    private fun ask(device: PairedDevice, question: JsonObject): JsonObject {
        val line = lines.getOrPut(device.id, ::Line)
        val answer = synchronized(line) {
            line.link?.let { link ->
                // The computer hangs up on a quiet line; that only means calling again.
                try {
                    link.send(question)
                    return@synchronized link.receive()
                } catch (_: Exception) {
                    link.close()
                    line.link = null
                }
            }
            if (System.currentTimeMillis() < line.restUntil) throw IOException("not reachable")
            try {
                val link = LanConnect.openFiles(device)
                line.link = link
                link.send(question)
                link.receive()
            } catch (e: Exception) {
                line.link?.close()
                line.link = null
                line.restUntil = System.currentTimeMillis() + REST_MS
                throw e as? IOException ?: IOException(e)
            }
        }
        (answer["error"] as? JsonPrimitive)?.contentOrNull?.let { throw IOException(it) }
        return answer
    }

    private fun JsonObject.bytes(): ByteArray =
        (get("bytes") as? JsonPrimitive)?.contentOrNull?.let { Base64.decode(it, Base64.DEFAULT) } ?: throw IOException("no answer")

    /** Plays a song piece by piece, from any place in it. */
    internal class Source : BaseDataSource(/* isNetwork = */ true) {
        private var openedUri: Uri? = null
        private var id = ""
        private var piece = ByteArray(0)
        private var used = 0
        private var position = 0L
        private var end = 0L
        private var started = false

        override fun open(dataSpec: DataSpec): Long {
            openedUri = dataSpec.uri
            id = dataSpec.uri.lastPathSegment.orEmpty()
            position = dataSpec.position
            val size = fetch()
            if (position > size) throw DataSourceException(PlaybackException.ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE)
            end = if (dataSpec.length == C.LENGTH_UNSET.toLong()) size else minOf(size, position + dataSpec.length)
            transferInitializing(dataSpec)
            started = true
            transferStarted(dataSpec)
            NerdStats.recordSource(dataSpec.key, "Shared Files")
            return end - position
        }

        /** The piece at [position]; returns the song's size. */
        private fun fetch(): Long {
            val answer = askAbout(id, buildJsonObject { put("song", id); put("from", position) })
            piece = answer.bytes()
            used = 0
            return (answer["size"] as? JsonPrimitive)?.longOrNull ?: throw IOException("no size")
        }

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
            if (length == 0) return 0
            if (position >= end) return C.RESULT_END_OF_INPUT
            if (used >= piece.size) {
                fetch()
                if (piece.isEmpty()) throw IOException("The file got shorter")
            }
            val count = minOf(length.toLong(), (piece.size - used).toLong(), end - position).toInt()
            piece.copyInto(buffer, offset, used, used + count)
            used += count
            position += count
            bytesTransferred(count)
            return count
        }

        override fun getUri(): Uri? = openedUri

        override fun close() {
            openedUri = null
            piece = ByteArray(0)
            used = 0
            if (started) transferEnded()
            started = false
        }
    }

    /** Covers of shared songs; every other address is left to the next fetcher. */
    class CoverFactory : Fetcher.Factory<coil3.Uri> {
        override fun create(data: coil3.Uri, options: Options, imageLoader: ImageLoader): Fetcher? {
            val cover = data.toString()
            if (!cover.startsWith(COVER)) return null
            return object : Fetcher {
                override suspend fun fetch(): FetchResult {
                    val bytes = askAbout(cover.removePrefix(COVER), buildJsonObject { put("cover", cover) }).bytes()
                    return SourceFetchResult(ImageSource(Buffer().write(bytes), FileSystem.SYSTEM), null, coil3.decode.DataSource.NETWORK)
                }
            }
        }
    }
}
