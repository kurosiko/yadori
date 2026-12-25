package io.github.kurosiko.yadori.core

enum class BootStartStrategy {
    SKIP,
    FGS_SPECIAL_USE,
    FGS_DATA_SYNC,
    JOB_FALLBACK,
}

/**
 * Pure Kotlin policy for `BOOT_COMPLETED` startup and connection attempts (ADR-0011).
 * Uses explicit integer API level thresholds so JVM unit tests remain deterministic
 * even when Android SDK stub constants default to 0.
 */
object BootStartPolicy {
    private const val API_SPECIAL_USE = 34
    private const val API_BOOT_DATA_SYNC_RESTRICTED = 35

    fun shouldAutoConnectOnBoot(
        relayUrlBlank: Boolean,
        autoConnectOnBoot: Boolean,
        permanentMode: Boolean,
        chargingOnly: Boolean,
        isCharging: Boolean,
        isGithubFlavor: Boolean,
        timedOutToday: Boolean,
    ): Boolean {
        if (relayUrlBlank) return false
        val effective = PermanentModePolicy.resolve(
            permanentMode = permanentMode,
            chargingOnly = chargingOnly,
            isCharging = isCharging,
            isGithubFlavor = isGithubFlavor,
            timedOutToday = timedOutToday,
        )
        return autoConnectOnBoot || effective != EffectiveFgsMode.ON_DEMAND_DATA_SYNC
    }

    fun resolve(
        relayUrlBlank: Boolean,
        autoConnectOnBoot: Boolean,
        permanentMode: Boolean,
        chargingOnly: Boolean,
        isCharging: Boolean,
        isGithubFlavor: Boolean,
        timedOutToday: Boolean,
        sdkInt: Int,
    ): BootStartStrategy {
        if (
            !shouldAutoConnectOnBoot(
                relayUrlBlank = relayUrlBlank,
                autoConnectOnBoot = autoConnectOnBoot,
                permanentMode = permanentMode,
                chargingOnly = chargingOnly,
                isCharging = isCharging,
                isGithubFlavor = isGithubFlavor,
                timedOutToday = timedOutToday,
            )
        ) {
            return BootStartStrategy.SKIP
        }
        return if (isGithubFlavor) {
            if (sdkInt >= API_SPECIAL_USE) {
                BootStartStrategy.FGS_SPECIAL_USE
            } else {
                BootStartStrategy.FGS_DATA_SYNC
            }
        } else {
            if (sdkInt >= API_BOOT_DATA_SYNC_RESTRICTED) {
                BootStartStrategy.JOB_FALLBACK
            } else {
                BootStartStrategy.FGS_DATA_SYNC
            }
        }
    }
}
