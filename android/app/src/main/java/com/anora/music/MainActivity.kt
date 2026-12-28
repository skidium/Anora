package com.anora.music

import android.graphics.Color.TRANSPARENT
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.core.view.WindowCompat
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.flow.first

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.auto(TRANSPARENT, TRANSPARENT), SystemBarStyle.auto(TRANSPARENT, TRANSPARENT))
        if (android.os.Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
        setContent { Root() }
    }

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
class BarsPlace(val small: Float, val search: Boolean, val x: Dp, val y: Dp, val width: Dp, val miniX: Dp, val miniY: Dp, val miniWidth: Dp, val typing: Boolean)

val MiniHeight = 48.dp
private val TabsHeight = 62.dp
private var typing by mutableStateOf(false)

@Composable
private fun barsPlace(width: Dp, height: Dp): BarsPlace {
    val search = Nav.tab == Tab.Search && Nav.stack.isEmpty()
    val small by animateFloatAsState(if (Nav.small && !search) 1f else 0f, bouncy(0.38, 0.12))
    val keyboard = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    val bottom = maxOf(WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 6.dp, keyboard + 8.dp).coerceAtLeast(18.dp)
    val row = if (search) MiniHeight else lerp(TabsHeight, MiniHeight, small)
    val y = height - bottom - row
    val side = 21.dp
    return BarsPlace(
        small, search, side, y, width - side * 2, lerp(side, side + MiniHeight + 8.dp, small), lerp(y - 8.dp - MiniHeight, y, small),
        lerp(width - side * 2, width - side * 2 - (MiniHeight + 8.dp) * 2, small), typing && keyboard > 0.dp,
    )
}

@Composable
private fun Bars(at: BarsPlace) {
    if (at.search) return SearchBar(at)
    val height = lerp(TabsHeight, MiniHeight, at.small)
    val tabs = Tab.entries - Tab.Search
    val wide = lerp(at.width - TabsHeight - 8.dp, MiniHeight, at.small)
    Box(Modifier.offset(at.x, at.y).size(wide, height).glass(CircleShape), Alignment.Center) {
        if (at.small < 0.5f) Row(Modifier.requiredWidth(at.width - TabsHeight - 8.dp).alpha(1 - at.small * 2).padding(4.dp)) {
            for (tab in tabs) {
                val on = tab == Nav.tab
                Column(
                    Modifier.weight(1f).fillMaxHeight().tap { Nav.show(tab) }.semantics { selected = on }.background(if (on) Ink.fill else androidx.compose.ui.graphics.Color.Transparent, CircleShape),
                    Arrangement.Center, Alignment.CenterHorizontally,
                ) {
                    Icon(tab.icon, 25.dp, if (on) Ink.accent else Ink.primary)
                    Text(tab.title, 10, weight = Semibold, color = if (on) Ink.accent else Ink.primary)
                }
            }
        } else Box(Modifier.fillMaxSize().alpha(at.small * 2 - 1).tap(label = "Show tabs") { Nav.small = false }, Alignment.Center) {
            Icon((if (Nav.tab == Tab.Search) Nav.before else Nav.tab).icon, 24.dp, Ink.accent)
        }
    }
    Box(
        Modifier.offset(at.x + at.width - height, at.y).size(height).glass(CircleShape).tap(label = "Search") { Nav.show(Tab.Search) }, Alignment.Center,
    ) { Icon("nav-search", 26.dp, if (Nav.tab == Tab.Search) Ink.accent else Ink.primary, label = "Search") }
}

@Composable
private fun SearchBar(at: BarsPlace) {
    val focus = LocalFocusManager.current
    Box(Modifier.offset(at.x, at.y).size(MiniHeight).glass(CircleShape).tap(label = Nav.before.title) { focus.clearFocus(); Nav.show(Nav.before) }, Alignment.Center) {
        Icon(Nav.before.icon, 24.dp, label = Nav.before.title)
    }
    Row(
        Modifier.offset(at.x + MiniHeight + 8.dp, at.y).size(at.width - MiniHeight - 8.dp, MiniHeight).glass(CircleShape).padding(start = 14.dp, end = 6.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Icon("nav-search", 22.dp, Ink.secondary)
        Box(Modifier.weight(1f)) {
            if (Search.text.isEmpty()) Text("Artists, Songs, Lyrics, and More", 17, color = Ink.secondary)
            BasicTextField(
                Search.text, { Search.type(it) }, Modifier.fillMaxWidth().onFocusChanged { typing = it.isFocused }.semantics { contentDescription = "Search" }, singleLine = true,
                textStyle = TextStyle(Ink.primary, 17.sp, fontFamily = font()), cursorBrush = SolidColor(Ink.accent),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { focus.clearFocus(); Search.type(Search.text, 0) }),
            )
        }
        if (Search.text.isNotEmpty()) Box(Modifier.size(36.dp).tap(label = "Clear") { Search.type("") }, Alignment.Center) { Icon("lucide-x", 18.dp, Ink.secondary, label = "Clear") }
    }
}
