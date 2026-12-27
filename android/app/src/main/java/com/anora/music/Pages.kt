package com.anora.music

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.layout.ContentScale
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Where a tap can lead. */
sealed interface Route {
    class Album(val id: String) : Route
    class Playlist(val id: String) : Route
    class Artist(val id: String) : Route
    class Browse(val link: Link, val title: String) : Route
    class Grid(val title: String, val items: List<Item>) : Route
    /** The saved albums, playlists or artists. */
    class Saved(val title: String, val kind: String) : Route
    data object Songs : Route
}

/** A page on a tab's stack. It keeps what it loaded, so going back shows it at once. */
class Entry(val route: Route) {
    val id = ++last
    val list = Loader { (route as? Route.Album)?.let { ListPage(Core.page("album", "id" to it.id), true) } ?: ListPage(Core.page("playlist", "id" to (route as Route.Playlist).id), false) }
    val artist = Loader { ArtistPage(Core.page("artist", "id" to (route as Route.Artist).id)) }
    val browse = Loader { (route as Route.Browse).link.let { BrowsePage(Core.page("browse", "id" to it.id, "params" to it.params)) } }

    private companion object { var last = 0 }
}

enum class Tab(val title: String, val icon: String) {
    Home("Home", "nav-home"), New("New", "nav-new"), Radio("Radio", "menu-radio"), Library("Library", "nav-all-playlists"), Search("Search", "nav-search")
}

object Nav {
    var tab by mutableStateOf(Tab.Home); private set
    /** The tab the search came from, which its bar leads back to. */
    var before by mutableStateOf(Tab.Home); private set
    val stacks = Tab.entries.associateWith { mutableStateListOf<Entry>() }
    val stack get() = stacks.getValue(tab)
    var player by mutableStateOf(false)
    /** The bars at the bottom make room while a page is read. */
    var small by mutableStateOf(false)

    fun open(route: Route) {
        player = false
        small = false
        stack.add(Entry(route))
    }
    fun back() { stack.removeLastOrNull(); small = false }
    fun show(to: Tab) {
        small = false
        if (to == tab) stack.clear() else {
            if (tab != Tab.Search) before = tab
            tab = to
        }
    }
}

object Feeds {
    val home = Loader { Core.page("home").shelves() }
    val explore = Loader { Core.page("explore").shelves() }
    val moods = Loader { (Core.call("moods") as org.json.JSONArray).map(::CategoryGroup) }
}

/** The room the bars at the bottom take. */
val BarsRoom = 170.dp

@Composable
fun rootPadding() = WindowInsets.statusBars.asPaddingValues().calculateTopPadding().let { PaddingValues(top = it + 8.dp, bottom = BarsRoom) }

@Composable
private fun Page(content: LazyListScope.() -> Unit) = LazyColumn(Modifier.fillMaxSize(), contentPadding = rootPadding(), content = content)

private fun LazyListScope.title(title: String) = item("title") { Text(title, 34, Modifier.padding(horizontal = 20.dp).padding(bottom = 10.dp), Bold) }

private fun LazyListScope.shelves(shelves: List<Shelf>) = items(shelves.size, contentType = { "shelf" }) { i ->
    Box(Modifier.padding(bottom = 30.dp)) { ShelfView(shelves[i]) }
}

@Composable
fun TabPage(tab: Tab) = when (tab) {
    Tab.Home -> HomePage()
    Tab.New -> NewPage()
    Tab.Radio -> RadioPage()
    Tab.Library -> LibraryPage()
    Tab.Search -> SearchPage()
}

@Composable
private fun HomePage() = Loaded(Feeds.home) { shelves ->
    val picks = shelves.firstOrNull { it.layout == "square" }
    val recent = Library.recent.take(20)
    Page {
        title("Home")
        if (picks != null) item("picks") {
            Column(Modifier.padding(bottom = 30.dp), Arrangement.spacedBy(10.dp)) {
                ShelfTitle("Top Picks for You")
                Sideways { items(picks.items.size) { TopPick(picks.items[it]) } }
            }
        }
        if (recent.isNotEmpty()) item("recent") {
            Column(Modifier.padding(bottom = 30.dp), Arrangement.spacedBy(10.dp)) {
                ShelfTitle("Recently Played")
                Sideways {
                    items(recent.size, { recent[it].id }) { i ->
                        val track = recent[i]
                        ItemCard(remember(track) { track.item }) { Player.play(track, Source("Recently Played", "home")) }
                    }
                }
            }
        }
        shelves(shelves - setOfNotNull(picks))
    }
}

/** A song as a card on a shelf. */
val Track.item get() = Item(org.json.JSONObject(json.toString()).put("kind", "song").put("id", id).put("subtitle", ""))

/** The large card: the picture, and what it is on a blur of the picture. */
@Composable
private fun TopPick(item: Item) {
    var menu by remember { mutableStateOf(false) }
    val context = LocalContext.current
    Column(Modifier.width(240.dp).tap(onLong = { menu = true }) { open(item) }.clip(RoundedCornerShape(14.dp)).background(Ink.fill)) {
        Box {
            Cover(item.thumbnail, 240.dp, 0.dp, Player.isPlaying(item))
            Menu(menu, { menu = false }) { itemMenu(context, item) }
        }
        Box(Modifier.size(240.dp, 84.dp), Alignment.Center) {
            Picture(rememberBlurred(item.thumbnail), Modifier.fillMaxSize())
            Box(Modifier.fillMaxSize().background(Color.Black.copy(0.35f)))
            Column(Modifier.padding(horizontal = 12.dp), Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally) {
                Text(item.title, 15, weight = Semibold, color = Color.White, lines = 2, align = TextAlign.Center)
                if (item.line.isNotEmpty()) Text(item.line, 13, color = Color.White.copy(0.75f), align = TextAlign.Center)
            }
        }
    }
}

@Composable
private fun NewPage() = Loaded(Feeds.explore) { shelves ->
    val featured = shelves.firstOrNull { it.layout == "square" }?.items.orEmpty().take(6)
    Page {
        title("New")
        if (featured.isNotEmpty()) item("featured") {
            BoxWithConstraints(Modifier.padding(bottom = 30.dp)) {
                val width = maxWidth - 40.dp
                Sideways(12.dp) {
                    items(featured.size) { i ->
                        val item = featured[i]
                        Column(Modifier.width(width).tap { open(item) }) {
                            Text("NEW RELEASE", 11, weight = Semibold, color = Ink.secondary)
                            Text(item.title, 20)
                            Text(item.line, 20, color = Ink.secondary)
                            Cover(item.thumbnail, width, 10.dp, Player.isPlaying(item), width / 1.5f, modifier = Modifier.padding(top = 6.dp))
                        }
                    }
                }
            }
        }
        shelves(shelves)
    }
}

@Composable
private fun RadioPage() {
    val seeds = (Library.recent + Library.songs).distinctBy { it.id }.take(30)
    if (seeds.isEmpty()) return Empty("No Stations Yet", "Play a song, and a station of music like it appears here.")
    Page {
        title("Radio")
        item("stations") { Box(Modifier.padding(bottom = 6.dp)) { ShelfTitle("Stations for You") } }
        items(seeds.size, { seeds[it].id }) { i ->
            val track = seeds[i]
            Column(Modifier.padding(horizontal = 20.dp)) {
                Row(Modifier.fillMaxWidth().tap { Player.station(track) }.padding(vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    Cover(track.thumbnail, 84.dp, 10.dp)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                        Text("${track.title} Station", 17, weight = Semibold, lines = 2)
                        Text(track.artistLine, 15, color = Ink.secondary)
                    }
                    Box(Modifier.size(30.dp).background(Ink.accent, CircleShape), Alignment.Center) { Icon("t-play", 17.dp, Color.White) }
                }
                Divider(98.dp)
            }
        }
    }
}

// Library

private val savedKinds = listOf(Route.Saved("Playlists", "playlist") to "lucide-list-music", Route.Saved("Artists", "artist") to "nav-artists", Route.Saved("Albums", "album") to "nav-albums")

@Composable
private fun LibraryPage() = Page {
    title("Library")
    items(4) { i ->
        val (route, icon) = savedKinds.getOrNull(i) ?: (Route.Songs to "nav-songs")
        Column(Modifier.padding(horizontal = 20.dp).tap { Nav.open(route) }) {
            Row(Modifier.fillMaxWidth().height(48.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Icon(icon, 26.dp, Ink.accent)
                Text((route as? Route.Saved)?.title ?: "Songs", 20, Modifier.weight(1f))
                Icon("lucide-chevron-right", 18.dp, Ink.tertiary)
            }
            Divider(40.dp)
        }
    }
    val items = Library.items.take(30)
    if (items.isNotEmpty()) {
        item("recent") { Text("Recently Added", 22, Modifier.padding(20.dp, 24.dp, 20.dp, 12.dp), Bold) }
        grid(items)
    } else if (Library.songs.isEmpty()) item("empty") {
        Empty("Your Library Is Empty", "Albums, playlists and artists you add show up here.", Modifier.fillMaxWidth())
    }
}

// Search

object Search {
    var text by mutableStateOf(""); private set
    var filter by mutableStateOf("Top Results")
    var results by mutableStateOf<SearchResults?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    private var job: Job? = null

    /** Looks for what is typed, once the typing rests. */
    fun type(new: String, wait: Long = 700) {
        if (new == text && wait > 0) return
        text = new
        error = null
        job?.cancel()
        val query = new.trim()
        if (query.isEmpty()) { results = null; filter = "Top Results"; return }
        job = app.launch {
            delay(wait)
            try {
                results = SearchResults(Core.page("search", "q" to query))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message ?: "Something went wrong"
            }
        }
    }
}

@Composable
private fun SearchPage() {
    val results = Search.results
    val error = Search.error
    if (error != null) return Empty("Can't Search", error)
    if (Search.text.isBlank()) return SearchCategories()
    if (results == null) return Box(Modifier.fillMaxSize(), Alignment.Center) { Spinner() }
    val filters = listOf("Top Results" to results.top, "Songs" to results.songs, "Albums" to results.albums, "Artists" to results.artists, "Playlists" to results.playlists)
    val items = filters.first { it.first == Search.filter }.second
    Page {
        title("Search")
        item("filters") {
            LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(bottom = 8.dp)) {
                items(filters.size) { i ->
                    val name = filters[i].first
                    val on = name == Search.filter
                    Text(name, 15, Modifier.tap { Search.filter = name }.background(if (on) Ink.accent else Ink.fill, CircleShape).padding(14.dp, 8.dp), Semibold, if (on) Color.White else Ink.primary)
                }
            }
        }
        if (items.isEmpty()) item("none") { Empty("No Results", "Check the spelling, or try something else.", Modifier.fillMaxWidth()) }
        items(items.size, { "${Search.filter} ${items[it].id}" }) { i ->
            val item = items[i]
            Column(Modifier.padding(horizontal = 20.dp)) {
                val track = item.track
                if (track != null) TrackRow(track) { Player.play(track, Source("Search", "search")) } else ItemRow(item)
                Divider(60.dp)
            }
        }
    }
}

@Composable
private fun ItemRow(item: Item) {
    var menu by remember { mutableStateOf(false) }
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth().tap(onLong = { menu = true }) { open(item) }.padding(vertical = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Cover(item.thumbnail, 48.dp, 6.dp, Player.isPlaying(item), round = item.isArtist)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(item.title, 17)
            Text(if (item.isArtist) "Artist" else item.subtitle, 13, color = Ink.secondary)
        }
        Icon("lucide-chevron-right", 16.dp, Ink.tertiary)
        Menu(menu, { menu = false }) { itemMenu(context, item) }
    }
}

@Composable
private fun SearchCategories() = Loaded(Feeds.moods) { groups ->
    Page {
        title("Search")
        for (group in groups) {
            item { Text(group.title, 22, Modifier.padding(horizontal = 20.dp).padding(top = 6.dp, bottom = 10.dp), Bold) }
            val rows = group.categories.chunked(2)
            items(rows.size, contentType = { "tiles" }) { i ->
                Row(Modifier.padding(horizontal = 20.dp).padding(bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
                    for (category in rows[i]) Tile(category, Modifier.weight(1f))
                    if (rows[i].size == 1) Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun Tile(category: Category, modifier: Modifier) {
    val colors = remember(category) {
        val hsv = FloatArray(3).also { android.graphics.Color.colorToHSV(category.color, it) }
        val grey = hsv[1] < 0.1f
        fun shade(bright: Float) = Color.hsv(hsv[0], if (grey) hsv[1] else maxOf(hsv[1], 0.7f), minOf(hsv[2], if (grey) 0.5f else 0.72f) * bright)
        listOf(shade(1f), shade(0.72f))
    }
    Box(
        modifier.tap { Nav.open(Route.Browse(category.link, category.title)) }.heightIn(min = 104.dp).background(Brush.linearGradient(colors), RoundedCornerShape(12.dp)).padding(12.dp),
        Alignment.BottomStart,
    ) {
        BasicText(category.title, maxLines = 2, style = TextStyle(Color.White, 15.sp, Bold, fontFamily = font(), shadow = Shadow(Color.Black.copy(0.3f), Offset(0f, 2f), 6f)))
    }
}

// Pages that open on top

@Composable
fun EntryPage(entry: Entry) = when (val route = entry.route) {
    is Route.Album -> Detail(right = { ListButtons(entry, true) }) { ListBody(entry, true) }
    is Route.Playlist -> Detail(right = { ListButtons(entry, false) }) { ListBody(entry, false) }
    is Route.Artist -> Detail(right = { ArtistButtons(entry) }, plain = true) { ArtistBody(entry) }
    is Route.Browse -> Detail { BrowseBody(entry, route) }
    is Route.Grid -> Detail { DetailList { title(route.title); grid(route.items) } }
    is Route.Saved -> Detail { SavedBody(route) }
    Route.Songs -> Detail { SongsBody() }
}

/** A page with a back button; its content scrolls under the buttons. */
@Composable
private fun Detail(right: @Composable RowScope.() -> Unit = {}, plain: Boolean = false, content: @Composable () -> Unit) = Box(Modifier.fillMaxSize().background(Ink.background)) {
    content()
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    if (!plain) Box(Modifier.fillMaxWidth().height(top + 30.dp).background(Brush.verticalGradient(0f to Ink.background.copy(0.95f), 0.5f to Ink.background.copy(0.8f), 1f to Ink.background.copy(0f))))
    Row(Modifier.fillMaxWidth().padding(top = top).padding(horizontal = 16.dp, vertical = 4.dp), Arrangement.spacedBy(10.dp)) {
        RoundButton("lucide-chevron-left", "Back") { Nav.back() }
        Spacer(Modifier.weight(1f))
        right()
    }
}

@Composable
private fun DetailList(content: LazyListScope.() -> Unit) = LazyColumn(
    Modifier.fillMaxSize(), content = content,
    contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 60.dp, bottom = BarsRoom),
)

@Composable
private fun SavedBody(route: Route.Saved) {
    val items = Library.items(route.kind)
    if (items.isEmpty()) return Empty("No ${route.title}", "${route.title} you add show up here.")
    DetailList {
        title(route.title)
        if (route.kind == "artist") items(items.size) { i -> Column(Modifier.padding(horizontal = 20.dp)) { ItemRow(items[i]); Divider(60.dp) } }
        else grid(items)
    }
}

@Composable
private fun SongsBody() {
    val songs = Library.songs
    if (songs.isEmpty()) return Empty("No Songs", "Songs you add show up here.")
    val source = Source("Songs", "library")
    DetailList {
        title("Songs")
        item("play") { PlayButtons(songs, source, Modifier.padding(horizontal = 20.dp).padding(bottom = 10.dp)) }
        tracks(songs, source)
    }
}

@Composable
private fun BrowseBody(entry: Entry, route: Route.Browse) = Loaded(entry.browse) { page ->
    if (page.shelves.isEmpty() && page.grid.isEmpty() && page.tracks.isEmpty()) return@Loaded Empty(route.title, "There is nothing here right now.")
    DetailList {
        title(page.title.ifEmpty { route.title })
        shelves(page.shelves)
        grid(page.grid)
        tracks(page.tracks, Source(page.title.ifEmpty { route.title }, "playlist", route.link.id))
    }
}

@Composable
private fun PlayButtons(tracks: List<Track>, source: Source, modifier: Modifier = Modifier) = Row(modifier, Arrangement.spacedBy(14.dp)) {
    @Composable
    fun button(name: String, icon: String, run: () -> Unit) = Row(
        Modifier.weight(1f).height(48.dp).tap(onTap = run).background(Ink.fill, CircleShape), Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Icon(icon, 20.dp, Ink.accent)
        Text(name, 17, weight = Semibold, color = Ink.accent)
    }
    button("Play", "t-play") { Player.play(tracks, 0, source) }
    button("Shuffle", "t-shuffle") { Player.shuffle(tracks, source) }
}

@Composable
private fun RowScope.ListButtons(entry: Entry, album: Boolean) {
    val page = entry.list.value ?: return
    val saved = Library.has(page.id)
    RoundButton(if (saved) "lucide-check" else "lucide-plus", if (saved) "Remove from Library" else "Add to Library", if (saved) Ink.accent else Ink.primary) {
        val header = page.header
        Library.toggle(Item.of(if (album) "album" else "playlist", page.id, header.title, header.subtitle, header.artistsJson, header.thumbnail))
    }
    Box {
        var menu by remember { mutableStateOf(false) }
        RoundButton("lucide-more-horizontal", "More") { menu = true }
        Menu(menu, { menu = false }) {
            listOf(Choice("Play Next", "menu-play-next") { Player.enqueue(page.tracks, true) }, Choice("Play Last", "menu-play-last") { Player.enqueue(page.tracks, false) })
        }
    }
}

@Composable
private fun ListBody(entry: Entry, album: Boolean) = Loaded(entry.list) { page ->
    val header = page.header
    val source = Source(header.title, if (album) "album" else "playlist", page.id)
    DetailList {
        item("header") {
            Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Cover(header.thumbnail, 258.dp, 10.dp, modifier = Modifier.shadow(18.dp, RoundedCornerShape(10.dp)))
                Text(header.title, 22, Modifier.padding(top = 18.dp), Bold, lines = 3, align = TextAlign.Center)
                header.artists.firstOrNull()?.let { artist ->
                    Text(header.artists.line, 20, Modifier.tap { Nav.open(Route.Artist(artist.id ?: "name:${artist.name}")) }.padding(vertical = 2.dp), color = Ink.accent, align = TextAlign.Center)
                }
                if (header.subtitle.isNotEmpty()) Text(header.subtitle, 12, Modifier.padding(top = 2.dp), Semibold, Ink.secondary, 2, TextAlign.Center)
                PlayButtons(page.tracks, source, Modifier.padding(top = 16.dp))
                if (!header.description.isNullOrBlank()) Description(header.description, 2, Modifier.padding(top = 14.dp))
                Spacer(Modifier.height(12.dp))
            }
        }
        tracks(page.tracks, source, album)
        if (header.meta.isNotEmpty()) item("meta") { Text(header.meta, 13, Modifier.padding(20.dp, 14.dp), color = Ink.secondary, lines = 3) }
        item("room") { Spacer(Modifier.height(24.dp)) }
        shelves(page.more)
    }
}

/** A few lines, and all of them after a tap. */
@Composable
private fun Description(text: String, lines: Int, modifier: Modifier = Modifier, size: Int = 13) {
    var open by remember { mutableStateOf(false) }
    Text(text, size, modifier.fillMaxWidth().tap { open = !open }, color = Ink.secondary, lines = if (open) Int.MAX_VALUE else lines)
}

// Artist

@Composable
private fun RowScope.ArtistButtons(entry: Entry) {
    val page = entry.artist.value ?: return
    val context = LocalContext.current
    val saved = Library.has(page.id)
    fun toggle() = Library.toggle(Item.of("artist", page.id, page.name, "Artist", org.json.JSONArray(), page.hero))
    RoundButton(if (saved) "t-star-filled" else "t-star", if (saved) "Unfavourite" else "Favourite", if (saved) Ink.accent else Ink.primary) { toggle() }
    Box {
        var menu by remember { mutableStateOf(false) }
        RoundButton("lucide-more-horizontal", "More") { menu = true }
        Menu(menu, { menu = false }) {
            listOfNotNull(
                Choice(if (saved) "Unfavourite" else "Favourite", if (saved) "t-star-filled" else "t-star") { toggle() },
                Choice("Share Artist", "menu-share") { share(context, "https://music.youtube.com/channel/${page.id}") },
                page.songs.firstOrNull()?.let { Choice("Create Station", "menu-radio") { Player.station(it) } },
            )
        }
    }
}

@Composable
private fun ArtistBody(entry: Entry) = Loaded(entry.artist) { page ->
    val source = Source(page.name, "artist", page.id)
    val latest = page.shelves.filter { it.layout == "square" }.mapNotNull { it.items.firstOrNull() }
        .filter { it.kind == "album" }.maxByOrNull { it.subtitle.takeLast(4).toIntOrNull() ?: 0 }
    val similar = page.shelves.filter { it.layout == "circle" }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = BarsRoom)) {
        item("hero") {
            BoxWithConstraints(Modifier.fillMaxWidth().aspectRatio(1f).background(Ink.fill)) {
                Picture(rememberCover(page.hero, 1200), Modifier.fillMaxSize(), ContentScale.Crop)
                Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.5f to Color.Transparent, 1f to Color.Black.copy(0.5f))))
                Row(Modifier.align(Alignment.BottomStart).padding(20.dp, 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Text(page.name, 34, Modifier.weight(1f), Bold, Color.White, 2)
                    if (page.songs.isNotEmpty()) Box(Modifier.size(44.dp).tap(label = "Play") { Player.play(page.songs, 0, source) }.background(Ink.accent, CircleShape), Alignment.Center) {
                        Icon("t-play", 26.dp, Color.White, label = "Play")
                    }
                }
            }
        }
        item("room") { Spacer(Modifier.height(20.dp)) }
        if (latest != null) item("latest") {
            Row(Modifier.fillMaxWidth().tap { open(latest) }.padding(horizontal = 20.dp).padding(bottom = 30.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Cover(latest.thumbnail, 98.dp, 8.dp, Player.isPlaying(latest))
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text("LATEST RELEASE", 11, weight = Semibold, color = Ink.secondary)
                    Text(latest.title, 17, weight = Semibold, lines = 2)
                    Text(latest.subtitle, 13, color = Ink.secondary)
                }
                val saved = Library.has(latest.id)
                Box(Modifier.size(30.dp).tap { Library.toggle(latest) }.background(Ink.fill, CircleShape), Alignment.Center) {
                    Icon(if (saved) "lucide-check" else "lucide-plus", 17.dp, Ink.accent, label = if (saved) "Remove from Library" else "Add to Library")
                }
            }
        }
        if (page.songs.isNotEmpty()) item("songs") {
            Column(Modifier.padding(bottom = 30.dp), Arrangement.spacedBy(10.dp)) {
                ShelfTitle("Top Songs", onOpen = page.songsSeeAll?.let { { Nav.open(Route.Playlist(it.id)) } })
                SongPages(page.songs, source)
            }
        }
        shelves(page.shelves - similar.toSet())
        if (!page.description.isNullOrBlank() || similar.isNotEmpty()) item("about") {
            Column(Modifier.fillMaxWidth().background(Ink.raised).padding(vertical = 24.dp), Arrangement.spacedBy(28.dp)) {
                if (!page.description.isNullOrBlank()) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ShelfTitle("About")
                    Description(page.description, 3, Modifier.padding(horizontal = 20.dp), 15)
                }
                for (shelf in similar) ShelfView(shelf)
            }
        }
    }
}
