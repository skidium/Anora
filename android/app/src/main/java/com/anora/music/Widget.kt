package com.anora.music

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Shader
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.widget.RemoteViews
import kotlinx.coroutines.launch

/** The song on the home screen, with its buttons. */
class Widget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = show(context)

    companion object {
        private var cover: Pair<String, Bitmap>? = null

        fun show(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            val name = ComponentName(context, Widget::class.java)
            if (manager.getAppWidgetIds(name).isEmpty()) return
            val track = Player.track
            val art = cover?.takeIf { it.first == track?.thumbnail }?.second
            val views = RemoteViews(context.packageName, R.layout.widget)
            views.setTextViewText(R.id.title, track?.title ?: "Not Playing")
            views.setTextViewText(R.id.artist, track?.artistLine ?: "Anora")
            if (art != null) views.setImageViewBitmap(R.id.cover, art) else views.setImageViewResource(R.id.cover, R.drawable.widget_cover)
            views.setImageViewResource(R.id.toggle, if (Player.playing) R.drawable.pause else R.drawable.play)
            views.setContentDescription(R.id.toggle, if (Player.playing) "Pause" else "Play")
            for ((id, action) in listOf(R.id.back to "Previous", R.id.toggle to "Toggle", R.id.next to "Next")) {
                views.setOnClickPendingIntent(id, PendingIntent.getForegroundService(context, id, Intent(action, null, context, PlaybackService::class.java), PendingIntent.FLAG_IMMUTABLE))
            }
            views.setOnClickPendingIntent(R.id.widget, PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            manager.updateAppWidget(name, views)
            if (track?.thumbnail != null && art == null) app.launch {
                val image = Images.load(track.thumbnail, 240) ?: return@launch
                cover = track.thumbnail to rounded(image)
                if (Player.track?.thumbnail == track.thumbnail) show(context)
            }
        }

        /** A video's wide picture is cut to a square. Only Android 12 and newer can round a widget's picture by itself. */
        private fun rounded(image: Bitmap): Bitmap {
            val side = minOf(image.width, image.height)
            val out = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888)
            val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { shader = BitmapShader(Bitmap.createBitmap(image, (image.width - side) / 2, (image.height - side) / 2, side, side), Shader.TileMode.CLAMP, Shader.TileMode.CLAMP) }
            val round = side * 0.13f
            Canvas(out).drawRoundRect(0f, 0f, side.toFloat(), side.toFloat(), round, round, paint)
            return out
        }
    }
}

/** Play and pause among the quick settings. */
class PlayTile : TileService() {
    companion object {
        private var open: PlayTile? = null
        fun show() { open?.draw() }
    }

    override fun onStartListening() { open = this; draw() }
    override fun onStopListening() { open = null }

    override fun onClick() {
        try {
            startForegroundService(Intent("Toggle", null, this, PlaybackService::class.java))
        } catch (e: IllegalStateException) {
            // Android wants the app opened first.
            Player.toggle()
        }
    }

    private fun draw() {
        val tile = qsTile ?: return
        tile.state = if (Player.playing) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.label = Player.track?.title ?: "Anora"
        tile.updateTile()
    }
}
