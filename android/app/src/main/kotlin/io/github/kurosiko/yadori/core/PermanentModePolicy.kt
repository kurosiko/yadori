package io.github.kurosiko.yadori.core

enum class EffectiveFgsMode {
    ON_DEMAND_DATA_SYNC,
    PERMANENT_SPECIAL_USE,
    PERMANENT_DATA_SYNC,
}

/**
 * Pure Kotlin decision helper for optional permanent mode (F-24, §7.11).
 * On-demand remains the default (N-02) so standby makes zero network connections.
 */
object PermanentModePolicy {
    private const val MILLIS_PER_DAY = 86_400_000L

    fun todayUtcEpoch(nowMillis: Long = System.currentTimeMillis()): Long =
        nowMillis / MILLIS_PER_DAY

    fun resolve(
        permanentMode: Boolean,
        chargingOnly: Boolean,
        isCharging: Boolean,
        isGithubFlavor: Boolean,
        timedOutToday: Boolean,
    ): EffectiveFgsMode {
        if (!permanentMode) return EffectiveFgsMode.ON_DEMAND_DATA_SYNC
        if (chargingOnly && !isCharging) return EffectiveFgsMode.ON_DEMAND_DATA_SYNC
        if (isGithubFlavor) return EffectiveFgsMode.PERMANENT_SPECIAL_USE
        if (timedOutToday) return EffectiveFgsMode.ON_DEMAND_DATA_SYNC
        return EffectiveFgsMode.PERMANENT_DATA_SYNC
    }
}
