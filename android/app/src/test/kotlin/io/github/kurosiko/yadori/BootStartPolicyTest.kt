package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.BootStartPolicy
import io.github.kurosiko.yadori.core.BootStartStrategy
import org.junit.Assert.assertEquals
import org.junit.Test

class BootStartPolicyTest {
    @Test
    fun skipsWhenRelayUrlIsBlank() {
        assertEquals(
            BootStartStrategy.SKIP,
            BootStartPolicy.resolve(
                relayUrlBlank = true,
                autoConnectOnBoot = true,
                permanentMode = true,
                chargingOnly = false,
                isCharging = true,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 37,
            ),
        )
    }

    @Test
    fun skipsWhenAutoConnectAndPermanentModeAreDisabled() {
        assertEquals(
            BootStartStrategy.SKIP,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = false,
                chargingOnly = false,
                isCharging = true,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 37,
            ),
        )
    }

    @Test
    fun honorsPermanentModeWhenAutoConnectIsDisabled() {
        assertEquals(
            BootStartStrategy.SKIP,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = true,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_SPECIAL_USE,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = true,
                isCharging = true,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_DATA_SYNC,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 33,
            ),
        )
        assertEquals(
            BootStartStrategy.JOB_FALLBACK,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.SKIP,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = true,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_DATA_SYNC,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = false,
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 34,
            ),
        )
    }

    @Test
    fun selectsFlavorAndSdkStrategyWhenAutoConnectIsEnabled() {
        assertEquals(
            BootStartStrategy.FGS_SPECIAL_USE,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_SPECIAL_USE,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 37,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_SPECIAL_USE,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 34,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_DATA_SYNC,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = true,
                timedOutToday = false,
                sdkInt = 33,
            ),
        )
        assertEquals(
            BootStartStrategy.JOB_FALLBACK,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
        assertEquals(
            BootStartStrategy.JOB_FALLBACK,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 37,
            ),
        )
        assertEquals(
            BootStartStrategy.FGS_DATA_SYNC,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = false,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 34,
            ),
        )
        assertEquals(
            BootStartStrategy.JOB_FALLBACK,
            BootStartPolicy.resolve(
                relayUrlBlank = false,
                autoConnectOnBoot = true,
                permanentMode = true,
                chargingOnly = false,
                isCharging = false,
                isGithubFlavor = false,
                timedOutToday = false,
                sdkInt = 35,
            ),
        )
    }
}
