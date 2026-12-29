package com.anora.music.connect

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ComputerTest {
    /** Values checked with OpenSSL. */
    @Test fun agreesOnAKey() {
        val a = "77076d0a7318a57d3c16c17251b26645df4c2f92ebc0992ac177fba51db92c2a".unhex()
        val b = "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb".unhex()
        assertEquals("f8a9535a2d2ff605e8e144d54f4ef5c62313a2055dbb21fddd3fd9c299eb015d", X25519.publicKey(a).hex())
        assertEquals("ec555394277877e3ef665c2af39d396d8572f112cc8ce2af0972cb6a3989406d", X25519.shared(a, X25519.publicKey(b)).hex())
        assertEquals("ec555394277877e3ef665c2af39d396d8572f112cc8ce2af0972cb6a3989406d", X25519.shared(b, X25519.publicKey(a)).hex())
    }

    /** A song the computer shares moves between both like any other, and plays here from the computer. */
    @Test fun keepsSharedSongs() {
        val id = "shared:" + "ab".repeat(16)
        val shown = ConnectTrack(id, "Song", durationMs = 65_000, thumbnail = "shared:cover:" + "ab".repeat(16))
        assertEquals(shown, shown.toJson().toTrack())
        assertEquals(true, isPortable(id))
        assertEquals("shared://song/" + "ab".repeat(16), shown.toSong().localUri)
        assertEquals(null, song("abc").toSong().localUri)
        assertEquals(false, isPortable("local:C:/song.mp3"))
    }

    private fun song(id: String) = ConnectTrack(id.padEnd(11, '_'), id)
    private fun heard(ids: List<String>, at: Int) = buildJsonObject {
        put("index", at)
        put("entries", buildJsonArray { ids.forEach { add(buildJsonObject { put("track", song(it).toJson()) }) } })
    }

    /** What the computer does with each order (crates/state/src/player.rs). */
    private fun played(ids: List<String>, at: Int, orders: List<JsonObject>): List<String> {
        val queue = ids.map { song(it).id }.toMutableList()
        for (order in orders) {
            val o = order.getValue("do").jsonObject
            fun n(name: String) = o.getValue(name).jsonPrimitive.int
            when (o.getValue("cmd").jsonPrimitive.content) {
                "enqueue" -> queue.addAll(at + 1, (o.getValue("tracks") as JsonArray).map { (it.jsonObject.getValue("video_id") as JsonPrimitive).content })
                "move" -> queue.add(n("to"), queue.removeAt(n("from")))
                "remove" -> queue.removeAt(n("index"))
            }
        }
        return queue.map { it.trimEnd('_') }
    }

    private fun check(from: String, at: Int, to: String, windowStart: Int = 0) {
        val computer = ComputerQueue()
        val old = from.map { it.toString() }
        computer.heardQueue(heard(old, at))
        val wanted = to.map { it.toString() }
        val orders = computer.change(Queue(wanted.drop(windowStart).map(::song), at - windowStart), true, 0L)
        assertEquals("$from -> $to", wanted, played(old, at, orders))
        assertEquals("asking again changes nothing", 0, computer.change(Queue(wanted.map(::song), at), true, 0L).size)
    }

    @Test fun editsTheQueueInPlace() {
        check("abcdef", 1, "abXcdef")
        check("abcdef", 1, "abcdefXY")
        check("abcdef", 1, "abcXYdef")
        check("abcdef", 1, "abdef")
        check("abcdef", 1, "abfcde")
        check("abcdef", 1, "abfedc")
        check("abcdef", 1, "ab")
        check("ab", 1, "abXYZ")
        check("abcdef", 2, "abcXd", windowStart = 2)
    }

    @Test fun leavesTheComputersOwnFilesAlone() {
        val computer = ComputerQueue()
        val files = heard(listOf("a", "FILE", "b", "c"), 0).let { json ->
            JsonObject(json + ("entries" to JsonArray((json.getValue("entries") as JsonArray).mapIndexed { i, e ->
                if (i == 1) buildJsonObject { put("track", ConnectTrack("local:/x", "x").toJson()) } else e
            })))
        }
        assertEquals(listOf("a", "b", "c"), computer.heardQueue(files)?.tracks?.map { it.title })
        val orders = computer.change(Queue(listOf("a", "c").map(::song), 0), true, 0L)
        assertEquals(listOf("remove" to 2), orders.map { it.getValue("do").jsonObject.let { o -> o.getValue("cmd").jsonPrimitive.content to o.getValue("index").jsonPrimitive.int } })
    }

    @Test fun turnsButtonsIntoOrders() {
        val computer = ComputerQueue()
        computer.heardQueue(heard(listOf("a", "b", "a"), 1))
        computer.heardState(buildJsonObject { put("status", "playing"); put("repeat", "one"); put("shuffle", true) })
        assertEquals(2, computer.control(Control("repeat", repeat = "all"))?.size)
        assertEquals(0, computer.control(Control("shuffle", shuffle = true))?.size)
        assertEquals("""[{"do":{"cmd":"jump","index":2}}]""", computer.control(Control("jump", id = song("a").id)).toString())
        assertNull(computer.control(Control("jump", id = song("z").id)))
    }
}
