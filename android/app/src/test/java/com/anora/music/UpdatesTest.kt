package com.anora.music

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdatesTest {
    @Test
    fun laterVersions() {
        assertTrue(isNewer("v1.10.0", "1.9.1"))
        assertTrue(isNewer("1.10.1", "1.10"))
        assertFalse(isNewer("1.10.1", "1.10.1"))
        assertFalse(isNewer("1.9.9", "1.10.0"))
        assertFalse(isNewer("nightly", "1.10.0"))
    }

    @Test
    fun onlyTheReleasedFileIsKept() {
        val file = File.createTempFile("update", null)
        val abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        saveChecked("abc".byteInputStream(), file, abc)
        assertEquals("abc", file.readText())
        assertThrows(IllegalStateException::class.java) { saveChecked("abd".byteInputStream(), file, abc) }
        assertFalse(file.exists())
    }
}
