package com.anora.music

import android.content.Context
import android.content.Intent
import android.media.MediaRouter2
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.*
import androidx.compose.foundation.MarqueeSpacing
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

enum class Panel { Cover, Lyrics, Queue }

/** The card's shape: part of its full size, with round corners. */
private class CardShape(val width: Float, val height: Float, val radius: Float) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density) =
        Outline.Rounded(RoundRect(Rect(0f, 0f, width, height), CornerRadius(radius)))
}

/** The player: the small bar above the tabs, which grows into the whole screen. */
@Composable
fun NowPlaying(bars: BarsPlace, width: Dp, height: Dp) {
    val density = LocalDensity.current
    val w = with(density) { width.toPx() }
    val h = with(density) { height.toPx() }
    val open = Nav.player && Player.track != null
    val shown = remember { Animatable(0f) }
    val pull = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    // The large player goes once the bar has settled.
    var large by remember { mutableStateOf(false) }
    LaunchedEffect(open) {
        if (open) {
            large = true
            launch { pull.snapTo(0f) }
            shown.animateTo(1f, bouncy(0.38))
        } else {
            shown.animateTo(0f, bouncy(0.36, 0.14))
            pull.snapTo(0f)
            large = false
        }
    }
    BackHandler(open) { Nav.player = false }
    val left = with(density) { bars.miniX.toPx() }
    val top = with(density) { bars.miniY.toPx() }
    val miniWidth = with(density) { bars.miniWidth.toPx() }
    val miniHeight = with(density) { MiniHeight.toPx() }

    Box(Modifier.fillMaxSize().graphicsLayer { alpha = 0.35f * shown.value.coerceIn(0f, 1f) * (1 - pull.value / h).coerceIn(0f, 1f) }.background(Color.Black))
    // The bar's glass, under the card while that is only a bar.
    Box(Modifier.offset(bars.miniX, bars.miniY).size(bars.miniWidth, MiniHeight).graphicsLayer { alpha = (1 - shown.value * 6).coerceIn(0f, 1f) }.glass())
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            val s = shown.value
            val c = s.coerceIn(0f, 1f)
            translationX = lerp(left, 0f, c)
            translationY = lerp(top, pull.value, s)
            val corner = lerp(miniHeight / 2, minOf(40.dp.toPx(), pull.value * 2), c)
            shape = CardShape(lerp(miniWidth, w, c), lerp(miniHeight, h, c), corner)
            clip = true
        }.pointerInput(open) {
            if (!open) return@pointerInput
            val speed = VelocityTracker()
            detectVerticalDragGestures(
                onDragStart = { speed.resetTracking() },
                onDragEnd = {
                    val fling = speed.calculateVelocity().y
                    if (pull.value + fling * 0.15f > size.height * 0.3f) Nav.player = false else scope.launch { pull.animateTo(0f, bouncy(0.35)) }
                },
                onDragCancel = { scope.launch { pull.animateTo(0f, bouncy(0.35)) } },
            ) { change, by ->
                change.consume()
                // The card moves under the finger, so its own movement is added back.
                speed.addPosition(change.uptimeMillis, change.position + Offset(0f, pull.value))
                scope.launch { pull.snapTo((pull.value + by).coerceAtLeast(0f)) }
            }
        },
    ) {
        if (large) Large(shown, width, height, w)
        if (!open || shown.value < 0.5f) Mini(shown, bars.miniWidth)
        if (Player.track != null) CardCover(shown, width, height, w)
    }
}

/** Songs side by side on a strip that only ever moves on; [turn] is the place in view, between two while moving. */
private class Reel {
    var songs by mutableStateOf(mapOf<Int, Track?>())
    var at by mutableIntStateOf(0)
    val turn = Animatable(0f)
    val track get() = songs[at]

    fun items(or: Track?) = if (songs.isEmpty()) listOf(at to or) else songs.toSortedMap().map { it.key to it.value }
    fun refresh(track: Track?) { songs = songs + (at to track) }
    fun put(track: Track, step: Int) { songs = songs.filterKeys { abs(it - at) <= 1 } + (at + step to track) }
    suspend fun cut(track: Track?) { songs = mapOf(at to track); turn.snapTo(at.toFloat()) }
    suspend fun settle(spec: AnimationSpec<Float>, speed: Float = 0f) { turn.animateTo(at.toFloat(), spec, speed) }
}

/** The song's name and cover with their neighbours, and how far a finger has moved them. */
private class Strip {
    val names = Reel()
    val covers = Reel()
    private var dragging = false
    private var moved = 0f
    /** The queue's entry on show. Its song can still be swapped for the same one found elsewhere. */
    private var shown: String? = null
    /** The entry a swipe has already put on show, until the player gets there. */
    private var sent: String? = null
    private var waiting: Job? = null

    suspend fun changed(to: Track?, slides: Boolean) = coroutineScope {
        val entry = Player.state.entryId
        val same = entry != null && entry == shown
        // The song a swipe is leaving changed: too late to show that.
        if (same && sent != null) return@coroutineScope
        val arrived = entry != null && entry == sent
        shown = entry
        sent = null
        waiting?.cancel()
        val known = names.songs.isNotEmpty()
        if (known && to != null && (same || arrived || to.id == names.track?.id)) {
            // Already there by a swipe, or only its details changed.
            names.refresh(to)
            covers.refresh(to)
            // The slide this news cut short goes on.
            if (same && !dragging) names.settle(bouncy(0.35, threshold = 0.0005f))
        } else if (known && slides && to != null) {
            covers.cut(to)
            slide(names, to, if (Player.forward) 1 else -1)
            names.settle(bouncy(0.35, threshold = 0.0005f))
        } else {
            covers.cut(to)
            names.cut(to)
        }
    }

    private fun slide(reel: Reel, to: Track, step: Int) {
        reel.put(to, step)
        reel.at += step
    }

    /** The song a swipe leads to. Back only starts the song over once it has played for ten seconds. */
    private fun neighbour(forward: Boolean) = if (forward) Player.upcoming.firstOrNull() else if (Player.position() > 10) null else Player.history.lastOrNull()

    fun begin() { dragging = sent == null && Player.track != null; moved = 0f }

    fun follow(by: Float, span: Float, cover: Boolean, scope: CoroutineScope) {
        if (!dragging) return
        moved += by
        val next = neighbour(moved < 0)?.track
        for (reel in if (cover) listOf(names, covers) else listOf(names)) {
            if (reel.songs.isEmpty()) reel.refresh(Player.track)
            if (next != null) reel.put(next, if (moved < 0) 1 else -1)
            // Nothing there: it gives a little.
            val part = moved / span / if (next == null) 3 else 1
            scope.launch(start = CoroutineStart.UNDISPATCHED) { reel.turn.snapTo(reel.at - part) }
        }
    }

    fun release(speed: Float, span: Float, far: Float, cover: Boolean, scope: CoroutineScope) {
        if (!dragging) return
        dragging = false
        val forward = moved < 0
        val end = moved + speed * 0.15f
        val skips = abs(end) > far && (end < 0) == forward
        val next = if (skips) neighbour(forward) else null
        for (reel in if (cover) listOf(names, covers) else listOf(names)) {
            if (next != null) slide(reel, next.track, if (forward) 1 else -1)
            scope.launch { reel.settle(bouncy(if (cover) 0.36 else 0.2, threshold = 0.0005f), if (next != null) -speed / span else 0f) }
        }
        if (next != null) {
            sent = next.id
            waiting?.cancel()
            waiting = scope.launch {
                // Should the player end up elsewhere, so does the name.
                delay(2000)
                if (sent != null) { sent = null; shown = Player.state.entryId; if (Player.track?.id != names.track?.id) { names.cut(Player.track); covers.cut(Player.track) } }
            }
        }
        if (skips) if (forward) Player.next() else Player.back()
    }
}

/** Dragged sideways, the song gives way to the next or the last one. */
@Composable
private fun Modifier.swipesSongs(strip: Strip, span: (Int) -> Float, cover: Boolean = false): Modifier {
    val scope = rememberCoroutineScope()
    return pointerInput(strip) {
        val speed = VelocityTracker()
        fun done(speed: Float, far: Float) = strip.release(speed, span(size.width), far, cover, scope)
        detectHorizontalDragGestures(
            onDragStart = { speed.resetTracking(); strip.begin() },
            onDragEnd = { done(speed.calculateVelocity().x, minOf(120.dp.toPx(), size.width / 2f)) },
            onDragCancel = { done(0f, Float.MAX_VALUE) },
        ) { change, by ->
            change.consume()
            speed.addPosition(change.uptimeMillis, change.position)
            strip.follow(by, span(size.width), cover, scope)
        }
    }
}

/** What the cover does, shared by the parts of the player that move with it. */
private object Stage {
    /** The name and the cover move as one when the cover is swiped. */
    val strip = Strip()
    var panel by mutableStateOf(Panel.Cover)
    /** Where the queue's list has the playing song, from its place at the top; null when it is out of sight. */
    var queueShift by mutableStateOf<Float?>(0f)
    var top by mutableFloatStateOf(0f)
    var height by mutableFloatStateOf(0f)
}

/** The playing song fades as the queue's list carries it over the top. */
private fun Density.shownAt(shift: Float?) = if (shift == null) 0f else (1 + shift / 60.dp.toPx()).coerceIn(0f, 1f)

@Composable
private fun Mini(shown: Animatable<Float, AnimationVector1D>, width: Dp) {
    val track = Player.track
    val strip = remember { Strip() }
    LaunchedEffect(track) { strip.changed(track, true) }
    Row(
        Modifier.size(width, MiniHeight).graphicsLayer { alpha = (1 - shown.value * 5).coerceIn(0f, 1f) }
            .clickable(null, null, track != null, "Open the player") { Nav.player = true }.padding(start = 16.dp, end = 8.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(30.dp)) { if (track == null) Box(Modifier.fillMaxSize().background(Ink.fill, RoundedCornerShape(6.dp)), Alignment.Center) { Icon("lucide-music", 16.dp, Ink.secondary) } }
        Swiped(strip, Modifier.weight(1f)) { shownTrack ->
            Column {
                Text(shownTrack?.title ?: "Not Playing", 13, weight = Semibold)
                if (shownTrack != null) Text(shownTrack.artistLine, 12, color = Ink.secondary)
            }
        }
        Box(Modifier.size(44.dp).tap(track != null, if (Player.playing) "Pause" else "Play") { Player.toggle() }, Alignment.Center) {
            Icon(if (Player.playing) "t-pause" else "t-play", 25.dp, if (track == null) Ink.tertiary else Ink.primary, label = if (Player.playing) "Pause" else "Play")
        }
        Box(Modifier.size(46.dp, 44.dp).tap(track != null, "Next") { Player.next() }, Alignment.Center) {
            Icon("t-forward", 27.dp, if (track == null) Ink.tertiary else Ink.primary, label = "Next")
        }
    }
}

/** A name that is pushed aside by the next one. Under a finger they move along with it. */
@Composable
private fun Swiped(strip: Strip, modifier: Modifier = Modifier, content: @Composable (Track?) -> Unit) {
    val gap = with(LocalDensity.current) { 24.dp.toPx() }
    Box(modifier.clipToBounds().swipesSongs(strip, { it + gap })) {
        for ((id, track) in strip.names.items(Player.track)) key(id) {
            Box(Modifier.fillMaxWidth().graphicsLayer { translationX = (id - strip.names.turn.value) * (size.width + gap) }) { content(track) }
        }
    }
}

/** The one cover: small in the bar, large in the player, and small again above the words and the queue. */
@Composable
private fun CardCover(shown: Animatable<Float, AnimationVector1D>, width: Dp, height: Dp, w: Float) {
    val strip = Stage.strip
    LaunchedEffect(Player.track) { strip.changed(Player.track, false) }
    val density = LocalDensity.current
    val compact by animateFloatAsState(if (Stage.panel == Panel.Cover) 0f else 1f, bouncy(0.3))
    val beat by animateFloatAsState(if (Player.playing) 1f else 0.73f, if (Player.playing) bouncy(0.51, 0.42) else bouncy(0.434))
    val stage = with(density) { Stage.height.toDp() }.takeIf { it > 0.dp } ?: (height - 330.dp)
    val side = maxOf(100.dp, minOf(width - 48.dp, stage - 89.dp))
    // The large picture looks jagged drawn small, so where the cover rests small it has its own.
    val rest by remember { derivedStateOf { if (shown.value < 0.05f) 30.dp else if (compact > 0.95f && shown.value > 0.95f) 72.dp else null } }
    // Only the open player's large cover has its neighbours beside it.
    val alone by remember { derivedStateOf { compact > 0f || shown.value < 0.95f } }
    for ((id, track) in strip.covers.items(Player.track)) if (!alone || id == strip.covers.at) key(id) { Box(
        Modifier.size(side).graphicsLayer {
            val s = shown.value.coerceIn(0f, 1f)
            val large = side.toPx()
            val room = Stage.height.takeIf { it > 0 } ?: stage.toPx()
            fun mix(mini: Float, big: Float, small: Float) = lerp(mini, lerp(big, small, compact), s)
            val shift = if (Stage.panel == Panel.Queue) Stage.queueShift else 0f
            val scale = mix(30.dp.toPx(), large * beat, 72.dp.toPx()) / large
            scaleX = scale; scaleY = scale
            translationX = mix(31.dp.toPx(), width.toPx() / 2, 68.dp.toPx()) - large / 2 + (id - strip.covers.turn.value) * w
            translationY = mix(24.dp.toPx(), Stage.top + (room - 89.dp.toPx()) / 2, Stage.top + 40.5.dp.toPx() + (shift ?: 0f)) - large / 2
            alpha = lerp(1f, shownAt(shift), compact)
            shape = RoundedCornerShape(mix(6.dp.toPx(), 10.dp.toPx(), 6.dp.toPx()) / scale)
            clip = true
            shadowElevation = mix(0f, 24.dp.toPx(), 6.dp.toPx()) * (if (beat < 0.8f) 0.5f else 1f)
        }.clickable(null, null, shown.value > 0.5f && Stage.panel != Panel.Cover, "Show the cover") { Stage.panel = Panel.Cover }
            .background(Color.DarkGray),
        Alignment.Center,
    ) {
        val url = track?.thumbnail
        val mini = rememberCover(url, with(density) { 30.dp.roundToPx() })
        val small = rememberCover(url, with(density) { 72.dp.roundToPx() })
        val large = rememberCover(url, 1200)
        val ready = when (rest) { 30.dp -> mini; 72.dp -> small; else -> large } ?: large ?: small ?: mini
        // The last cover stays until the new one is there.
        val last = remember { arrayOf(ready) }
        if (ready != null || url == null) last[0] = ready
        val image = last[0]
        if (image == null) Icon("lucide-music", 80.dp, Color.White.copy(0.4f)) else Picture(image, Modifier.fillMaxSize())
        // Gone where the cover is as small as a letter; it stands still while the player is pulled down.
        if (track != null && id == strip.covers.at && rest != 30.dp) MovingCover(track, Nav.player && compact < 0.5f && Player.playing && Player.visible)
    } }
    // Lies still while the covers move, or it would lose the finger.
    if (!alone && Nav.player) Box(
        Modifier.offset { IntOffset(((w - side.toPx()) / 2).roundToInt(), (Stage.top + (Stage.height - 89.dp.toPx() - side.toPx()) / 2).roundToInt()) }
            .size(side).swipesSongs(strip, { w }, cover = true),
    )
}

@Composable
private fun Backdrop(width: Dp, height: Dp) {
    val side = hypot(width.value, height.value).dp
    val turn = remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) {
        var last = 0L
        // Without steps of its own: one turn takes 80 seconds.
        while (true) withFrameNanos { now -> if (last > 0) turn.floatValue = (turn.floatValue + (now - last) / 1e9f * 4.5f) % 360; last = now }
    }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        Crossfade(rememberBlurred(Player.track?.thumbnail), animationSpec = tween(500)) { image ->
            Box(Modifier.fillMaxSize(), Alignment.Center) { Picture(image, Modifier.requiredSize(side).graphicsLayer { rotationZ = turn.floatValue }) }
        }
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color.Black.copy(0.25f), Color.Black.copy(0.6f)))))
    }
}

@Composable
private fun Large(shown: Animatable<Float, AnimationVector1D>, width: Dp, height: Dp, w: Float) {
    val status = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding().coerceAtLeast(20.dp)
    val density = LocalDensity.current
    Stage.top = with(density) { (status + 28.dp).toPx() }
    val panel = Stage.panel
    val compact by animateFloatAsState(if (panel == Panel.Cover) 0f else 1f, bouncy(0.3))
    // Reading along hides the controls after a while.
    var controls by remember { mutableStateOf(true) }
    var touched by remember { mutableIntStateOf(0) }
    val words = Player.lyrics?.lines?.isNotEmpty() == true
    LaunchedEffect(panel, touched, Player.playing, controls, words) {
        if (panel != Panel.Lyrics || !words) controls = true
        else if (controls && Player.playing) { delay(4000); controls = false }
    }
    val away by animateFloatAsState(if (panel == Panel.Lyrics && !controls) 1f else 0f, bouncy(0.365))

    Box(Modifier.requiredSize(width, height).graphicsLayer { alpha = ((shown.value - 0.1f) * 3).coerceIn(0f, 1f) }) {
        Backdrop(width, height)
        var controlsHeight by remember { mutableFloatStateOf(0f) }
        val full = with(density) { height.toPx() }
        val stageHeight = full - Stage.top - controlsHeight
        if (controlsHeight > 0) Stage.height = stageHeight
        val room = with(density) { stageHeight.coerceAtLeast(0f).toDp() }

        // The words and the queue, in the room between the top and the controls.
        Fading(panel == Panel.Lyrics) {
            Box(Modifier.padding(top = status + 28.dp).fillMaxSize()) {
                LyricsPanel(room, 1 - away, onControls = { controls = it; touched++ })
            }
        }
        Fading(panel == Panel.Queue) { Box(Modifier.padding(top = status + 28.dp).fillMaxWidth().height(room)) { QueuePanel(room) { Stage.queueShift = it } } }

        // The name: under the large cover, and next to the small one.
        val fall = with(density) { ((room - 89.dp) / 2 + minOf(width - 48.dp, room - 89.dp) / 2 - 76.5.dp).toPx() }
        if (compact < 1f) Name(false, Modifier.offset(y = status + 28.dp + room - 89.dp).height(89.dp).padding(start = 32.dp, end = 32.dp, bottom = 1.5.dp)
            .graphicsLayer { alpha = (1 - compact * 2).coerceIn(0f, 1f); translationY = -fall * compact })
        if (compact > 0f) Name(true, Modifier.offset(y = status + 28.dp).padding(start = 116.dp, end = 32.dp, top = 4.5.dp).height(72.dp).graphicsLayer {
            val shift = if (Stage.panel == Panel.Queue) Stage.queueShift else 0f
            alpha = shownAt(shift) * (compact * 2 - 1).coerceIn(0f, 1f)
            translationY = fall * (1 - compact) + (shift ?: 0f)
        })

        Column(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                .graphicsLayer { alpha = 1 - away; translationY = 60.dp.toPx() * away }
                .onSizeChanged { controlsHeight = it.height.toFloat() }
                .pointerInput(Unit) { awaitPointerEventScope { while (true) { awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial); touched++ } } }
                .padding(start = 24.dp, end = 24.dp, top = 19.dp, bottom = bottom),
        ) { if (away < 1f) Controls() else Spacer(Modifier.height(with(density) { controlsHeight.toDp() } - 19.dp - bottom)) }

        Box(Modifier.padding(top = status + 7.dp).align(Alignment.TopCenter).size(60.dp, 4.dp).background(Color.White.copy(0.27f), CircleShape))
    }
}

@Composable
private fun Fading(on: Boolean, content: @Composable () -> Unit) {
    val alpha by animateFloatAsState(if (on) 1f else 0f, tween(if (on) 160 else 110, if (on) 70 else 0, LinearEasing))
    if (on || alpha > 0f) Box(Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha }) { content() }
}

@Composable
private fun Name(compact: Boolean, modifier: Modifier) = Row(modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    val context = LocalContext.current
    var places by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    Box(Modifier.weight(1f)) {
        Swiped(Stage.strip) { track ->
            if (track != null) Column(Modifier.clickable(null, null, onClickLabel = "Go to the album or artist") { places = true }) {
                val slide = Modifier.basicMarquee(Int.MAX_VALUE, repeatDelayMillis = 4300, initialDelayMillis = 4300, spacing = MarqueeSpacing(44.dp), velocity = 51.dp)
                Row(slide, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                    Text(track.title, if (compact) 16 else 20, weight = Semibold, color = Color.White)
                    if (track.explicit) Box(Modifier.size(14.dp).background(Color.White.copy(0.44f), RoundedCornerShape(3.dp)), Alignment.Center) { Text("E", 9, weight = Bold, color = Color.Black.copy(0.6f)) }
                }
                Text(track.artistLine, if (compact) 15 else 20, slide, color = Color.White.copy(0.55f))
            }
        }
        Menu(places, { places = false }) { Player.track?.let { goTo(it) }.orEmpty().ifEmpty { listOf(Choice("Nothing to open") {}) } }
    }
    val track = Player.track ?: return@Row
    val saved = Library.has(track)
    @Composable
    fun round(icon: String, label: String, onTap: () -> Unit) = Box(Modifier.size(32.dp).tap(label = label, onTap = onTap).background(Color.White.copy(if (compact) 0.12f else 0.1f), CircleShape), Alignment.Center) {
        Icon(icon, if (compact) 17.dp else 19.dp, Color.White, label = label)
    }
    round(if (saved) "t-star-filled" else "t-star", if (saved) "Remove from Library" else "Add to Library") { Library.toggle(track) }
    Box {
        round("lucide-more-horizontal", "More") { menu = true }
        Menu(menu, { menu = false }) { trackMenu(context, track) }
    }
}

// Controls

@Composable
private fun Controls() {
    var held by remember { mutableStateOf<Float?>(null) }
    var now by remember { mutableDoubleStateOf(Player.position()) }
    LaunchedEffect(Unit) { while (true) { now = Player.position(); delay(100) } }
    val duration = Player.duration
    val at = held?.toDouble()?.times(duration) ?: now
    Bar({ if (duration > 0) (at / duration).toFloat() else 0f }, "Position", 0.32f, onHold = { held = it }) { Player.seek(it * duration); now = it * duration; held = null }
    Row(Modifier.fillMaxWidth().padding(top = 6.dp).height(20.dp)) {
        val color = Color.White.copy(if (held != null) 0.9f else 0.4f)
        Text(clock(at), 12, Modifier.weight(1f), androidx.compose.ui.text.font.FontWeight.Medium, color)
        Text(if (duration > 0) "-" + clock(duration - at) else "", 12, weight = androidx.compose.ui.text.font.FontWeight.Medium, color = color, align = TextAlign.End)
    }
    Row(Modifier.fillMaxWidth().height(68.dp), Arrangement.spacedBy(20.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        Press("Previous", { Player.back() }) { Icon("t-forward", 46.dp, Color.White, Modifier.graphicsLayer { scaleX = -1f }, "Previous") }
        Press(if (Player.playing) "Pause" else "Play", { Player.toggle() }) {
            Crossfade(Player.playing, animationSpec = tween(120)) { Icon(if (it) "t-pause" else "t-play", 58.dp, Color.White, label = if (it) "Pause" else "Play") }
        }
        Press("Next", { Player.next() }) { Icon("t-forward", 46.dp, Color.White, label = "Next") }
    }
    var volume by remember { mutableFloatStateOf(Player.volume) }
    var holding by remember { mutableStateOf(false) }
    LaunchedEffect(holding) { while (!holding) { volume = Player.volume; delay(200) } }
    val glide by animateFloatAsState(volume, if (holding) snap() else bouncy(0.29))
    Row(Modifier.fillMaxWidth().padding(top = 18.dp).height(24.dp), Arrangement.spacedBy(11.dp), Alignment.CenterVertically) {
        Icon("t-volume-low", 18.dp, Color.White.copy(0.5f))
        Box(Modifier.weight(1f)) { Bar({ glide }, "Volume", 0.44f, onHold = { holding = true; volume = it; Player.volume = it }) { holding = false } }
        Icon("t-volume", 18.dp, Color.White.copy(0.5f))
    }
    Row(Modifier.fillMaxWidth().padding(top = 12.dp).height(44.dp), verticalAlignment = Alignment.CenterVertically) {
        Toggle("t-lyrics", "Lyrics", Panel.Lyrics)
        Column(Modifier.weight(1f).tap(label = "Choose where it plays") { Devices.open() }, Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally) {
            Icon(if (Player.state.device != null) "lucide-monitor" else "lucide-headphones", 20.dp, Color.White.copy(0.55f), label = "Output")
            (Player.state.device ?: Player.output)?.let { Text(it, 11, color = Color.White.copy(0.55f)) }
        }
        Toggle("t-up-next", "Queue", Panel.Queue)
    }
}

/** Android's own list of speakers and headphones. */
fun chooseOutput(context: Context) {
    if (Build.VERSION.SDK_INT >= 34 && MediaRouter2.getInstance(context).showSystemOutputSwitcher()) return
    val panel = Intent("com.android.settings.panel.action.MEDIA_OUTPUT").putExtra("com.android.settings.panel.extra.PACKAGE_NAME", context.packageName)
    for (intent in listOf(panel, Intent(Settings.ACTION_BLUETOOTH_SETTINGS))) {
        if (runCatching { context.startActivity(intent) }.isSuccess) return
    }
}

private fun clock(seconds: Double): String = seconds.coerceAtLeast(0.0).toInt().let { s ->
    if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

@Composable
private fun RowScope.Toggle(icon: String, label: String, panel: Panel) = Box(Modifier.weight(1f), Alignment.Center) {
    val on = Stage.panel == panel
    Box(Modifier.size(44.dp, 40.dp).tap(label = label) { Stage.panel = if (on) Panel.Cover else panel }, Alignment.Center) {
        // Lit, the sign is cut out of the disc.
        Box(Modifier.size(34.dp).graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen; alpha = if (on) 0.75f else 0.55f }.background(if (on) Color.White else Color.Transparent, CircleShape), Alignment.Center) {
            Icon(icon, if (on) 20.dp else 24.dp, Color.White, if (on) Modifier.graphicsLayer { blendMode = BlendMode.DstOut } else Modifier, label)
        }
        val mode = if (Player.state.repeat != "off") (if (Player.state.repeat == "one") "t-repeat-one" else "t-repeat") else if (Player.state.shuffle) "t-shuffle" else null
        if (panel == Panel.Queue && !on && mode != null) Box(Modifier.align(Alignment.TopEnd).offset(4.dp, (-2).dp).background(Color.White.copy(0.2f), CircleShape).padding(3.dp)) { Icon(mode, 11.dp, Color.White) }
    }
}

@Composable
private fun Press(label: String, onTap: () -> Unit, content: @Composable () -> Unit) {
    val presses = remember { MutableInteractionSource() }
    val pressed by presses.collectIsPressedAsState()
    val size by animateFloatAsState(if (pressed) 0.86f else 1f, if (pressed) bouncy(0.15) else bouncy(0.37, 0.6))
    val disc by animateFloatAsState(if (pressed) 0.1f else 0f)
    Box(
        Modifier.size(76.dp, 68.dp).clickable(presses, null, onClickLabel = label, onClick = onTap).graphicsLayer { scaleX = size; scaleY = size }, Alignment.Center,
    ) {
        Box(Modifier.size(68.dp).background(Color.White.copy(disc), CircleShape))
        content()
    }
}

/** The bar for the position and the volume: it grows under the finger, and stretches past its ends. */
@Composable
private fun Bar(value: () -> Float, label: String, rest: Float, onHold: (Float) -> Unit, onDone: (Float) -> Unit) {
    var dragged by remember { mutableStateOf<Float?>(null) }
    val held by animateFloatAsState(if (dragged != null) 1f else 0f, bouncy(0.3, 0.2))
    val past by animateFloatAsState(dragged?.let { it - it.coerceIn(0f, 1f) } ?: 0f, if (dragged != null) snap() else bouncy(0.3, 0.2))
    val current by rememberUpdatedState(value)
    val hold by rememberUpdatedState(onHold)
    val done by rememberUpdatedState(onDone)
    androidx.compose.foundation.Canvas(
        Modifier.fillMaxWidth().height(8.dp).semantics {
            contentDescription = label
            progressBarRangeInfo = ProgressBarRangeInfo(value().coerceIn(0f, 1f), 0f..1f)
            setProgress { hold(it); done(it); true }
        }.touchRoom(30.dp).pointerInput(Unit) {
            detectHorizontalDragGestures(
                onDragStart = { dragged = current().coerceIn(0f, 1f) },
                onDragEnd = { dragged?.let { done(it.coerceIn(0f, 1f)) }; dragged = null },
                onDragCancel = { dragged?.let { done(it.coerceIn(0f, 1f)) }; dragged = null },
            ) { change, by ->
                change.consume()
                dragged = (dragged ?: 0f) + by / size.width
                hold(dragged!!.coerceIn(0f, 1f))
            }
        },
    ) {
        val stretch = 12.8.dp.toPx() * abs(past) * size.width / (abs(past) * size.width + 60.dp.toPx())
        val grow = 7.5.dp.toPx() * held.coerceAtLeast(0f)
        val tall = lerp(7.dp.toPx(), 16.dp.toPx(), held) - 3.6.dp.toPx() * stretch / 12.8.dp.toPx()
        val left = -grow - if (past < 0) stretch else 0f
        val right = size.width + grow + if (past > 0) stretch else 0f
        val y = (size.height - tall) / 2
        val round = CornerRadius(tall / 2)
        drawRoundRect(Color.White.copy(0.175f), Offset(left, y), Size(right - left, tall), round)
        val shape = androidx.compose.ui.graphics.Path().apply { addRoundRect(RoundRect(Rect(Offset(left, y), Size(right - left, tall)), round)) }
        drawContext.canvas.save()
        drawContext.canvas.clipPath(shape)
        drawRect(Color.White.copy(lerp(rest + 0.1f, 1f, held.coerceIn(0f, 1f))), Offset(left, y), Size((right - left) * value().coerceIn(0f, 1f), tall))
        drawContext.canvas.restore()
    }
}

/** Takes touches from a taller strip than it takes up. */
private fun Modifier.touchRoom(height: Dp) = layout { content, limits ->
    val tall = height.roundToPx()
    val placed = content.measure(limits.copy(minHeight = tall, maxHeight = tall))
    layout(placed.width, limits.maxHeight) { placed.place(0, (limits.maxHeight - tall) / 2) }
}
