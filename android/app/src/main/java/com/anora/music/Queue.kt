package com.anora.music

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

private val RowHeight = 57.dp
private val ModesHeight = 122.dp

/** The played songs, the playing one's place, and what comes next. `onShift` says where that place went. */
@Composable
fun QueuePanel(height: Dp, onShift: (Float?) -> Unit) {
    val history = Player.history.takeLast(20)
    val upcoming = Player.upcoming
    val before = if (history.isEmpty()) 0 else history.size + 1
    val list = rememberLazyListState(before)
    LaunchedEffect(Player.state.entryId) { list.scrollToItem(before) }
    LaunchedEffect(list) {
        snapshotFlow { list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == "playing" }?.offset?.toFloat() }.collect { onShift(it) }
    }
    DisposableEffect(Unit) { onDispose { onShift(0f) } }
    /** The modes stay at the top once the list has carried them there. */
    fun modes() = list.layoutInfo.visibleItemsInfo.let { rows ->
        rows.firstOrNull { it.key == "modes" }?.offset?.coerceAtLeast(0) ?: if (rows.firstOrNull()?.key.let { it == "history" || it in history.map { h -> h.id } }) null else 0
    }
    var dragged by remember { mutableStateOf<String?>(null) }
    var moved by remember { mutableFloatStateOf(0f) }
    val still = remember {
        object : NestedScrollConnection {
            // The card under the list must not follow a finger that scrolls it.
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) = available
        }
    }
    Box(Modifier.fillMaxSize().nestedScroll(still)) {
        LazyColumn(
            Modifier.fillMaxSize().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
                drawContent()
                // Rows go out of sight under the modes, which have no ground of their own.
                modes()?.let { drawRect(Color.Black, Offset(0f, it.toFloat()), Size(size.width, ModesHeight.toPx()), blendMode = BlendMode.Clear) }
                drawRect(Brush.verticalGradient(0.85f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
            },
            list,
        ) {
            if (history.isNotEmpty()) {
                item("history") { Box(Modifier.height(48.dp).padding(horizontal = 32.dp), Alignment.CenterStart) { Text("History", 17, weight = Semibold, color = Color.White) } }
                items(history.size, { history[it].id }) { QueueRow(history[it]) }
            }
            item("playing") { Spacer(Modifier.height(86.dp)) }
            item("modes") { Spacer(Modifier.height(ModesHeight)) }
            items(upcoming.size, { upcoming[it].id }) { i ->
                val entry = upcoming[i]
                val from = upcoming.indexOfFirst { it.id == dragged }
                val row = with(androidx.compose.ui.platform.LocalDensity.current) { RowHeight.toPx() }
                val to = if (from < 0) -1 else (from + (moved / row).roundToInt()).coerceIn(0, upcoming.lastIndex)
                val aside = when { from < 0 || i == from -> 0f; i in (from + 1)..to -> -row; i in to until from -> row; else -> 0f }
                val shift by animateFloatAsState(aside, if (from < 0) snap() else bouncy(0.3))
                fun move(target: Int) { if (target in upcoming.indices) Player.move(i, target) }
                val latest by rememberUpdatedState { if (to >= 0 && to != from) Player.move(from, to) }
                Swipe(
                    Modifier.zIndex(if (i == from) 1f else 0f).graphicsLayer {
                        translationY = if (i == from) moved else shift
                        val s = if (i == from) 1.03f else 1f
                        scaleX = s; scaleY = s
                    }.semantics {
                        customActions = listOf(
                            CustomAccessibilityAction("Remove") { Player.remove(entry); true },
                            CustomAccessibilityAction("Move up") { move(i - 1); true },
                            CustomAccessibilityAction("Move down") { move(i + 1); true },
                        )
                    },
                    { Player.remove(entry) },
                ) {
                    QueueRow(entry) {
                        // shortcut: the list doesn't scroll along at its edges, add it when someone moves songs far
                        Box(
                            Modifier.size(44.dp, RowHeight).pointerInput(entry.id) {
                                detectVerticalDragGestures(
                                    onDragStart = { moved = 0f; dragged = entry.id },
                                    onDragEnd = { latest(); dragged = null; moved = 0f },
                                    onDragCancel = { dragged = null; moved = 0f },
                                ) { change, by -> change.consume(); moved += by }
                            },
                            Alignment.CenterEnd,
                        ) { Icon("lucide-menu", 20.dp, Color.White.copy(0.5f), label = "Move") }
                    }
                }
            }
            // Room to bring the playing song to the top however short the list is.
            item("room") { Spacer(Modifier.height(maxOf(30.dp, height - 86.dp - ModesHeight - RowHeight * upcoming.size))) }
        }
        Column(Modifier.graphicsLayer { val at = modes(); alpha = if (at == null) 0f else 1f; translationY = at?.toFloat() ?: 0f }.height(ModesHeight).padding(horizontal = 32.dp)) {
            Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(14.dp)) {
                val state = Player.state
                Mode("t-shuffle", "Shuffle", state.shuffle) { Player.toggleShuffle() }
                Mode(if (state.repeat == "one") "t-repeat-one" else "t-repeat", "Repeat", state.repeat != "off") { Player.cycleRepeat() }
                Mode("lucide-infinity", "AutoPlay", state.autoplay) { Player.toggleAutoplay() }
            }
            Text("Continue Playing", 17, Modifier.padding(top = 14.dp), Semibold, Color.White)
            val source = upcoming.firstOrNull()?.source?.title.orEmpty()
            Text(if (source.isEmpty()) "" else "From $source", 13, color = Color.White.copy(0.65f))
        }
    }
}

@Composable
private fun RowScope.Mode(icon: String, label: String, on: Boolean, onTap: () -> Unit) = Box(
    Modifier.weight(1f).height(39.dp).tap(label = label, onTap = onTap).semantics { stateDescription = if (on) "On" else "Off" }.background(Color.White.copy(if (on) 0.85f else 0.15f), CircleShape),
    Alignment.Center,
) { Icon(icon, 22.dp, if (on) Color.Black.copy(0.65f) else Color.White, label = label) }

@Composable
private fun QueueRow(entry: QueueEntry, end: @Composable () -> Unit = {}) {
    val track = entry.track
    Row(Modifier.fillMaxWidth().height(RowHeight).clickable(null, null, onClickLabel = "Play") { Player.jump(entry) }.padding(horizontal = 32.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Cover(track.thumbnail, 48.dp, 5.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(track.title, 16, Modifier.weight(1f, false), color = Color.White)
                if (track.explicit) ExplicitMark(Color.White.copy(0.5f))
            }
            Text(track.artistLine, 13, color = Color.White.copy(0.65f))
        }
        end()
    }
}

/** A row that goes when it is pushed off to the left. */
@Composable
private fun Swipe(modifier: Modifier, onGone: () -> Unit, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val offset = remember { Animatable(0f) }
    val gone by rememberUpdatedState(onGone)
    Box(
        modifier.graphicsLayer { translationX = offset.value; alpha = 1 - (abs(offset.value) / size.width).coerceIn(0f, 1f) }.pointerInput(Unit) {
            detectHorizontalDragGestures(
                onDragEnd = {
                    scope.launch { if (offset.value < -size.width * 0.35f) { offset.animateTo(-size.width.toFloat(), bouncy(0.25)); gone() } else offset.animateTo(0f, bouncy(0.3)) }
                },
                onDragCancel = { scope.launch { offset.animateTo(0f, bouncy(0.3)) } },
            ) { change, by ->
                change.consume()
                scope.launch { offset.snapTo((offset.value + by).coerceAtMost(0f)) }
            }
        },
    ) { content() }
}
