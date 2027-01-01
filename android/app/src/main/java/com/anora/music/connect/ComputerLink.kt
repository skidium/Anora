package com.anora.music.connect

import java.io.DataInputStream
import java.io.IOException
import java.math.BigInteger
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlin.concurrent.thread

/** A computer running Anora that answered on this network. */
data class FoundComputer(val id: String, val name: String, val address: String)

/** The computer has forgotten this phone. */
class NotPairedException : IOException("not paired")

/** Someone at the computer clicked no, or nobody clicked. */
class DeclinedException : IOException("not allowed")

/** The computer's Anora is from before pairing by a click. */
class OldComputerException : IOException("too old")

@Serializable
private data class Hello(
    val id: String,
    val name: String,
    val salt: String,
    val pair: Boolean = false,
    val half: String? = null,
    val unknown: Boolean = false,
    val files: Boolean = false,
)

/**
 * One connection to Anora on a computer: the phone's half of `crates/remote`,
 * which the iPhone app uses too. The computer listens on [PORT]; everything
 * after the two hellos is sealed. Calls block.
 */
internal class ComputerLink private constructor(
    private val socket: Socket,
    val id: String,
    val name: String,
    private val sealing: Seal,
    private val opening: Seal,
) {
    private val input = DataInputStream(socket.getInputStream().buffered())

    @Synchronized
    fun send(message: JsonObject) = try {
        writeFrame(socket, sealing.run(message.toString().toByteArray()))
    } catch (e: IOException) {
        // Half a message leaves the rest unreadable.
        close()
        throw e
    }

    fun receive(): JsonObject =
        ConnectProtocol.json.parseToJsonElement(opening.run(readFrame(input, MAX_MESSAGE)).decodeToString()).jsonObject

    fun close() {
        runCatching { socket.close() }
    }

    companion object {
        const val PORT = 47326

        /** Both sides send something every two seconds, so this long without a word means gone. */
        private const val SILENCE_MS = 8_000
        private const val PATIENCE_MS = 120_000
        private const val HELLO_LIMIT = 4096
        private const val MAX_MESSAGE = 32 shl 20

        /** Connects as a phone the computer knows; [files] is a second line, only for [SharedFiles]. */
        fun open(address: String, port: Int, me: String, name: String, key: ByteArray, computer: String, files: Boolean = false): ComputerLink =
            connect(address, port, me, name, files = files) { host ->
                if (host.unknown) throw NotPairedException()
                if (files && !host.files) throw OldComputerException()
                // Another computer has this address now.
                if (host.id != computer) throw IOException("another computer")
                key
            }.also { link ->
                try {
                    link.receive()
                } catch (e: Exception) {
                    link.close()
                    throw e
                }
            }

        /** Asks to be allowed, waits for the click there, and returns the key to keep (hex). */
        fun pair(address: String, port: Int, me: String, name: String): Triple<String, String, String> {
            val own = ByteArray(32).also(random::nextBytes)
            val shown = X25519.publicKey(own).hex()
            val link = connect(address, port, me, name, shown) { host ->
                val theirs = host.half ?: throw OldComputerException()
                agree(X25519.shared(own, theirs.unhex()), theirs, shown)
            }
            try {
                link.socket.soTimeout = PATIENCE_MS + SILENCE_MS
                val key = (link.receive()["key"] as? JsonPrimitive)?.contentOrNull ?: throw DeclinedException()
                return Triple(link.id, link.name, key)
            } finally {
                link.close()
            }
        }

        private fun connect(
            address: String,
            port: Int,
            me: String,
            name: String,
            half: String? = null,
            files: Boolean = false,
            keyFor: (Hello) -> ByteArray,
        ): ComputerLink {
            val socket = Socket()
            try {
                socket.connect(InetSocketAddress(address, port), 2_000)
                socket.tcpNoDelay = true
                socket.soTimeout = SILENCE_MS
                val salt = randomHex(16)
                val hello = Hello(me, name.take(60), salt, pair = half != null, half = half, files = files)
                writeFrame(socket, ConnectProtocol.json.encodeToString(hello).toByteArray())
                val host = ConnectProtocol.json.decodeFromString<Hello>(
                    readFrame(DataInputStream(socket.getInputStream()), HELLO_LIMIT).decodeToString(),
                )
                val key = keyFor(host)
                val salts = "$salt ${host.salt}"
                val link = ComputerLink(
                    socket, host.id, host.name,
                    Seal(hmac(key, "anora phone $salts"), Cipher.ENCRYPT_MODE),
                    Seal(hmac(key, "anora host $salts"), Cipher.DECRYPT_MODE),
                )
                link.send(buildJsonObject { put("hi", true) })
                return link
            } catch (e: Exception) {
                runCatching { socket.close() }
                throw e
            }
        }

        /**
         * Knocks on every door of the networks this phone shares with others.
         * shortcut: reaches 254 addresses of each, look at the real netmask if larger home networks turn up.
         */
        fun find(waitMs: Long): List<FoundComputer> {
            val found = LinkedHashMap<String, FoundComputer>()
            runCatching {
                DatagramSocket().use { socket ->
                    val knock = "anora?".toByteArray()
                    fun knockEverywhere() = homeAddresses().forEach { own ->
                        val door = own.address
                        for (last in 1..254) {
                            if (last.toByte() == own.address[3]) continue
                            if (socket.isClosed) return
                            door[3] = last.toByte()
                            runCatching { socket.send(DatagramPacket(knock, knock.size, InetAddress.getByAddress(door), PORT)) }
                        }
                    }
                    // Knocks on addresses nobody has wait in the send queue and can fill it for
                    // seconds, so they go from their own thread while this one listens.
                    runCatching { socket.sendBufferSize = 1 shl 20 }
                    thread(name = "anora-knock") {
                        knockEverywhere()
                        // The first round can get lost while a sleeping Wi-Fi wakes up.
                        Thread.sleep(waitMs / 2)
                        knockEverywhere()
                    }
                    val until = System.nanoTime() + waitMs * 1_000_000
                    val packet = DatagramPacket(ByteArray(1024), 1024)
                    while (true) {
                        val left = ((until - System.nanoTime()) / 1_000_000).toInt()
                        if (left <= 0) break
                        socket.soTimeout = left
                        try {
                            packet.length = 1024
                            socket.receive(packet)
                        } catch (_: SocketTimeoutException) {
                            continue
                        } catch (_: IOException) {
                            // A closed door can answer with an error; the others still count.
                            continue
                        }
                        runCatching {
                            val answer = ConnectProtocol.json.parseToJsonElement(String(packet.data, 0, packet.length))
                                .jsonObject.getValue("anora").jsonObject
                            val id = (answer.getValue("id") as JsonPrimitive).content
                            val name = (answer.getValue("name") as JsonPrimitive).content.filterNot(Char::isISOControl).take(60)
                            found.putIfAbsent(id, FoundComputer(id, name, packet.address.hostAddress.orEmpty()))
                        }
                    }
                }
            }
            return found.values.toList()
        }

        /** This phone's addresses on Wi-Fi, a hotspot, a cable or USB: never the mobile network, whose neighbours are strangers. */
        fun homeAddresses(): List<Inet4Address> = runCatching {
            NetworkInterface.getNetworkInterfaces().toList()
                .filter { it.isUp && !it.isLoopback && HOME.containsMatchIn(it.name) }
                .flatMap { it.inetAddresses.toList() }
                .filterIsInstance<Inet4Address>()
                .filter { it.isSiteLocalAddress || it.isLinkLocalAddress }
        }.getOrDefault(emptyList())

        private val HOME = Regex("^(wlan|swlan|ap|softap|eth|rndis|usb|ncm|bt-pan|p2p)")
        private val random = SecureRandom()

        fun randomHex(bytes: Int): String = ByteArray(bytes).also(random::nextBytes).hex()

        private fun writeFrame(socket: Socket, bytes: ByteArray) {
            socket.getOutputStream().write(ByteBuffer.allocate(4 + bytes.size).putInt(bytes.size).put(bytes).array())
        }

        private fun readFrame(input: DataInputStream, limit: Int): ByteArray {
            val size = input.readInt()
            if (size !in 0..limit) throw IOException("too long")
            return ByteArray(size).also(input::readFully)
        }
    }
}

/**
 * The key two devices agree on from what they show each other.
 * shortcut: someone who takes over the connection while two devices pair isn't
 * noticed; show both the same short number if more than music depends on it.
 */
internal fun agree(shared: ByteArray, host: String, phone: String): ByteArray = hmac(shared, "anora pair $host $phone")

private fun hmac(key: ByteArray, text: String): ByteArray =
    Mac.getInstance("HmacSHA256").run {
        init(SecretKeySpec(key, "HmacSHA256"))
        doFinal(text.toByteArray())
    }

/** One direction of one connection. */
internal class Seal(key: ByteArray, private val mode: Int) {
    private val key = SecretKeySpec(key, "AES")
    private var count = 0L

    fun run(bytes: ByteArray): ByteArray {
        val nonce = ByteBuffer.allocate(12).putInt(0).putLong(count++).array()
        return Cipher.getInstance("AES/GCM/NoPadding").run {
            init(mode, key, GCMParameterSpec(128, nonce))
            doFinal(bytes)
        }
    }
}

/**
 * RFC 7748, because Android has it built in only from version 13.
 * shortcut: its time depends on the key, fine for keys used once; use the
 * system's when the app no longer runs on older phones.
 */
internal object X25519 {
    private val P = BigInteger.ONE.shiftLeft(255) - BigInteger.valueOf(19)
    private val A24 = BigInteger.valueOf(121665)
    private val BASE = ByteArray(32).also { it[0] = 9 }

    fun publicKey(own: ByteArray): ByteArray = multiply(own, BASE)

    fun shared(own: ByteArray, theirs: ByteArray): ByteArray {
        if (theirs.size != 32) throw IOException("a damaged key")
        return multiply(own, theirs).also { if (it.all { b -> b == 0.toByte() }) throw IOException("no key in common") }
    }

    private fun multiply(scalar: ByteArray, point: ByteArray): ByteArray {
        val s = scalar.clone()
        s[0] = (s[0].toInt() and 248).toByte()
        s[31] = (s[31].toInt() and 127 or 64).toByte()
        val k = BigInteger(1, s.reversedArray())
        val x1 = BigInteger(1, point.clone().also { it[31] = (it[31].toInt() and 127).toByte() }.reversedArray()).mod(P)
        var x2 = BigInteger.ONE
        var z2 = BigInteger.ZERO
        var x3 = x1
        var z3 = BigInteger.ONE
        for (t in 254 downTo 0) {
            val bit = k.testBit(t)
            if (bit) { val x = x2; x2 = x3; x3 = x; val z = z2; z2 = z3; z3 = z }
            val a = x2 + z2
            val b = x2 - z2
            val aa = (a * a).mod(P)
            val bb = (b * b).mod(P)
            val e = aa - bb
            val da = ((x3 - z3) * a).mod(P)
            val cb = ((x3 + z3) * b).mod(P)
            x3 = (da + cb).let { it * it }.mod(P)
            z3 = (x1 * (da - cb).let { it * it }.mod(P)).mod(P)
            x2 = (aa * bb).mod(P)
            z2 = (e * (aa + A24 * e)).mod(P)
            if (bit) { val x = x2; x2 = x3; x3 = x; val z = z2; z2 = z3; z3 = z }
        }
        val out = (x2 * z2.modPow(P - BigInteger.valueOf(2), P)).mod(P).toByteArray().reversedArray()
        return out.copyOf(32)
    }
}

internal fun ByteArray.hex(): String = joinToString("") { "%02x".format(it) }

internal fun String.unhex(): ByteArray =
    if (length % 2 != 0) throw IOException("a damaged key")
    else runCatching { chunked(2).map { it.toInt(16).toByte() }.toByteArray() }.getOrElse { throw IOException("a damaged key") }
