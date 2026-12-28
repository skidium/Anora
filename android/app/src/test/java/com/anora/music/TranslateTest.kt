package com.anora.music

import org.junit.Assert.assertEquals
import org.junit.Test

class TranslateTest {
    @Test
    fun linesStayInOrderAndWithinTheLimit() {
        assertEquals(listOf(listOf("aaa", "bbb"), listOf("ccc")), batches(listOf("aaa", "bbb", "ccc"), 8))
        assertEquals(listOf(listOf("far too long"), listOf("a", "")), batches(listOf("far too long", "a", ""), 5))
        assertEquals(emptyList<List<String>>(), batches(emptyList()))
    }

    @Test
    fun emptyLinesKeepTheirPlace() {
        assertEquals(listOf("one", "", "two", ""), besideTheirLines(listOf("uno", "", "dos", " "), listOf("one", "two")))
    }
}
