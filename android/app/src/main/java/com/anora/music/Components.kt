package com.anora.music

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.snapping.SnapPosition
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.animation.core.spring
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

// Loading

/** A page that loads once and stays, with what went wrong if it did. */
class Loader<T : Any>(private val load: suspend () -> T) {
    var value by mutableStateOf<T?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    private var job: Job? = null
    /** Counts the resets, so a page on the screen loads again. */
    var turn by mutableIntStateOf(0); private set

    fun start() {
        if (job?.isActive == true || value != null) return
        error = null
        job = app.launch {
            try {
                value = load()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message ?: "Something went wrong"
            }
        }
    }

    /** Forgets what was loaded, for when an account or a setting changes it. */
    fun reset() {
        job?.cancel()
        job = null
        value = null
        error = null
        turn++
    }
}

@Composable
fun <T : Any> Loaded(loader: Loader<T>, content: @Composable (T) -> Unit) {
    LaunchedEffect(loader, loader.turn) { loader.start() }
    val value = loader.value
    if (value != null) content(value) else Box(Modifier.fillMaxSize(), Alignment.Center) {
        val error = loader.error
        if (error == null) Spinner() else Column(Modifier.padding(40.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
            Text("Can't Load This", 22, weight = Bold)
            Text(error, 15, color = Ink.secondary, lines = 6, align = TextAlign.Center)
            Text("Try Again", 17, Modifier.padding(8.dp).tap { loader.start() }, color = Ink.accent)
        }
    }
}

@Composable
fun Empty(title: String, text: String, modifier: Modifier = Modifier.fillMaxSize()) = Column(
    modifier.padding(horizontal = 40.dp, vertical = 60.dp), Arrangement.spacedBy(8.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Text(title, 22, weight = Bold, align = TextAlign.Center, lines = 2)
    Text(text, 15, color = Ink.secondary, lines = 4, align = TextAlign.Center)
}

/** iOS's eight fading strokes. */
@Composable
fun Spinner(size: Dp = 26.dp, color: Color = Ink.secondary) {
    val turn by rememberInfiniteTransition().animateFloat(0f, 8f, infiniteRepeatable(tween(800, easing = LinearEasing)))
    Canvas(Modifier.size(size).semantics { contentDescription = "Loading" }) {
        val now = turn.toInt()
        val r = this.size.width / 2
        for (i in 0 until 8) rotate(i * 45f) {
            drawLine(color, Offset(r, r * 0.12f), Offset(r, r * 0.5f), r * 0.2f, StrokeCap.Round, alpha = 1f - ((now - i + 8) % 8) * 0.11f)
        }
    }
}

/** A round button on a page's top bar. Not blurred: it is part of the picture the bars blur. */
@Composable
fun RoundButton(icon: String, label: String, color: Color = Ink.primary, onTap: () -> Unit) = Box(
    Modifier.size(44.dp).tap(label = label, onTap = onTap).shadow(6.dp, CircleShape, ambientColor = Color.Black.copy(0.2f), spotColor = Color.Black.copy(0.2f))
        .background(Ink.glass.copy(0.94f), CircleShape).border(0.5.dp, Ink.primary.copy(0.1f), CircleShape),
    Alignment.Center,
) { Icon(icon, 22.dp, color, label = label) }

// Menus

class Choice(val title: String, val icon: String? = null, val inner: List<Choice>? = null, val line: Boolean = false, val pick: () -> Unit = {})

/** An iOS menu, next to what it belongs to. */
@Composable
fun Menu(open: Boolean, onClose: () -> Unit, choices: () -> List<Choice>) {
    if (!open) return
    val shape = RoundedCornerShape(24.dp)
    var above by remember { mutableStateOf(false) }
    val place = remember {
        object : PopupPositionProvider {
            override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
                above = anchorBounds.bottom + popupContentSize.height > windowSize.height * 0.94f
                val y = if (above) anchorBounds.top - popupContentSize.height else anchorBounds.bottom
                return IntOffset(
                    (anchorBounds.right - popupContentSize.width).coerceIn(0, maxOf(0, windowSize.width - popupContentSize.width)),
                    y.coerceIn(0, maxOf(0, windowSize.height - popupContentSize.height)),
                )
            }
        }
    }
    Popup(place, onClose, PopupProperties(focusable = true)) {
        val shown = remember { Animatable(0f) }
        LaunchedEffect(Unit) { shown.animateTo(1f, bouncy(0.32, 0.15)) }
        var list by remember { mutableStateOf(choices()) }
        Column(
            Modifier.padding(12.dp).graphicsLayer {
                val s = 0.3f + 0.7f * shown.value
                scaleX = s; scaleY = s; alpha = (shown.value * 2).coerceIn(0f, 1f)
                transformOrigin = TransformOrigin(1f, if (above) 1f else 0f)
            }.shadow(24.dp, shape).background(Ink.glass, shape).border(0.5.dp, Ink.primary.copy(0.1f), shape).clip(shape)
                .width(256.dp).verticalScroll(rememberScrollState()).padding(vertical = 8.dp),
        ) {
            for (choice in list) {
                if (choice.line) Box(Modifier.padding(horizontal = 20.dp, vertical = 6.dp).fillMaxWidth().height(0.5.dp).background(Ink.line))
                Row(
                    Modifier.fillMaxWidth().tap {
                        if (choice.inner != null) list = choice.inner else { onClose(); choice.pick() }
                    }.heightIn(min = 44.dp).padding(horizontal = 20.dp, vertical = 8.dp),
                    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                ) {
                    if (choice.icon != null) Icon(choice.icon, 21.dp)
                    Text(choice.title, 17, Modifier.weight(1f), lines = 2)
                    if (choice.inner != null) Icon("lucide-chevron-right", 16.dp, Ink.secondary)
                }
            }
        }
    }
}

fun share(context: Context, address: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, address)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** Opens a web address in the app it belongs to. */
fun browse(context: Context, address: String) = act { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }

/** Where a song leads: its playlist, album and artists. */
fun goTo(track: Track, line: Boolean = false): List<Choice> = buildList {
    val source = Player.source?.takeIf { Player.isCurrent(track.id) && it.kind == "playlist" }?.id?.takeIf { !it.startsWith("FE") }
    if (source != null) add(Choice("Go to Playlist", "lucide-list-music", line = line) { Nav.open(Route.Playlist(source)) })
    track.album?.id?.let { add(Choice("Go to Album", "menu-album", line = line && isEmpty()) { Nav.open(Route.Album(it)) }) }
    val artists = track.artists.filter { it.id != null }
    fun open(artist: Ref) = Nav.open(Route.Artist(artist.id!!))
    if (artists.size == 1) add(Choice("Go to Artist", "menu-artist", line = line && isEmpty()) { open(artists[0]) })
    if (artists.size > 1) add(Choice("Go to Artist", "menu-artist", artists.map { Choice(it.name) { open(it) } }, line && isEmpty()))
}

/** `list` is the playlist of Anora's own that the song is shown in. */
fun trackMenu(context: Context, track: Track, list: String? = null): List<Choice> = buildList {
    val saved = Library.has(track)
    add(Choice(if (saved) "Remove from Library" else "Add to Library", if (saved) "lucide-trash2" else "lucide-plus") { Library.toggle(track) })
    add(Choice("Add to Playlist", "menu-add-to-playlist", Playlists.choices(listOf(track))))
    if (list != null) add(Choice("Remove from Playlist", "menu-remove-from-playlist") { Playlists.remove(list, track) })
    val file = Files.saved(track.id)
    if (file != null) add(Choice("Delete Download", "lucide-trash2") { Card.ask("Delete This Download?", "“${track.title}” is removed from this phone. You can download it again.", "Delete") { Files.delete(file) } })
    else if (track.id.isVideo && track.playable) add(Choice("Download", "menu-download") { Files.download(listOf(track)) })
    val address = if (track.id.isVideo) "https://music.youtube.com/watch?v=${track.id}" else if (track.id.startsWith("spotify:")) "https://open.spotify.com/track/${track.id.substringAfterLast(':')}" else null
    if (address != null) add(Choice("Share Song", "menu-share") { share(context, address) })
    add(Choice("Edit", "lucide-pen-tool") { edit(track) })
    if (track.playable) {
        add(Choice("Play Next", "menu-play-next", line = true) { Player.enqueue(listOf(track), true) })
        add(Choice("Play Last", "menu-play-last") { Player.enqueue(listOf(track), false) })
        add(Choice("Create Station", "menu-radio") { Player.station(track) })
    }
    addAll(goTo(track, true))
}

fun pinChoice(item: Item): Choice {
    val pinned = Settings.pinned.any { it.id == item.id }
    return Choice(if (pinned) "Unpin from Library" else "Pin to Library", if (pinned) "t-star-filled" else "t-star") { Settings.pin(item) }
}

/** What an album, playlist, artist or song on a shelf offers when it is held. */
fun itemMenu(context: Context, item: Item): List<Choice> = item.track?.let { trackMenu(context, it) } ?: buildList {
    val saved = Library.has(item.id)
    add(Choice(if (saved) "Remove from Library" else "Add to Library", if (saved) "lucide-trash2" else "lucide-plus") { Library.toggle(item) })
    add(pinChoice(item))
    if (item.isArtist && !item.id.startsWith("navidrome:")) add(Choice("Share Artist", "menu-share") { share(context, "https://music.youtube.com/channel/${item.id}") })
}

// Songs

@Composable
fun Divider(inset: Dp = 0.dp) = Box(Modifier.padding(start = inset).fillMaxWidth().height(0.5.dp).background(Ink.line))

@Composable
fun ExplicitMark(color: Color = Ink.secondary) = Box(
    Modifier.size(13.dp).background(color, RoundedCornerShape(2.5.dp)).semantics { contentDescription = "Explicit" }, Alignment.Center,
) { Text("E", 9, weight = Bold, color = Ink.background) }

/** Five bars that move with the sound; dots when paused. */
@Composable
fun PlayingBars(color: Color, modifier: Modifier = Modifier) {
    val levels = remember { FloatArray(5) }
    var frame by remember { mutableLongStateOf(0L) }
    val playing = Player.state.status == "playing"
    LaunchedEffect(playing) {
        if (!playing) { levels.fill(0f); frame++ }
        while (playing) withFrameNanos { Core.levels(levels); frame = it }
    }
    Canvas(modifier.size(16.05.dp, 13.dp).semantics { contentDescription = "Playing" }) {
        frame
        val w = 2.33.dp.toPx()
        for (i in 0 until 5) {
            val h = w + 10.4.dp.toPx() * levels[i].coerceIn(0f, 1f)
            drawRoundRect(color, Offset(i * (w + 1.1.dp.toPx()), (size.height - h) / 2), Size(w, h), CornerRadius(w / 2))
        }
    }
}

/** A cover, with moving bars on what is playing. */
@Composable
fun Cover(url: String?, size: Dp, radius: Dp, playing: Boolean = false, height: Dp = size, round: Boolean = false, modifier: Modifier = Modifier) {
    val shape = if (round) CircleShape else RoundedCornerShape(radius)
    val pixels = with(androidx.compose.ui.platform.LocalDensity.current) { maxOf(size, height).roundToPx() }
    Box(modifier.size(size, height).clip(shape).background(Ink.fill), Alignment.Center) {
        Picture(rememberCover(url, pixels), Modifier.fillMaxSize())
        Box(Modifier.fillMaxSize().border(0.5.dp, Ink.primary.copy(0.08f), shape))
        if (playing) Box(Modifier.fillMaxSize().background(Color.Black.copy(0.5f)), Alignment.Center) { PlayingBars(Color.White) }
    }
}

@Composable
fun TrackRow(song: Track, modifier: Modifier = Modifier, number: Int? = null, artist: Boolean = true, list: String? = null, onTap: () -> Unit) {
    val track = Settings.edited(song)
    var menu by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val current = Player.isCurrent(track.id)
    Row(
        modifier.fillMaxWidth().alpha(if (track.playable) 1f else 0.4f).tap(track.playable, onLong = { menu = true }, onTap = onTap).heightIn(min = 48.dp).padding(vertical = 6.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (number == null) Cover(track.thumbnail, 48.dp, 6.dp, current)
        else Box(Modifier.width(26.dp), Alignment.Center) {
            if (current) PlayingBars(Ink.accent) else Text("$number", 17, color = Ink.secondary)
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(track.title, 17, Modifier.weight(1f, false))
                if (track.explicit) ExplicitMark()
            }
            if (artist && track.artistLine.isNotEmpty()) Text(track.artistLine, 13, color = Ink.secondary)
        }
        Box(Modifier.size(32.dp, 40.dp).tap(label = "More") { menu = true }, Alignment.CenterEnd) {
            Icon("lucide-more-horizontal", 20.dp, label = "More")
            Menu(menu, { menu = false }) { trackMenu(context, track, list) }
        }
    }
}

/** Pushed to the right, a song plays next. The same is in its menu. */
@Composable
fun Modifier.swipeForNext(track: Track): Modifier {
    if (!track.playable) return this
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current
    val pushed = remember { Animatable(0f) }
    val icon = iconPainter("menu-play-next")
    return pointerInput(track.id) {
        val far = 72.dp.toPx()
        var at = 0f
        fun back() = scope.launch { pushed.animateTo(0f, spring(1f, 500f)) }
        detectHorizontalDragGestures(
            onDragStart = { at = 0f },
            onDragEnd = { if (at >= far) Player.enqueue(listOf(track), true); back() },
            onDragCancel = { back() },
        ) { change, by ->
            change.consume()
            val was = at
            at = (at + by).coerceIn(0f, far * 1.4f)
            if (was < far && at >= far) haptic.performHapticFeedback(HapticFeedbackType.LongPress)
            scope.launch { pushed.snapTo(at) }
        }
    }.drawWithContent {
        val x = pushed.value
        if (x > 0) {
            val side = 24.dp.toPx()
            translate((x - side) / 2, (size.height - side) / 2) {
                with(icon) { draw(Size(side, side), (x / 72.dp.toPx()).coerceIn(0f, 1f), ColorFilter.tint(Ink.accent)) }
            }
        }
        translate(x) { this@drawWithContent.drawContent() }
    }
}

/** A list's songs, with lines between them. */
fun LazyListScope.tracks(tracks: List<Track>, source: Source, numbered: Boolean = false) = items(tracks.size, { "${tracks[it].id} $it" }, { "track" }) { i ->
    Column(Modifier.padding(horizontal = 20.dp)) {
        TrackRow(tracks[i], Modifier.swipeForNext(tracks[i]), number = if (numbered) tracks[i].index ?: (i + 1) else null, artist = !numbered, list = source.id?.takeIf { it.startsWith("own:") }) { Player.play(tracks, i, source) }
        if (i < tracks.lastIndex) Divider(if (numbered) 38.dp else 60.dp)
    }
}

// Shelves

/** Opens an album, playlist or artist, and plays a song. */
fun open(item: Item, source: Source = Source("Home", "home")) {
    item.route?.let { Nav.open(it) } ?: item.track?.let { Player.play(it, source) }
}

@Composable
fun ItemCard(item: Item, width: Dp = 160.dp, onTap: () -> Unit = { open(item) }) {
    var menu by remember { mutableStateOf(false) }
    val context = LocalContext.current
    Column(Modifier.width(width).tap(onLong = { menu = true }, onTap = onTap), Arrangement.spacedBy(4.dp), if (item.isArtist) Alignment.CenterHorizontally else Alignment.Start) {
        val wide = item.wide && item.kind == "video"
        Box {
            Cover(item.thumbnail, width, 8.dp, Player.isPlaying(item), if (wide) width * 9 / 16 else width, item.isArtist)
            Menu(menu, { menu = false }) { itemMenu(context, item) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(item.title, 13, Modifier.weight(1f, false), align = if (item.isArtist) TextAlign.Center else TextAlign.Start)
            if (item.explicit) ExplicitMark()
        }
        if (!item.isArtist && item.line.isNotEmpty()) Text(item.line, 13, color = Ink.secondary)
    }
}

@Composable
fun ShelfTitle(title: String, strapline: String? = null, onOpen: (() -> Unit)? = null) = Column(
    (if (onOpen != null) Modifier.tap(onTap = onOpen) else Modifier).padding(horizontal = 20.dp),
) {
    if (!strapline.isNullOrEmpty()) Text(strapline, 13, color = Ink.secondary)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(title, 22, Modifier.weight(1f, false), Bold)
        if (onOpen != null) Icon("lucide-chevron-right", 20.dp, Ink.secondary)
    }
}

/** A row that stops at an item, as iOS's shelves do. */
@Composable
fun Sideways(spacing: Dp = 14.dp, content: LazyListScope.() -> Unit) {
    val state = rememberLazyListState()
    LazyRow(
        Modifier.fillMaxWidth(), state, PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(spacing),
        flingBehavior = rememberSnapFlingBehavior(state, SnapPosition.Start), content = content,
    )
}

@Composable
fun ShelfView(shelf: Shelf) = Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
    val songs = shelf.layout == "tracks"
    val more: (() -> Unit)? = when {
        shelf.seeAll != null -> { { Nav.open(Route.Browse(shelf.seeAll, shelf.title)) } }
        songs -> null
        else -> { { Nav.open(Route.Grid(shelf.title, shelf.items)) } }
    }
    ShelfTitle(shelf.title, shelf.strapline, more)
    if (songs) SongPages(shelf.items.mapNotNull { it.track }, Source(shelf.title, "home"))
    else Sideways {
        items(shelf.items.size) { i ->
            val item = shelf.items[i]
            ItemCard(item, if (item.isArtist) 126.dp else if (item.wide && item.kind == "video") 231.dp else 160.dp)
        }
    }
}

/** Songs in columns of four. */
@Composable
fun SongPages(tracks: List<Track>, source: Source) = BoxWithConstraints {
    val width = maxWidth - 54.dp
    val pages = tracks.chunked(4)
    Sideways {
        items(pages.size) { page ->
            Column(Modifier.width(width)) {
                pages[page].forEachIndexed { i, track ->
                    TrackRow(track) { Player.play(tracks, page * 4 + i, source) }
                    if (i < pages[page].lastIndex) Divider(60.dp)
                }
            }
        }
    }
}

/** Two cards side by side. */
fun LazyListScope.grid(items: List<Item>) {
    val rows = items.chunked(2)
    items(rows.size, contentType = { "grid" }) { i ->
        BoxWithConstraints(Modifier.padding(horizontal = 20.dp).padding(bottom = 18.dp)) {
            val width = (maxWidth - 16.dp) / 2
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) { for (item in rows[i]) ItemCard(item, width) }
        }
    }
}
