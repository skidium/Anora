package com.anora.music

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.util.Log
import kotlinx.coroutines.launch

/** Keeps the music going with the app closed, and puts it on the lock screen and in the notifications. */
class PlaybackService : Service() {
    private lateinit var session: MediaSession
    private var cover: Pair<String, Bitmap>? = null

    companion object {
        private const val CHANNEL = "playing"
        private const val ID = 1
        private var running = false

        fun start(context: Context) {
            if (running) return
            try {
                context.startForegroundService(Intent(context, PlaybackService::class.java))
            } catch (e: IllegalStateException) {
                // Android refuses this with the app in the background. The song still plays, until Android wants the memory.
                Log.w("Anora", "no background playback", e)
            }
        }
    }

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        running = true
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Playing", NotificationManager.IMPORTANCE_LOW))
        session = MediaSession(this, "Anora")
        session.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = Player.resume()
            override fun onPause() = Player.pause()
            override fun onStop() = Player.pause()
            override fun onSkipToNext() = Player.next()
            override fun onSkipToPrevious() = Player.back()
            override fun onSeekTo(position: Long) = Player.seek(position / 1000.0)
            override fun onCustomAction(action: String, extras: Bundle?) {
                Player.track?.let(Library::toggle)
            }
        })
        session.isActive = true
        Player.onChange = ::show
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android wants this within seconds of the start, also before there is a song.
        if (Build.VERSION.SDK_INT >= 29) startForeground(ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        else startForeground(ID, notification())
        val action = intent?.action
        // A button on the home screen may be what starts the app.
        if (action != null) app.launch {
            Player.ready.join()
            when (action) {
                "Previous" -> Player.back()
                "Pause" -> Player.pause()
                "Play" -> Player.resume()
                "Next" -> Player.next()
                "Toggle" -> Player.toggle()
            }
            if (Player.track == null) stopSelf()
        }
        show()
        return START_NOT_STICKY
    }

    /** Swiped away from the recent apps: the music goes on, a paused player goes too. */
    override fun onTaskRemoved(intent: Intent?) {
        if (Settings.stopWhenClosed) Player.pause()
        if (Settings.stopWhenClosed || !Player.playing) stopSelf()
    }

    override fun onDestroy() {
        running = false
        Player.onChange = null
        session.release()
        super.onDestroy()
    }

    private fun show() {
        val track = Player.track
        val art = cover?.takeIf { it.first == track?.thumbnail }?.second
        session.setMetadata(MediaMetadata.Builder().apply {
            putString(MediaMetadata.METADATA_KEY_TITLE, track?.title)
            putString(MediaMetadata.METADATA_KEY_ARTIST, track?.artistLine)
            putString(MediaMetadata.METADATA_KEY_ALBUM, track?.album?.name)
            putLong(MediaMetadata.METADATA_KEY_DURATION, (Player.duration * 1000).toLong())
            putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art)
        }.build())
        val state = when {
            Player.state.status == "playing" -> PlaybackState.STATE_PLAYING
            Player.playing -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_PAUSED
        }
        val saved = track?.let(Library::has) == true
        session.setPlaybackState(PlaybackState.Builder()
            .setActions(PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_STOP or
                PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO)
            .addCustomAction("star", "Favourite", if (saved) R.drawable.star_filled else R.drawable.star)
            .setState(state, (Player.position() * 1000).toLong(), if (state == PlaybackState.STATE_PLAYING) 1f else 0f)
            .build())
        getSystemService(NotificationManager::class.java).notify(ID, notification())
        if (track?.thumbnail != null && art == null) app.launch {
            val image = Player.cover(track) ?: return@launch
            if (!running || Player.track?.thumbnail != track.thumbnail) return@launch
            cover = track.thumbnail to image
            show()
        }
    }

    private fun notification(): Notification {
        fun press(name: String, icon: Int) = Notification.Action.Builder(
            Icon.createWithResource(this, icon), name,
            PendingIntent.getService(this, icon, Intent(name, null, this, PlaybackService::class.java), PendingIntent.FLAG_IMMUTABLE),
        ).build()
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.note)
            .setContentTitle(Player.track?.title ?: "Anora")
            .setContentText(Player.track?.artistLine)
            .setLargeIcon(cover?.takeIf { it.first == Player.track?.thumbnail }?.second)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(Player.playing)
            .setContentIntent(PendingIntent.getActivity(this, 0, packageManager.getLaunchIntentForPackage(packageName), PendingIntent.FLAG_IMMUTABLE))
            // Android 13 and newer reads the buttons from the session instead.
            .setActions(press("Previous", R.drawable.back), if (Player.playing) press("Pause", R.drawable.pause) else press("Play", R.drawable.play), press("Next", R.drawable.next))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
    }
}
