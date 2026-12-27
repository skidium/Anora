package com.anora.music

import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONArray
import org.json.JSONObject

enum class Service(val id: String, val title: String, val about: String, val icon: String) {
    YouTube("youtube", "YouTube Music", "Your playlists and your own recommendations", "brand-si-youtubemusic"),
    Spotify("spotify", "Spotify", "Your playlists, played from YouTube Music", "brand-si-spotify"),
    LastFm("lastfm", "Last.fm", "Keeps a record of what you play", "lucide-audio-lines"),
    ListenBrainz("listenbrainz", "ListenBrainz", "A free and open record of what you play", "lucide-history"),
    Navidrome("navidrome", "Navidrome", "The music on your own server", "lucide-headphones"),
}

object Accounts {
    class Account(val name: String, val expired: Boolean)

    var all by mutableStateOf(emptyMap<Service, Account>()); private set
    /** Whether a Last.fm key was entered before. */
    var lastfmKey by mutableStateOf(false); private set
    var busy by mutableStateOf(false); private set

    suspend fun load() {
        val json = runCatching { Core.call("accounts") as JSONObject }.getOrNull() ?: return
        all = Service.entries.mapNotNull { s -> json.optJSONObject(s.id)?.let { s to Account(it.str("name"), it.optBoolean("expired")) } }.toMap()
        lastfmKey = json.optBoolean("lastfm_key")
    }

    private fun working(run: suspend () -> Unit) {
        busy = true
        act { try { run() } finally { busy = false } }
    }

    private fun changed(service: Service) {
        if (service == Service.YouTube) Feeds.reset()
        if (service == Service.Navidrome) Server.reset()
        for (stack in Nav.stacks.values) for (entry in stack) if ((entry.route as? Route.AccountPlaylists)?.service == service) entry.saved.reset()
    }

    fun signOut(service: Service) = working { Core.call("sign_out", "account" to service.id); load(); changed(service) }

    /** The login is on the service's own page; once its cookies are there, only they are kept. */
    fun signIn(service: Service) {
        val youtube = service == Service.YouTube
        val (site, domain) = if (youtube) "https://music.youtube.com" to ".youtube.com" else "https://open.spotify.com" to ".spotify.com"
        Web.open(
            if (youtube) "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F"
            else "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F",
        ) {
            val cookies = CookieManager.getInstance().getCookie(site).orEmpty().split("; ").filter { '=' in it }.associate { it.substringBefore('=') to it.substringAfter('=') }
            val done = if (youtube) "SAPISID" in cookies && ("__Secure-1PSID" in cookies || "SID" in cookies) && "LOGIN_INFO" in cookies else "sp_dc" in cookies
            if (done) {
                Core.call("sign_in", "account" to service.id, "cookies" to JSONArray(cookies.map { (name, value) -> JSONObject().put("name", name).put("value", value).put("domain", domain).put("path", "/") }))
                load()
                changed(service)
            }
            done
        }
    }

    fun lastfm(key: String? = null, secret: String? = null) = working {
        val address = Core.call("lastfm_start", "key" to key, "secret" to secret) as String
        lastfmKey = true
        Web.open(address) { (Core.call("lastfm_finish") == true).also { if (it) load() } }
    }

    fun navidrome(server: String, user: String, password: String) = working {
        Core.call("navidrome_connect", "server" to server, "user" to user, "password" to password)
        load()
        changed(Service.Navidrome)
    }

    fun listenBrainz(token: String) = working { Core.call("listenbrainz_connect", "token" to token); load() }
}

/** A service's own page over the app. It closes by itself once `done` says so. */
object Web {
    class Page(val address: String, val done: suspend () -> Boolean)

    var page by mutableStateOf<Page?>(null); private set

    fun open(address: String, done: suspend () -> Boolean) = act { forget(); page = Page(address, done) }
    fun close() { page = null; act { forget() } }

    /** Nobody stays signed in to the page itself. */
    private suspend fun forget() {
        suspendCancellableCoroutine { go -> CookieManager.getInstance().removeAllCookies { go.resume(Unit) } }
        CookieManager.getInstance().flush()
        WebStorage.getInstance().deleteAllData()
    }
}

@SuppressLint("SetJavaScriptEnabled") // The sign-in pages need it, and get no way into the app.
@Composable
fun WebPage(page: Web.Page) {
    var host by remember(page) { mutableStateOf(Uri.parse(page.address).host.orEmpty()) }
    var view by remember(page) { mutableStateOf<WebView?>(null) }
    BackHandler { view?.takeIf { it.canGoBack() }?.goBack() ?: Web.close() }
    LaunchedEffect(page) {
        while (true) {
            delay(2000)
            val done = try {
                page.done()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Card.say("Couldn't Sign In", e.message ?: "Try again in a moment.")
                true
            }
            if (done) break
        }
        Web.close()
    }
    Column(Modifier.fillMaxSize().background(Ink.background).tap(faded = 1f) {}.safeDrawingPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Text("Cancel", 17, Modifier.tap { Web.close() }.padding(vertical = 10.dp), color = Ink.accent)
            Icon("lucide-shield-check", 16.dp, Ink.secondary)
            Text(host, 15, Modifier.weight(1f), color = Ink.secondary)
        }
        AndroidView({ context ->
            WebView(context).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
                webViewClient = object : WebViewClient() {
                    override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) { host = Uri.parse(url).host.orEmpty() }
                    // A link that opens another app (spotify:, intent:) stays here instead.
                    override fun shouldOverrideUrlLoading(view: WebView, request: android.webkit.WebResourceRequest) = request.url.scheme != "https"
                }
                loadUrl(page.address)
                view = this
            }
        }, Modifier.fillMaxSize(), onRelease = { it.destroy() })
    }
}

@Composable
fun AccountBody(service: Service) {
    LaunchedEffect(Unit) { Accounts.load() }
    val account = Accounts.all[service]
    val context = LocalContext.current
    fun browse(address: String) = act { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    var key by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var again by remember { mutableStateOf(false) }
    val button = Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 26.dp)
    DetailList {
        title(service.title)
        item("state") {
            Group(footer = if (service == Service.YouTube || service == Service.Spotify) "You sign in on the service's own page, which closes by itself. Anora never sees your password." else null) {
                if (account != null && account.expired) Row("The sign-in has ended. Sign in again.", color = Ink.accent)
                else Row(if (account == null) "Not Signed In" else if (account.name.isEmpty()) "Signed In" else "Signed in as ${account.name}", service.about, icon = service.icon)
            }
        }
        if (Accounts.busy) item("busy") { Box(Modifier.fillMaxWidth().padding(20.dp), Alignment.Center) { Spinner(28.dp, Ink.secondary) } }
        else if (account != null && !account.expired) {
            item("choices") {
                when (service) {
                    Service.YouTube -> Group(footer = "The star also adds the song to Liked Music on YouTube Music.") { Switch("Favourites on YouTube Music", Settings.favouritesOnYouTube) { Settings.favouritesOnYouTube = it } }
                    Service.Spotify, Service.Navidrome -> Unit
                    else -> Group {
                        if (service == Service.LastFm) Switch("Send Plays to Last.fm", Settings.lastfm) { Settings.lastfm = it }
                        else Switch("Send Plays to ListenBrainz", Settings.listenBrainz) { Settings.listenBrainz = it }
                        Switch("Show What's Playing Now", Settings.nowPlaying, "On Last.fm and ListenBrainz.") { Settings.nowPlaying = it }
                    }
                }
            }
            item("out") { Capsule("Sign Out", button, plain = true) { Accounts.signOut(service) } }
        } else when (service) {
            Service.YouTube, Service.Spotify -> item("in") { Capsule("Sign In", button) { Accounts.signIn(service) } }
            Service.LastFm -> if (Accounts.lastfmKey && !again) item("in") {
                Column {
                    Capsule("Connect", button) { Accounts.lastfm() }
                    Text("Use Another Key", 15, Modifier.fillMaxWidth().tap { again = true }.padding(16.dp), color = Ink.accent, align = androidx.compose.ui.text.style.TextAlign.Center)
                }
            } else item("key") {
                Column {
                    Group(footer = "Last.fm needs a free API key of your own. You only enter it once.") {
                        Column(Modifier.padding(14.dp), Arrangement.spacedBy(10.dp)) {
                            Field(key, "API key") { key = it }
                            Field(secret, "Shared secret") { secret = it }
                        }
                        Row("Get a Free API Key", color = Ink.accent, onTap = { browse("https://www.last.fm/api/account/create") })
                    }
                    Capsule("Save and Connect", button, enabled = key.isNotBlank() && secret.isNotBlank()) { Accounts.lastfm(key, secret) }
                }
            }
            Service.Navidrome -> item("server") {
                Column {
                    Group(footer = "For example 192.168.1.5:4533, or your server's web address. Anora keeps a sign-in token, not your password.") {
                        Column(Modifier.padding(14.dp), Arrangement.spacedBy(10.dp)) {
                            Field(key, "Server address") { key = it }
                            Field(secret, "Username") { secret = it }
                            Field(password, "Password", hidden = true) { password = it }
                        }
                    }
                    Capsule("Connect", button, enabled = key.isNotBlank() && secret.isNotBlank()) { Accounts.navidrome(key.trim(), secret.trim(), password); password = "" }
                }
            }
            Service.ListenBrainz -> item("token") {
                Column {
                    Group(footer = "Copy the user token from your ListenBrainz settings and paste it here.") {
                        Column(Modifier.padding(14.dp)) { Field(key, "User token") { key = it } }
                        Row("Open ListenBrainz Settings", color = Ink.accent, onTap = { browse("https://listenbrainz.org/settings/") })
                    }
                    Capsule("Connect", button, enabled = key.isNotBlank()) { Accounts.listenBrainz(key.trim()) }
                }
            }
        }
    }
}
