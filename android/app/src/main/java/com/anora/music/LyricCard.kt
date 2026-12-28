package com.anora.music

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Lets the listener send a few lines of a song as a picture, starting with the one that was held. */
fun shareLyrics(track: Track, lines: List<LyricLine>, first: Int) {
    val texts = lines.drop(first).map { it.text }.filter { it.isNotBlank() }.take(5)
    if (texts.isEmpty()) return
    Card.open = {
        val context = LocalContext.current
        var count by remember { mutableIntStateOf(1) }
        var picture by remember { mutableStateOf<Bitmap?>(null) }
        LaunchedEffect(count) { picture = lyricPicture(context, track, texts.take(count)) }
        Card.Body("Share Lyrics", null) {
            picture?.let { Image(it.asImageBitmap(), texts.take(count).joinToString("\n"), Modifier.fillMaxWidth().aspectRatio(it.width / it.height.toFloat()).clip(RoundedCornerShape(16.dp))) }
            if (texts.size > 1) Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text("Lines", 16, Modifier.padding(start = 8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (n in 1..texts.size) Box(Modifier.size(40.dp).tap(label = "$n lines") { count = n }, Alignment.Center) { Text("$n", 17, weight = Bold, color = if (n == count) Ink.accent else Ink.secondary) }
                }
            }
            Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(10.dp)) {
                Capsule("Cancel", Modifier.weight(1f), plain = true) { Card.close() }
                Capsule("Share", Modifier.weight(1f), enabled = picture != null) {
                    val image = picture
                    Card.close()
                    if (image != null) act { send(context, image) }
                }
            }
        }
    }
}

private suspend fun send(context: Context, image: Bitmap) {
    val file = File(context.cacheDir, "share/lyrics.png")
    withContext(Dispatchers.IO) {
        file.parentFile!!.mkdirs()
        file.outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
    val address = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, address).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = android.content.ClipData.newRawUri(null, address)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** The words over the blurred cover, with the song under them. */
private suspend fun lyricPicture(context: Context, track: Track, lines: List<String>): Bitmap {
    val cover = Images.load(track.thumbnail, 544)
    val back = Images.blurred(track.thumbnail)
    return withContext(Dispatchers.Default) {
        val width = 1080
        val edge = 84f
        val bold = Typeface.createFromAsset(context.assets, "AnoraSFProDisplay-Bold.ttf")
        fun paint(size: Float, alpha: Int, face: Typeface) = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply { textSize = size; color = -1; this.alpha = alpha; typeface = face }
        val words = lines.joinToString("\n").let {
            StaticLayout.Builder.obtain(it, 0, it.length, paint(if (lines.size > 3) 66f else 78f, 255, bold), (width - 2 * edge).toInt()).setLineSpacing(0f, 1.12f).setAlignment(Layout.Alignment.ALIGN_NORMAL).build()
        }
        val height = maxOf(1080, (words.height + 2 * edge + 220).toInt())
        val out = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(out)
        canvas.drawColor(0xFF2C2C2E.toInt())
        val smooth = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        // Drawn wider than the picture, so a square cover fills a tall one too.
        if (back != null) canvas.drawBitmap(back, null, RectF((width - height) / 2f, 0f, (width + height) / 2f, height.toFloat()), smooth)
        canvas.drawColor(0x59000000)
        canvas.save()
        canvas.translate(edge, edge)
        words.draw(canvas)
        canvas.restore()
        val top = height - edge - 132
        var left = edge
        if (cover != null) {
            val box = RectF(edge, top, edge + 132, top + 132)
            canvas.save()
            canvas.clipPath(android.graphics.Path().apply { addRoundRect(box, 16f, 16f, android.graphics.Path.Direction.CW) })
            canvas.drawBitmap(cover, null, box, smooth)
            canvas.restore()
            left += 132 + 32
        }
        val name = paint(42f, 255, bold)
        val artist = paint(38f, 178, bold)
        val room = width - edge - left - 170
        canvas.drawText(TextUtils.ellipsize(track.title, name, room, TextUtils.TruncateAt.END).toString(), left, top + 58, name)
        canvas.drawText(TextUtils.ellipsize(track.artistLine, artist, room, TextUtils.TruncateAt.END).toString(), left, top + 110, artist)
        val sign = paint(38f, 150, bold).apply { textAlign = Paint.Align.RIGHT }
        canvas.drawText("Anora", width - edge, top + 84, sign)
        out
    }
}
