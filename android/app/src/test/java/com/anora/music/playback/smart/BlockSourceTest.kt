package com.anora.music.playback.smart

import android.media.MediaDataSource
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BlockSourceTest {
    private val song = ByteArray(BlockSource.BLOCK * 40 + 123) { (it * 31 / 7).toByte() }
    private var reads = 0

    /** Hands out at most 5,000 bytes a time, as a cached song may. */
    private val source = BlockSource(object : MediaDataSource() {
        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            reads++
            if (position >= song.size) return -1
            val count = minOf(size, 5_000, song.size - position.toInt())
            song.copyInto(buffer, offset, position.toInt(), position.toInt() + count)
            return count
        }
        override fun getSize() = song.size.toLong()
        override fun close() = Unit
    })

    @Test
    fun givesTheSameBytesAcrossBlocksAndStopsAtTheEnd() {
        val got = ByteArray(song.size + 10)
        var at = 0
        while (true) {
            val count = source.readAt(at.toLong(), got, at, minOf(3_000, got.size - at))
            if (count < 0) break
            at += count
        }
        assertEquals(song.size, at)
        assertArrayEquals(song, got.copyOf(at))
        assertEquals(-1, source.readAt(song.size + 500_000L, got, 0, 10))
    }

    @Test
    fun jumpingAroundReadsABlockOnce() {
        val byte = ByteArray(1)
        repeat(500) { source.readAt((it * 7_919L) % (BlockSource.BLOCK * 4), byte, 0, 1) }
        assertTrue("$reads reads", reads <= 4 * 14)
    }
}
