package io.github.kurosiko.yadori.core

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

interface QuotaStore {
    var dayEpoch: Long
    var elapsedMs: Long
}

class InMemoryQuotaStore(
    override var dayEpoch: Long = -1L,
    override var elapsedMs: Long = 0L,
) : QuotaStore

/**
 * Tracks daily cumulative `dataSync` foreground service active time.
 * Emits a warning once cumulative duration exceeds 5 hours (§7.11).
 */
class FgsQuotaTracker(
    private val store: QuotaStore,
    private val nowEpochMs: () -> Long = { System.currentTimeMillis() },
) {
    private fun currentDayEpoch(): Long =
        Instant.ofEpochMilli(nowEpochMs()).atZone(ZoneOffset.UTC).toLocalDate().toEpochDay()

    private fun rollIfNeeded() {
        val today = currentDayEpoch()
        if (store.dayEpoch != today) {
            store.dayEpoch = today
            store.elapsedMs = 0L
        }
    }

    @Synchronized
    fun recordSession(durationMs: Long) {
        if (durationMs <= 0L) return
        rollIfNeeded()
        store.elapsedMs += durationMs
    }

    @Synchronized
    fun todayElapsedMs(): Long {
        rollIfNeeded()
        return store.elapsedMs
    }

    @Synchronized
    fun isWarningThresholdReached(): Boolean = todayElapsedMs() >= WARNING_THRESHOLD_MS

    @Synchronized
    fun fractionOfDailyLimit(): Float =
        (todayElapsedMs().toFloat() / DAILY_LIMIT_MS.toFloat()).coerceIn(0f, 1f)

    companion object {
        const val WARNING_THRESHOLD_MS: Long = 5L * 3600L * 1000L
        const val DAILY_LIMIT_MS: Long = 6L * 3600L * 1000L

        fun formatDuration(ms: Long): String {
            val totalMinutes = (ms / 60_000L).coerceAtLeast(0L)
            val hours = totalMinutes / 60L
            val minutes = totalMinutes % 60L
            return "${hours}h ${minutes.toString().padStart(2, '0')}m"
        }

        @Suppress("unused")
        fun epochDayFor(date: LocalDate): Long = date.toEpochDay()
    }
}
