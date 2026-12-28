package com.anora.music

import android.content.Context
import android.graphics.SurfaceTexture
import android.media.MediaPlayer
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Log
import android.view.Surface
import android.view.TextureView
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.CancellationException

/** Whether what is loaded now costs none of the listener's mobile data. */
fun freeNetwork(context: Context): Boolean {
    val networks = context.getSystemService(ConnectivityManager::class.java)
    return networks.getNetworkCapabilities(networks.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) == true
}

/** The album's cover as Apple Music moves it, over the still one. Nothing where there is none. */
@Composable
fun MovingCover(track: Track, playing: Boolean) {
    val context = LocalContext.current
    var file by remember(track.id) { mutableStateOf<String?>(null) }
    val wanted = Settings.moving
    LaunchedEffect(track.id, wanted, playing) {
        if (wanted == "off") file = null
        if (file != null || !playing || wanted == "off" || wanted == "wifi" && !freeNetwork(context)) return@LaunchedEffect
        file = try {
            Core.call("moving_cover", "track" to Settings.edited(track).json) as? String
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // The still cover is there; nothing to tell the listener.
            Log.w("Anora", "no moving cover", e)
            null
        }
    }
    val path = file ?: return
    key(path) {
        var ready by remember { mutableStateOf(false) }
        val alpha by animateFloatAsState(if (ready) 1f else 0f)
        AndroidView(
            { CoverVideo(it, path) { ready = it } },
            Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha },
            onRelease = { it.close() },
        ) { it.playing = playing }
    }
}

private class CoverVideo(context: Context, private val path: String, private val shown: (Boolean) -> Unit) : TextureView(context), TextureView.SurfaceTextureListener {
    private var player: MediaPlayer? = null
    private var prepared = false
    var playing = false
        set(value) { field = value; follow() }

    init {
        isOpaque = false
        surfaceTextureListener = this
    }

    private fun follow() { if (prepared) player?.run { if (playing) start() else if (isPlaying) pause() } }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        val new = MediaPlayer()
        player = new
        try {
            new.setDataSource(path)
            // The player keeps the surface; this handle isn't needed after it.
            Surface(texture).let { new.setSurface(it); it.release() }
            new.isLooping = true
            new.setVolume(0f, 0f)
            new.setOnPreparedListener { prepared = true; follow() }
            new.setOnInfoListener { _, what, _ -> if (what == MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START) shown(true); false }
            new.setOnErrorListener { _, what, extra -> Log.w("Anora", "moving cover stopped: $what $extra"); close(); true }
            new.prepareAsync()
        } catch (e: java.io.IOException) {
            Log.w("Anora", "moving cover not opened", e)
            close()
        }
    }

    fun close() {
        prepared = false
        player?.release()
        player = null
        shown(false)
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {}
    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {}
    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean { close(); return true }
}
