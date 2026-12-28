package com.anora.music

import android.content.Context
import android.content.Intent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

const val DISCORD = "https://discord.gg/P4dJtnqy7D"

/** `new` is a later version than `old`: 1.10.0 comes after 1.9.1. */
fun isNewer(new: String, old: String): Boolean {
    fun parts(version: String): List<Int>? = version.removePrefix("v").split('.').map { it.toIntOrNull() ?: return null }
    val (a, b) = (parts(new) ?: return false) to (parts(old) ?: return false)
    for (i in 0 until maxOf(a.size, b.size)) a.getOrElse(i) { 0 }.compareTo(b.getOrElse(i) { 0 }).let { if (it != 0) return it > 0 }
    return false
}

/** Saves `from` as `file`, only when it has the SHA-256 it should have. */
fun saveChecked(from: InputStream, file: File, sha256: String, wrote: (Long) -> Unit = {}) {
    val hash = MessageDigest.getInstance("SHA-256")
    var size = 0L
    file.outputStream().use { out ->
        val piece = ByteArray(64 * 1024)
        while (true) {
            val n = from.read(piece)
            if (n < 0) break
            out.write(piece, 0, n)
            hash.update(piece, 0, n)
            size += n
            wrote(size)
        }
    }
    if (hash.digest().joinToString("") { "%02x".format(it) } != sha256) {
        file.delete()
        error("The download doesn't match Anora's release, so it was thrown away. Try again later.")
    }
}

/** New versions from Anora's releases on GitHub. Android asks before it installs one, and only takes one signed with this app's key. */
object Updates {
    class Release(val version: String, val address: String, val sha256: String, val size: Long)

    var ready by mutableStateOf<Release?>(null); private set
    /** How much is downloaded in percent, or -1 when nothing is. */
    var progress by mutableIntStateOf(-1); private set

    fun current(context: Context) = context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "0"

    private fun connect(address: String) = (URL(address).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 30_000
        setRequestProperty("User-Agent", "Anora")
        if (responseCode != 200) error("GitHub couldn't be reached. Try again later.")
    }

    suspend fun check(context: Context) {
        val text = withContext(Dispatchers.IO) { connect("https://api.github.com/repos/skidium/Anora/releases/latest").inputStream.use { it.readBytes().decodeToString() } }
        val release = JSONObject(text)
        val version = release.getString("tag_name").removePrefix("v")
        val files = release.getJSONArray("assets")
        val file = (0 until files.length()).map(files::getJSONObject).firstOrNull { it.getString("name").endsWith(".apk") }
        val address = file?.optString("browser_download_url").orEmpty()
        val sha256 = file?.optString("digest").orEmpty()
        ready = if (file != null && isNewer(version, current(context)) && address.startsWith("https://github.com/skidium/Anora/") && sha256.startsWith("sha256:"))
            Release(version, address, sha256.removePrefix("sha256:"), file.getLong("size")) else null
    }

    fun install(context: Context) = act {
        val release = ready ?: return@act
        if (progress >= 0) return@act
        progress = 0
        try {
            val file = File(File(context.cacheDir, "update").apply { mkdirs() }, "Anora.apk")
            withContext(Dispatchers.IO) {
                connect(release.address).inputStream.use { from -> saveChecked(from, file, release.sha256) { progress = (it * 100 / release.size).toInt().coerceAtMost(100) } }
            }
            val shared = FileProvider.getUriForFile(context, context.packageName + ".files", file)
            context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(shared, "application/vnd.android.package-archive").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK))
        } finally {
            progress = -1
        }
    }
}
