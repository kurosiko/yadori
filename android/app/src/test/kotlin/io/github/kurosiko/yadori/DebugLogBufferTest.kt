package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.DebugLogBuffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DebugLogBufferTest {
    @Test
    fun enforcesRingCapacityAndClears() {
        var now = 1000L
        val buffer = DebugLogBuffer(maxEntries = 3, clock = { now++ })

        buffer.append("core", "I", "one")
        buffer.append("core", "I", "two")
        buffer.append("core", "I", "three")
        buffer.append("core", "I", "four")

        val entries = buffer.entries.value
        assertEquals(3, entries.size)
        assertEquals(listOf("two", "three", "four"), entries.map { it.message })
        assertEquals(listOf(2L, 3L, 4L), entries.map { it.id })

        buffer.clear()
        assertTrue(buffer.entries.value.isEmpty())
    }

    @Test
    fun defaultCapacityHoldsTwoThousandEntries() {
        val buffer = DebugLogBuffer()
        for (i in 1..2050) {
            buffer.append("t", "D", "msg-$i")
        }
        assertEquals(DebugLogBuffer.MAX_ENTRIES, buffer.entries.value.size)
        assertEquals("msg-51", buffer.entries.value.first().message)
        assertEquals("msg-2050", buffer.entries.value.last().message)
    }
}
