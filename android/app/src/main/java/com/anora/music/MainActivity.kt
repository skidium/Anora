package com.anora.music

import android.content.Intent
import android.graphics.Color.TRANSPARENT
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.window.Dialog
import androidx.core.view.WindowCompat
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.auto(TRANSPARENT, TRANSPARENT), SystemBarStyle.auto(TRANSPARENT, TRANSPARENT))
        if (android.os.Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
        if (savedInstanceState == null) openLink(intent)
        setContent { Root() }
    }

    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); openLink(intent) }

    override fun onStart() { super.onStart(); Player.visible = true }
    override fun onStop() { Player.visible = false; super.onStop() }
}

/** What is on the screen: a tab, or the last page opened in it. */
private data class Place(val tab: Tab, val entry: Entry?, val depth: Int)

private val push = CubicBezierEasing(0.2f, 0.85f, 0.25f, 1f)

@Composable
private fun Root() {
    val pages = rememberGraphicsLayer()
    val density = LocalDensity.current
    // Larger letters up to where the player's fixed rows still hold them.
    val letters = Density(density.density, density.fontScale.coerceIn(0.85f, 1.3f))
    val holder = rememberSaveableStateHolder()
    val background = Ink.background
    // The phone's own clock and buttons: light over the player, which is always dark.
    val window = LocalActivity.current?.window
    val darkBars = !isDark() && !Nav.player
    if (window != null) LaunchedEffect(window, darkBars) {
        WindowCompat.getInsetsController(window, window.decorView).run { isAppearanceLightStatusBars = darkBars; isAppearanceLightNavigationBars = darkBars }
    }
    if (window != null) LaunchedEffect(window, Nav.player && Settings.keepOn) {
        val on = android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (Nav.player && Settings.keepOn) window.addFlags(on) else window.clearFlags(on)
    }
    val scrolled = remember {
        object : NestedScrollConnection {
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (consumed.y < -6) Nav.small = true else if (consumed.y > 6) Nav.small = false
                return Offset.Zero
            }
        }
    }
    CompositionLocalProvider(LocalBackdrop provides pages, LocalDensity provides letters) {
        BackHandler(Nav.stack.isNotEmpty() || Nav.tab == Tab.Search) { if (Nav.stack.isNotEmpty()) Nav.back() else Nav.show(Nav.before) }
        BoxWithConstraints(Modifier.fillMaxSize().background(background)) {
            Box(
                Modifier.fillMaxSize().nestedScroll(scrolled).drawWithContent {
                    pages.record { drawRect(background); this@drawWithContent.drawContent() }
                    drawLayer(pages)
                },
            ) {
                AnimatedContent(
                    Place(Nav.tab, Nav.stack.lastOrNull(), Nav.stack.size),
                    contentKey = { it.entry?.id ?: it.tab },
                    transitionSpec = {
                        val time = tween<androidx.compose.ui.unit.IntOffset>(380, easing = push)
                        when {
                            initialState.tab != targetState.tab -> EnterTransition.None togetherWith ExitTransition.None
                            targetState.depth >= initialState.depth -> slideInHorizontally(time) { it } togetherWith slideOutHorizontally(time) { -it / 3 }
                            else -> ContentTransform(slideInHorizontally(time) { -it / 3 }, slideOutHorizontally(time) { it }, targetContentZIndex = -1f)
                        }
                    },
                ) { place ->
                    holder.SaveableStateProvider(place.entry?.id ?: place.tab) {
                        Box(Modifier.fillMaxSize().background(Ink.background)) { if (place.entry != null) EntryPage(place.entry) else TabPage(place.tab) }
                    }
                }
            }
            val bars = barsPlace(maxWidth, maxHeight)
            Bars(bars)
            NowPlaying(bars, maxWidth, maxHeight)
        }
        LaunchedEffect(Player.problem) { Player.problem?.let { Card.say("Can't Play", it); Player.problem = null } }
        val context = LocalContext.current
        LaunchedEffect(Unit) {
            suspend fun closed() = snapshotFlow { Card.open }.first { it == null }
            if (!Settings.askedDiscord) {
                Settings.askedDiscord = true
                Card.ask("Join Anora on Discord?", "It's the easiest place to report bugs, ask for features and hear about new versions. You can also join later from Settings.", "Join", "Not Now") { browse(context, DISCORD) }
                closed()
            }
            if (!Settings.askedToSignIn) {
                Settings.askedToSignIn = true
                Card.ask("Sign In to Anora", "Use your own playlists and recommendations from YouTube Music or Spotify, and keep a record of what you play. You can also do this later from Library, under Settings.", "Sign In") { Nav.show(Tab.Library); Nav.open(Route.Settings) }
                closed()
            }
            // Without a connection there is nothing to tell.
            runCatching { Updates.check(context) }
            val release = Updates.ready?.takeIf { it.version != Settings.toldVersion } ?: return@LaunchedEffect
            closed()
            Settings.toldVersion = release.version
            Card.ask("Anora ${release.version} Is Available", "It downloads here, then Android asks you to confirm. Your music and settings stay.", "Update", "Not Now") { Nav.show(Tab.Library); Nav.open(Route.Settings); Updates.install(context) }
        }
        Web.page?.let { WebPage(it) }
        Card.open?.invoke()
    }
}

/** Where the bars at the bottom are. `small` goes from 0 to 1 as they shrink into one row. */
class BarsPlace(val small: Float, val x: Dp, val y: Dp, val width: Dp, val miniX: Dp, val miniY: Dp, val miniWidth: Dp)

val MiniHeight = 48.dp
private val TabsHeight = 62.dp

@Composable
private fun barsPlace(width: Dp, height: Dp): BarsPlace {
    val small by animateFloatAsState(if (Nav.small) 1f else 0f, bouncy(0.38, 0.12))
    val bottom = (WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 6.dp).coerceAtLeast(18.dp)
    val y = height - bottom - lerp(TabsHeight, MiniHeight, small)
    val side = 21.dp
    val room = (MiniHeight + 8.dp) * small
    return BarsPlace(small, side, y, width - side * 2, side + room, lerp(y - 8.dp - MiniHeight, y, small), width - side * 2 - room)
}

/** The tabs. A lens slides to the one tapped, or follows a finger drawn across them. */
@Composable
private fun Bars(at: BarsPlace) {
    val under = LocalBackdrop.current
    val picture = rememberGraphicsLayer()
    val seen = rememberGraphicsLayer()
    val lens = remember { if (bends) Lens() else null }
    var corner by remember { mutableStateOf(Offset.Zero) }
    val scope = rememberCoroutineScope()
    val place = remember { Animatable(Nav.tab.ordinal.toFloat()) }
    var dragged by remember { mutableStateOf(false) }
    var sliding by remember { mutableStateOf(false) }
    val lift = animateFloatAsState(if (dragged || sliding) 1f else 0f, spring(0.65f, 250f))
    val strength = animateFloatAsState(if (dragged || sliding) 1f else 0f, spring(1f, 1000f))
    LaunchedEffect(Nav.tab, dragged) {
        val to = Nav.tab.ordinal.toFloat()
        val way = abs(to - place.value)
        if (dragged || way == 0f) return@LaunchedEffect
        sliding = true
        // It lands just before it arrives.
        try { place.animateTo(to, spring(0.94f, 280f)) { if (abs(to - value) < way * 0.08f) sliding = false } } finally { sliding = false }
    }
    val near by remember { derivedStateOf { place.value.roundToInt().coerceIn(0, Tab.entries.lastIndex) } }
    val fill = Ink.fill
    val edge = 4.dp
    Box(
        Modifier.offset(at.x, at.y).size(lerp(at.width, MiniHeight, at.small), lerp(TabsHeight, MiniHeight, at.small)).onGloballyPositioned { corner = it.positionInRoot() }.drawWithContent {
            val clear = strength.value * (1 - at.small * 2)
            if (lens == null || under == null || clear < 0.01f) return@drawWithContent drawContent()
            picture.record { this@drawWithContent.drawContent() }
            drawLayer(picture)
            val tab = (size.width - edge.toPx() * 2) / Tab.entries.size
            val stretch = (abs(place.velocity) * 0.012f).coerceAtMost(0.12f)
            val wide = (tab + 14.dp.toPx() * lift.value) * (1 + stretch)
            val high = (size.height - edge.toPx() * 2 + 16.dp.toPx() * lift.value) * (1 - stretch)
            val middle = Offset(edge.toPx() + tab * (place.value + 0.5f), size.height / 2)
            lens(lens, seen, Rect(middle - Offset(wide / 2, high / 2), Size(wide, high)), clear) {
                translate(-corner.x, -corner.y) { drawLayer(under) }
                drawLayer(picture)
            }
        },
    ) {
        Box(Modifier.fillMaxSize().glass(), Alignment.Center) {
            if (at.small < 0.5f) Row(
                Modifier.requiredWidth(at.width).alpha(1 - at.small * 2).padding(edge).pointerInput(Unit) {
                    detectHorizontalDragGestures(
                        onDragStart = { dragged = true },
                        onDragEnd = { Tab.entries[place.targetValue.roundToInt()].let { if (it != Nav.tab) Nav.show(it) }; dragged = false },
                        onDragCancel = { dragged = false },
                    ) { change, _ ->
                        change.consume()
                        val to = (change.position.x / size.width * Tab.entries.size - 0.5f).coerceIn(0f, Tab.entries.lastIndex.toFloat())
                        scope.launch { place.animateTo(to, spring(1f, 1600f)) }
                    }
                }.drawBehind {
                    val tab = size.width / Tab.entries.size
                    drawRoundRect(fill, Offset(tab * place.value, 0f), Size(tab, size.height), CornerRadius(size.height / 2), alpha = if (lens != null) 1 - strength.value else 1f)
                },
            ) {
                for (tab in Tab.entries) {
                    val color = if (tab.ordinal == near) Ink.accent else Ink.primary
                    Column(Modifier.weight(1f).fillMaxHeight().tap { Nav.show(tab) }.semantics { selected = tab == Nav.tab }, Arrangement.Center, Alignment.CenterHorizontally) {
                        Icon(tab.icon, 25.dp, color)
                        Text(tab.title, 10, weight = Semibold, color = color)
                    }
                }
            } else Box(Modifier.fillMaxSize().alpha(at.small * 2 - 1).tap(label = "Show tabs") { Nav.small = false }, Alignment.Center) {
                Icon(Nav.tab.icon, 24.dp, Ink.accent)
            }
        }
    }
}
