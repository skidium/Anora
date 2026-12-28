package com.anora.music

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.util.lerp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin
import kotlin.math.sqrt
import kotlinx.coroutines.delay

/** When each line lights up: a little early, but not before the one ahead of it ends. */
fun lightTimes(starts: List<Double>, ends: List<Double?>) = starts.mapIndexed { i, start ->
    val gap = if (i == 0) 300.0 else start - (ends[i - 1] ?: (start - 300))
    start - gap.coerceIn(0.0, 300.0)
}

/** How far a glide of iOS's spring (0.628 s, bounce 0.1) still has to go, from 1 to 0. */
fun glideLeft(seconds: Float): Float {
    if (seconds <= 0) return 1f
    val w = 2 * PI / 0.628
    val wd = w * sqrt(1 - 0.9 * 0.9)
    return (exp(-0.9 * w * seconds) * (cos(wd * seconds) + 0.9 * w / wd * sin(wd * seconds))).toFloat()
}

/** Moves the lines to where they belong; each one starts a little after the one above. */
private class Glide(count: Int) {
    val tops = FloatArray(count)
    private val from = FloatArray(count)
    private var first = 0
    private var elapsed by mutableFloatStateOf(9f)

    fun offset(line: Int) = if (elapsed > 3f) 0f else from[line] * glideLeft(elapsed - (line - first).coerceIn(0, 12) * 0.05f)

    suspend fun go(scroll: ScrollState, to: Int, line: Int, smooth: Boolean) {
        val before = scroll.value
        val held = FloatArray(from.size) { offset(it) }
        scroll.scrollTo(to)
        if (!smooth) { elapsed = 9f; return }
        for (i in from.indices) from[i] = held[i] + (scroll.value - before)
        first = line
        elapsed = 0f
        var last = withFrameNanos { it }
        while (elapsed <= 2f) withFrameNanos { elapsed += (it - last) / 1e9f; last = it }
        elapsed = 9f
    }
}

/** Where the words are in the song, in milliseconds. */
private fun sungAt() = (Player.position() - Settings.lyricsLate) * 1000

/** The words. `controls` is 1 while the player's controls are under them, which take all but `room`. */
@Composable
fun LyricsPanel(room: Dp, controls: Float, onControls: (Boolean) -> Unit) {
    val lyrics = Player.lyrics
    if (lyrics == null || lyrics.lines.isEmpty()) return Box(Modifier.fillMaxWidth().height(room), Alignment.Center) {
        var late by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) { delay(1000); late = true }
        if (Player.lyricsLoading) { if (late) Spinner(30.dp, Color.White) } else Column(Modifier.padding(40.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
            Text(if (Settings.lyrics) "No Lyrics" else "Lyrics Are Off", 22, weight = Bold, color = Color.White)
            Text(if (Settings.lyrics) "Nobody has written down this song's words yet." else "Turn them on in Library, under Settings.", 15, color = Color.White.copy(0.6f), lines = 3, align = TextAlign.Center)
        }
    }
    val lines = lyrics.lines
    val density = LocalDensity.current
    key(lyrics) {
        val scroll = remember { ScrollState(0) }
        val glide = remember { Glide(lines.size) }
        val times = remember { lightTimes(lines.map { it.start }, lines.map { it.end }) }
        val now = remember { mutableDoubleStateOf(sungAt()) }
        var active by remember { mutableIntStateOf(-1) }
        var browsing by remember { mutableIntStateOf(0) }
        var smooth by remember { mutableStateOf(false) }
        if (lyrics.synced) LaunchedEffect(Unit) {
            while (true) withFrameNanos {
                val at = sungAt()
                if (abs(at - now.doubleValue) >= 1000) smooth = false
                now.doubleValue = at
                val next = times.indexOfLast { it <= at }
                if (next != active) active = next
            }
        }
        val rest = lines.getOrNull(active)?.litFrom?.coerceIn(0, active) ?: 0
        LaunchedEffect(rest, browsing > 0) {
            if (!lyrics.synced || browsing > 0) return@LaunchedEffect
            if (!smooth) withFrameNanos {}
            val go = smooth
            smooth = true
            glide.go(scroll, (glide.tops[rest] - with(density) { 57.dp.toPx() }).toInt().coerceAtLeast(0), rest, go)
        }
        LaunchedEffect(browsing) { if (browsing > 0) { delay(4000); browsing = 0 } }
        val touch = remember {
            object : NestedScrollConnection {
                override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                    if (source == NestedScrollSource.UserInput) {
                        browsing++
                        if (available.y < -4) onControls(false) else if (available.y > 4) onControls(true)
                    }
                    return Offset.Zero
                }

                // The card under the words must not follow a finger that scrolls them.
                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) = available
            }
        }
        BoxWithConstraints(Modifier.padding(top = 86.dp).fillMaxSize()) {
            val end = lerp((room - 86.dp) / maxHeight, 1f, 1 - controls).coerceIn(0.3f, 1f)
            Column(
                Modifier.fillMaxSize().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
                    drawContent()
                    drawRect(Brush.verticalGradient(0f to Color.Transparent, 0.08f to Color.Black, end * 0.82f to Color.Black, end to Color.Transparent), blendMode = BlendMode.DstIn)
                }.nestedScroll(touch).clickable(null, null, onClickLabel = "Show the controls") { onControls(true) }.verticalScroll(scroll),
            ) {
                Spacer(Modifier.height(57.dp))
                for ((i, line) in lines.withIndex()) {
                    val lit = !lyrics.synced || active >= 0 && i in rest..active
                    Box(
                        Modifier.fillMaxWidth().onPlaced { glide.tops[i] = it.positionInParent().y }.graphicsLayer { translationY = glide.offset(i) }
                            .combinedClickable(null, null, onClickLabel = if (lyrics.synced) "Play from here" else null, onLongClickLabel = "Share", onLongClick = { Player.track?.let { shareLyrics(it, lines, i) } }) {
                                if (lyrics.synced) { browsing = 0; Player.seek(line.start / 1000 + Settings.lyricsLate) } else onControls(true)
                            }
                            .padding(start = if (line.trailing) 56.dp else 32.dp, end = if (line.trailing) 32.dp else 56.dp, bottom = 26.dp),
                    ) { LineView(line, lyrics.translated.getOrNull(i).orEmpty(), lit, if (lit) 0 else abs(i - rest), browsing > 0, now) }
                }
                if (lyrics.label.isNotEmpty()) Text("Lyrics from ${lyrics.label}", 13, Modifier.padding(horizontal = 32.dp), color = Color.White.copy(0.5f))
                Spacer(Modifier.height(if (lyrics.synced) 460.dp else this@BoxWithConstraints.maxHeight * (1 - end) + 60.dp))
            }
        }
    }
}

@Composable
private fun LineView(line: LyricLine, translated: String, lit: Boolean, away: Int, browsing: Boolean, now: State<Double>) {
    val dim by animateFloatAsState(if (lit || !browsing) 0f else 1f, tween(250))
    val on by animateFloatAsState(if (lit) 1f else 0f, tween(if (lit) 200 else 350))
    val size by animateFloatAsState(if (lit) 1f else 0.98f, bouncy(0.5))
    val blur by animateFloatAsState(if (away == 0 || browsing || !Settings.dimLyrics) 0f else minOf(4f, 0.9f + 0.4f * away), tween(300))
    Box(
        Modifier.fillMaxWidth().graphicsLayer {
            scaleX = size; scaleY = size
            transformOrigin = TransformOrigin(if (line.trailing) 1f else 0f, 0.5f)
            renderEffect = if (blur > 0.05f) blur.dp.toPx().let { BlurEffect(it, it) } else null
        },
    ) {
        if (line.text.isBlank()) return@Box Dots(line, lit, now)
        val low = if (Settings.dimLyrics) 0.15f else 0.39f
        val base = { lerp(lerp(low, 0.39f, dim), 0.39f, on) }
        val big = when (Settings.lyricsSize) { "small" -> 28; "large" -> 40; else -> 34 }
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
            Words(line.text, line.words, big, line.trailing, now, base) { on }
            if (line.adlib.isNotEmpty()) Words(line.adlib, line.adlibWords, big * 20 / 34, line.trailing, now, { base() * 0.7f }) { on * 0.7f }
            if (translated.isNotEmpty()) Text(translated, big * 19 / 34, Modifier.fillMaxWidth().graphicsLayer { alpha = lerp(base(), 0.75f, on) }, Bold, Color.White, lines = 6, align = if (line.trailing) TextAlign.End else TextAlign.Start)
        }
    }
}

/** Where a word sits in its line, and when it is sung. */
private class Span(val from: Int, val to: Int, val start: Double, val end: Double) {
    fun done(at: Double) = ((at - start) / (end - start).coerceAtLeast(1.0)).toFloat().coerceIn(0f, 1f)
}

/** How far a word's `letter` has risen, from 0 to 1: it takes 0.8 s from when the light reaches it, as on the desktop. */
fun letterLift(at: Double, start: Double, end: Double, letter: Int, count: Int): Float {
    val gone = ((at - start - (end - start) * letter / count) / 800).toFloat().coerceIn(0f, 1f)
    return 1 - (1 - gone) * (1 - gone) * (1 - gone)
}

private fun spans(text: String, words: List<LyricWord>): List<Span> {
    var at = 0
    return words.mapNotNull { word ->
        val part = word.text.trim('(', ')', ' ')
        val from = if (part.isEmpty()) -1 else text.indexOf(part, at)
        if (from < 0) null else Span(from, from + part.length, word.start, word.end).also { at = it.to }
    }
}

/** Text that lights up from left to right as it is sung, row after row. */
@Composable
private fun Words(text: String, words: List<LyricWord>, size: Int, trailing: Boolean, now: State<Double>, base: () -> Float, lit: () -> Float) {
    val spans = remember(text, words) { spans(text, words) }
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    BasicText(
        text,
        Modifier.fillMaxWidth().drawWithContent {
            val layout = laid ?: return@drawWithContent
            val on = lit()
            if (on <= 0f || spans.isEmpty()) {
                drawText(layout, Color.White, alpha = base())
                if (on > 0f) drawText(layout, Color.White, alpha = on)
                return@drawWithContent
            }
            val feather = 14.dp.toPx()
            val at = now.value
            for (row in 0 until layout.lineCount) {
                val first = layout.getLineStart(row)
                val last = layout.getLineEnd(row, true)
                fun x(letter: Int) = if (letter >= last) layout.getLineRight(row) else layout.getHorizontalPosition(letter, true)
                val inside = spans.filter { it.from in first until last }
                val current = inside.lastOrNull { it.start <= at }
                val wipe = current?.let {
                    val edge = lerp(x(it.from), x(it.to), it.done(at)) + if (it.done(at) == 1f && it === inside.last()) feather else 0f
                    Brush.horizontalGradient(listOf(Color.White, Color.Transparent), edge - feather / 2, edge + feather / 2)
                }
                fun part(left: Float, right: Float, lift: Float) = clipRect(left, layout.getLineTop(row) - 4.dp.toPx(), right, layout.getLineBottom(row)) {
                    translate(top = -3.dp.toPx() * lift * on) {
                        clipRect(-feather, layout.getLineTop(row), this.size.width + feather, layout.getLineBottom(row)) {
                            drawText(layout, Color.White, alpha = base())
                            if (wipe != null) drawText(layout, wipe, alpha = on)
                        }
                    }
                }
                if (!Settings.letters) { part(-feather, this.size.width + feather, 0f); continue }
                // Letters at the same height are drawn in one go, so only the few that are rising cost anything.
                var from = -feather
                var height = -1f
                for (span in inside) for (letter in span.from until minOf(span.to, last)) {
                    val lift = letterLift(at, span.start, span.end, letter - span.from, span.to - span.from)
                    if (lift == height) continue
                    if (height >= 0) { val to = x(letter); part(from, to, height); from = to }
                    height = lift
                }
                part(from, this.size.width + feather, height.coerceAtLeast(0f))
            }
        },
        style = TextStyle(Color.White, size.sp, Bold, fontFamily = font(), lineHeight = (size * 1.2f).sp, textAlign = if (trailing) TextAlign.End else TextAlign.Start),
        onTextLayout = { laid = it },
    )
}

/** Three dots that fill during a break without words. */
@Composable
private fun Dots(line: LyricLine, lit: Boolean, now: State<Double>) {
    // shortcut: the dots keep their room while hidden, let it close when the page's glide can follow changing heights
    val alpha by animateFloatAsState(if (lit) 1f else 0f, tween(300))
    val length = ((line.end ?: line.start) - line.start).coerceAtLeast(1.0)
    Row(
        Modifier.height(20.dp).graphicsLayer {
            this.alpha = alpha
            val breath = 1 + 0.08f * sin(now.value / 1000 * PI).toFloat()
            scaleX = breath; scaleY = breath
        },
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        for (i in 0 until 3) Box(
            Modifier.size(13.dp).graphicsLayer { this.alpha = lerp(0.25f, 1f, (((now.value - line.start) / length * 3).toFloat() - i).coerceIn(0f, 1f)) }.background(Color.White, CircleShape),
        )
    }
}
