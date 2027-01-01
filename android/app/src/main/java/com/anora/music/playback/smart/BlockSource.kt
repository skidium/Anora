package com.anora.music.playback.smart

import android.media.MediaDataSource

/**
 * Reads [source] in big blocks and remembers them. To find a spot in a WebM song MediaExtractor
 * makes hundreds of tiny reads all over the file, and each jump reopens a cached song: ten seconds
 * for a few seconds of music, so Karaoke never caught up. Closing it leaves [source] open.
 */
class BlockSource(private val source: MediaDataSource) : MediaDataSource() {
    /** The most recently used [KEEP] blocks: 2 MB, however long the song. */
    private val blocks = object : LinkedHashMap<Long, ByteArray>(KEEP, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Long, ByteArray>) = size > KEEP
    }

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (size == 0) return 0
        if (position < 0) return -1
        val index = position / BLOCK
        val block = blocks[index] ?: load(index * BLOCK).also { blocks[index] = it }
        val from = (position - index * BLOCK).toInt()
        val count = minOf(size, block.size - from)
        if (count <= 0) return -1
        block.copyInto(buffer, offset, from, from + count)
        return count
    }

    private fun load(start: Long): ByteArray {
        val block = ByteArray(BLOCK)
        var filled = 0
        while (filled < BLOCK) {
            val count = source.readAt(start + filled, block, filled, BLOCK - filled)
            if (count <= 0) break
            filled += count
        }
        return if (filled == BLOCK) block else block.copyOf(filled)
    }

    override fun getSize(): Long = source.size

    override fun close() = Unit

    companion object {
        const val BLOCK = 64 * 1024
        const val KEEP = 32
    }
}
