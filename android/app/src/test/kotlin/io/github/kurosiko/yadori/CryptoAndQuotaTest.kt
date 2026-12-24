package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.FgsQuotaTracker
import io.github.kurosiko.yadori.core.InMemoryQuotaStore
import io.github.kurosiko.yadori.security.encodeEcPublicKeySec1
import io.github.kurosiko.yadori.ui.generateQrMatrix
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.math.BigInteger

class CryptoAndQuotaTest {
    @Test
    fun encodesSec1PointWithLeadingZeroPaddingAndSignByteTrimming() {
        val shortX = BigInteger.valueOf(0x1234L)
        val maxY = BigInteger(1, ByteArray(32) { 0xFF.toByte() })
        val sec1 = encodeEcPublicKeySec1(shortX, maxY)
        assertEquals(65, sec1.size)
        assertEquals(0x04.toByte(), sec1[0])
        assertEquals(0x00.toByte(), sec1[1])
        assertEquals(0x12.toByte(), sec1[31])
        assertEquals(0x34.toByte(), sec1[32])
        assertEquals(0xFF.toByte(), sec1[33])
        assertEquals(0xFF.toByte(), sec1[64])
    }

    @Test
    fun tracksDailyFgsQuotaWarnsAtFiveHoursAndResetsNextDay() {
        var nowMs = 1_798_000_000_000L
        val tracker = FgsQuotaTracker(InMemoryQuotaStore(), nowEpochMs = { nowMs })
        assertEquals(0L, tracker.todayElapsedMs())
        assertFalse(tracker.isWarningThresholdReached())

        tracker.recordSession(4L * 3600L * 1000L)
        assertFalse(tracker.isWarningThresholdReached())
        assertEquals("4h 00m", FgsQuotaTracker.formatDuration(tracker.todayElapsedMs()))

        tracker.recordSession(1L * 3600L * 1000L)
        assertTrue(tracker.isWarningThresholdReached())
        assertEquals("5h 00m", FgsQuotaTracker.formatDuration(tracker.todayElapsedMs()))

        // Advance one day -> counter resets
        nowMs += 86_400_000L
        assertEquals(0L, tracker.todayElapsedMs())
        assertFalse(tracker.isWarningThresholdReached())
    }

    @Test
    fun generatesSquareQrMatrixForEndpointUrl() {
        val matrix = generateQrMatrix("https://relay.example.com/d/dev_1/p/default/mcp", quietSize = 33)
        assertEquals(matrix.size, matrix[0].size)
        assertTrue(matrix.any { row -> row.any { it } })
    }
}
