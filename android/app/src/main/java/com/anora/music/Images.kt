package com.anora.music

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.withContext

/** Covers from the network, kept in memory and on disk. Call it from the screen's thread. */
object Images {
    private val memory = object : LruCache<String, Bitmap>((Runtime.getRuntime().maxMemory() / 4).toInt()) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }
    private val loading = HashMap<String, Deferred<Bitmap?>>()
    private lateinit var folder: File
    private const val MOST_ON_DISK = 150L * 1024 * 1024
    private val network = Dispatchers.IO.limitedParallelism(8)

    fun open(cache: File) {
        folder = File(cache, "covers").apply { mkdirs() }
        app.async(Dispatchers.IO) {
            var room = MOST_ON_DISK
            for (file in folder.listFiles().orEmpty().sortedByDescending { it.lastModified() }) {
                room -= file.length()
                if (room < 0) file.delete()
            }
        }
    }

    /** The address of a size that is enough; Google makes any size that's asked for. */
    fun address(url: String, pixels: Int): String {
        if ("googleusercontent.com" !in url && "ggpht.com" !in url) return url
        val size = listOf(60, 120, 226, 544).firstOrNull { it >= pixels } ?: 1200
        val cut = url.lastIndexOf('=')
        val base = if (cut >= 0 && '/' !in url.substring(cut)) url.take(cut) else url
        return "$base=w$size-h$size${if (size == 1200) "-p" else ""}-l90-rj"
    }

    /** A picture from elsewhere has one address for every size, and is kept small when small was asked for. */
    private fun key(url: String, pixels: Int) = address(url, pixels).let { if (it == url) "$pixels $url" else it }
    fun ready(url: String?, pixels: Int): Bitmap? = url?.let { memory[key(it, pixels)] }
    fun readyBlurred(url: String?): Bitmap? = url?.let { memory["blur $it"] }

    suspend fun load(url: String?, pixels: Int): Bitmap? {
        return once(key(url ?: return null, pixels)) { fetch(address(url, pixels), pixels) }
    }

    suspend fun blurred(url: String?): Bitmap? {
        val small = load(url, 120) ?: return null
        return once("blur $url") { blur(small) }
    }

    private suspend fun once(key: String, make: suspend () -> Bitmap?): Bitmap? {
        memory[key]?.let { return it }
        return withContext(Dispatchers.Main.immediate) {
            val job = loading.getOrPut(key) { app.async(network) { runCatching { make() }.getOrNull() } }
            try {
                job.await()?.also { memory.put(key, it) }
            } finally {
                if (job.isCompleted) loading.remove(key, job)
            }
        }
    }

    private suspend fun fetch(address: String, pixels: Int): Bitmap? {
        val path = if (address.startsWith("navidrome:") || address.startsWith("shared:")) Core.call("cover", "address" to address) as String else address.takeIf { it.startsWith("file://") }?.removePrefix("file://")
        if (path != null) return File(path).readBytes().let { BitmapFactory.decodeByteArray(it, 0, it.size, options(it, pixels)) }
        val name = MessageDigest.getInstance("SHA-1").digest(address.toByteArray()).joinToString("") { "%02x".format(it) }
        val file = File(folder, name)
        if (file.exists()) {
            BitmapFactory.decodeFile(file.path, options(file.readBytes(), pixels))?.let {
                file.setLastModified(System.currentTimeMillis())
                return it
            }
        }
        val connection = URL(address).openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 15_000
        val bytes = try {
            if (connection.responseCode != 200) return null
            connection.inputStream.use { it.readBytes() }
        } finally {
            connection.disconnect()
        }
        val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options(bytes, pixels)) ?: return null
        // Moved into place whole, so a cut-off picture never stays.
        val part = File.createTempFile("part", null, folder)
        part.writeBytes(bytes)
        part.renameTo(file)
        return image
    }

    /** Pictures from elsewhere come in their own size: halved until just big enough. */
    private fun options(bytes: ByteArray, pixels: Int) = BitmapFactory.Options().apply {
        inJustDecodeBounds = true
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, this)
        inJustDecodeBounds = false
        inSampleSize = 1
        while (minOf(outWidth, outHeight) / (inSampleSize * 2) >= pixels) inSampleSize *= 2
    }

    /** Three box blurs look like a soft one. A little more colour, as Apple's covers have behind them. */
    private fun blur(image: Bitmap): Bitmap {
        val w = image.width
        val h = image.height
        var from = IntArray(w * h)
        image.getPixels(from, 0, w, 0, 0, w, h)
        var to = IntArray(w * h)
        val radius = maxOf(1, w / 11)
        fun pass(length: Int, lines: Int, step: Int, line: Int) {
            for (l in 0 until lines) {
                fun at(i: Int) = from[l * line + i.coerceIn(0, length - 1) * step]
                var r = 0; var g = 0; var b = 0
                for (i in -radius..radius) { val c = at(i); r += c shr 16 and 255; g += c shr 8 and 255; b += c and 255 }
                val n = radius * 2 + 1
                for (i in 0 until length) {
                    to[l * line + i * step] = -0x1000000 or (r / n shl 16) or (g / n shl 8) or (b / n)
                    val out = at(i - radius); val into = at(i + radius + 1)
                    r += (into shr 16 and 255) - (out shr 16 and 255)
                    g += (into shr 8 and 255) - (out shr 8 and 255)
                    b += (into and 255) - (out and 255)
                }
            }
            val swap = from; from = to; to = swap
        }
        repeat(3) { pass(w, h, 1, w); pass(h, w, w, 1) }
        for (i in from.indices) {
            val c = from[i]
            val r = c shr 16 and 255; val g = c shr 8 and 255; val b = c and 255
            val grey = 0.213f * r + 0.715f * g + 0.072f * b
            fun more(v: Int) = (grey + (v - grey) * 1.3f).toInt().coerceIn(0, 255)
            from[i] = -0x1000000 or (more(r) shl 16) or (more(g) shl 8) or more(b)
        }
        return Bitmap.createBitmap(from, w, h, Bitmap.Config.ARGB_8888)
    }
}

/** The picture at an address; null until it is there. */
@Composable
fun rememberCover(url: String?, pixels: Int): ImageBitmap? {
    var image by remember(url, pixels) { mutableStateOf(Images.ready(url, pixels)) }
    LaunchedEffect(url, pixels) { if (image == null) image = Images.load(url, pixels) }
    return remember(image) { image?.asImageBitmap() }
}

@Composable
fun rememberBlurred(url: String?): ImageBitmap? {
    var image by remember(url) { mutableStateOf(Images.readyBlurred(url)) }
    LaunchedEffect(url) { if (image == null) image = Images.blurred(url) }
    return remember(image) { image?.asImageBitmap() }
}

@Composable
fun Picture(image: ImageBitmap?, modifier: Modifier, scale: ContentScale = ContentScale.Crop) {
    if (image != null) Image(image, null, modifier, contentScale = scale)
}
