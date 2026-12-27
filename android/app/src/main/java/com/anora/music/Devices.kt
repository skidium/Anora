package com.anora.music

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** A computer on this Wi-Fi with Anora open, or one paired before. */
class Device(json: JSONObject) {
    val id = json.str("id")
    val name = json.str("name")
    val paired = json.optBoolean("paired")
    val near = json.optBoolean("near")
    val active = json.optBoolean("active")
    /** The song it plays. */
    val playing = json.text("playing")
}

/** Where the music plays: this phone and its headphones, or a computer. */
object Devices {
    private var list by mutableStateOf(emptyList<Device>())
    private var looking by mutableStateOf(false)
    /** The one the music is moving to; empty for this phone. */
    private var moving by mutableStateOf<String?>(null)

    fun open() { Card.open = { Sheet() } }

    private suspend fun load(look: Boolean) {
        try {
            list = (Core.call("devices", "look" to look) as? JSONArray).map(::Device)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("Anora", "no devices", e)
        }
    }

    private fun move(id: String?) {
        if (moving != null) return
        moving = id.orEmpty()
        app.launch {
            runCatching { Core.call("play_on", "id" to id) }.onFailure { Card.close(); Player.problem = it.message }
            load(false)
            moving = null
        }
    }

    private fun pair(id: String?, name: String) {
        val address = if (id == null) listOf("Address, like 192.168.1.20" to "") else emptyList()
        Card.type(name, address + ("Code from the computer" to ""), "Connect") { typed ->
            app.launch {
                runCatching { Core.call("pair", "id" to (id ?: typed[0]), "code" to typed.last()) }
                    .onSuccess { open() }.onFailure { Player.problem = it.message }
            }
        }
    }

    @Composable
    private fun Sheet() {
        val context = LocalContext.current
        LaunchedEffect(Unit) {
            load(false)
            while (true) {
                looking = list.none { it.near }
                load(true)
                looking = false
                delay(3000)
            }
        }
        val here = Player.state.device == null
        Card.Body("Play On", null) {
            Column {
                Row("This Phone", Player.output, icon = "lucide-headphones", onTap = { if (!here) move(null) }) { Mark(here, moving == "") }
                if (here) Row("Speakers and Headphones", arrow = true, onTap = { Card.close(); chooseOutput(context) })
                for (device in list) {
                    val about = when {
                        !device.paired -> "Tap to connect"
                        !device.near -> "Not found. Open Anora on it"
                        device.playing != null -> "Playing ${device.playing}"
                        else -> null
                    }
                    Row(device.name, about, icon = "lucide-monitor", onTap = { if (!device.paired) pair(device.id, "Connect to ${device.name}") else if (!device.active) move(device.id) }) {
                        Mark(device.active, moving == device.id)
                        if (device.paired && !device.active) Box(Modifier.tap(label = "Forget ${device.name}") {
                            Card.ask("Forget ${device.name}?", "To control it again, you need a new code from it.", "Forget") { app.launch { runCatching { Core.call("forget_device", "id" to device.id) }; load(false); open() } }
                        }.padding(4.dp)) { Icon("lucide-x", 17.dp, Ink.tertiary) }
                    }
                }
                Text(
                    if (looking) "Looking for computers…" else "To add a computer, click the devices button in Anora's player on it, then Add a Phone. Both need the same Wi-Fi.",
                    13, Modifier.padding(16.dp, 8.dp), color = Ink.secondary, lines = 5,
                )
                if (list.none { it.near }) Row("Enter an Address", arrow = true, onTap = { pair(null, "Connect to a Computer") })
            }
        }
    }

    @Composable
    private fun Mark(on: Boolean, busy: Boolean) {
        if (busy) Text("…", 17, color = Ink.secondary) else if (on) Icon("lucide-check", 19.dp, Ink.accent)
    }
}
