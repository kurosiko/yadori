package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.EffectiveFgsMode
import io.github.kurosiko.yadori.core.PermanentModePolicy
import org.junit.Assert.assertEquals
import org.junit.Test

class PermanentModePolicyTest {
    @Test
    fun defaultsToOnDemandWhenDisabled() {
        assertEquals(
            EffectiveFgsMode.ON_DEMAND_DATA_SYNC,
            PermanentModePolicy.resolve(
                permanentMode = false,
                chargingOnly = false,
                isCharging = true,
                isGithubFlavor = true,
                timedOutToday = false,
            ),
        )
    }

    @Test
    fun enforcesChargingOnlyGate() {
        assertEquals(
            EffectiveFgsMode.ON_DEMAND_DATA_SYNC,
            PermanentModePolicy.resolve(
                permanentMode = true,
                chargingOnly = true,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
            ),
        )
        assertEquals(
            EffectiveFgsMode.PERMANENT_SPECIAL_USE,
            PermanentModePolicy.resolve(
                permanentMode = true,
                chargingOnly = true,
                isCharging = true,
                isGithubFlavor = true,
                timedOutToday = false,
            ),
        )
    }

    @Test
    fun selectsSpecialUseOnGithubAndDataSyncWithFallbackOnPlay() {
        assertEquals(
            EffectiveFgsMode.PERMANENT_SPECIAL_USE,
            PermanentModePolicy.resolve(
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = true,
            ),
        )
        assertEquals(
            EffectiveFgsMode.PERMANENT_DATA_SYNC,
            PermanentModePolicy.resolve(
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
            ),
        )
        assertEquals(
            EffectiveFgsMode.ON_DEMAND_DATA_SYNC,
            PermanentModePolicy.resolve(
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = true,
            ),
        )
    }
}
