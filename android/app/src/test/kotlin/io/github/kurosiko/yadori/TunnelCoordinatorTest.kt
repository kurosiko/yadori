package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.DebugLogBuffer
import io.github.kurosiko.yadori.core.TunnelCoordinator
import io.github.kurosiko.yadori.data.YadoriCoreClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiAuditEntry
import uniffi.yadori_ffi.FfiAuditQuery
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiCoreStatus
import uniffi.yadori_ffi.FfiGrantInfo
import uniffi.yadori_ffi.FfiInstallPreview
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiPluginDetail
import uniffi.yadori_ffi.FfiPluginInfo
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiProfileInfo
import uniffi.yadori_ffi.FfiToolPolicyInfo

private class RecordingTunnelCoreClient : YadoriCoreClient {
    var relayUrl: String? = null
    var tunnelState = "disconnected"
    var connectCalls = mutableListOf<Pair<String, FfiConnectReason>>()
    var disconnectCalls = 0
    var disconnectDelayMs = 0L
    var onPushCalls = mutableListOf<Map<String, String>>()
    var failOnPush = false
    var failConnectTimes = 0
    var connectError: Throwable? = null
    var syncedTokens = mutableListOf<String>()

    override suspend fun start() {}
    override suspend fun stop() {}
    override fun status() = FfiCoreStatus(true, "cranelift", tunnelState, "dev_1", relayUrl, 0u, 0u, 0u)
    override suspend fun onPush(data: Map<String, String>) {
        onPushCalls.add(data)
        if (failOnPush) throw IllegalStateException("unregistered")
        tunnelState = "connected"
    }
    override suspend fun connectTunnel(relayUrl: String, reason: FfiConnectReason): String {
        connectCalls.add(relayUrl to reason)
        connectError?.let { throw it }
        if (failConnectTimes > 0) {
            failConnectTimes -= 1
            throw IllegalStateException("network unavailable")
        }
        this.relayUrl = relayUrl
        this.tunnelState = "connected"
        return "dev_1"
    }
    override suspend fun disconnectTunnel() {
        if (disconnectDelayMs > 0L) delay(disconnectDelayMs)
        disconnectCalls += 1
        tunnelState = "disconnected"
    }
    override fun triggerReconnect() {}
    override suspend fun updateFcmToken(fcmToken: String) {
        syncedTokens.add(fcmToken)
    }
    override fun setFrameRecorder(path: String, recordBodies: Boolean) {}
    override suspend fun inspectPackage(bytes: ByteArray): FfiInstallPreview = error("unused")
    override suspend fun installPackage(previewId: String, decisions: FfiPermissionDecisions): FfiPluginInfo = error("unused")
    override suspend fun installPackageDirect(bytes: ByteArray, decisions: FfiPermissionDecisions): FfiPluginInfo = error("unused")
    override suspend fun uninstallPlugin(id: String) {}
    override fun listPlugins(): List<FfiPluginInfo> = emptyList()
    override fun getPluginDetail(id: String): FfiPluginDetail = error("unused")
    override suspend fun setPluginEnabled(id: String, enabled: Boolean) {}
    override fun setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) {}
    override fun deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) {}
    override fun listToolPolicies(): List<FfiToolPolicyInfo> = emptyList()
    override fun setPluginConfig(id: String, configJson: String) {}
    override fun setPluginSecret(id: String, key: String, value: String) {}
    override fun listProfiles(): List<FfiProfileInfo> = emptyList()
    override fun upsertProfile(id: String, slug: String, name: String): FfiProfileInfo = error("unused")
    override fun setProfilePlugins(profileId: String, pluginIds: List<String>) {}
    override fun deleteProfile(id: String) {}
    override fun endpointUrl(profileSlug: String): String = error("unused")
    override fun listGrants(): List<FfiGrantInfo> = emptyList()
    override suspend fun revokeGrant(id: String) {}
    override fun resolveApproval(id: String, decision: FfiApprovalDecision) {}
    override fun resolveConsent(id: String, approved: Boolean) {}
    override fun queryAudit(query: FfiAuditQuery): List<FfiAuditEntry> = emptyList()
    override fun exportAuditJsonl(query: FfiAuditQuery): String = ""
}

class TunnelCoordinatorTest {
    @Test
    fun connectsAndSyncsFcmTokenWithoutLoggingToken() = runTest {
        val fake = RecordingTunnelCoreClient()
        val log = DebugLogBuffer()
        val coordinator = TunnelCoordinator(clientProvider = { fake }, debugLog = log)

        assertFalse(coordinator.connectIfNeeded("   ", FfiConnectReason.USER, "secret-token"))
        assertTrue(coordinator.connectIfNeeded("https://relay.a.example", FfiConnectReason.USER, "secret-token-1"))
        assertEquals(listOf("https://relay.a.example" to FfiConnectReason.USER), fake.connectCalls)
        assertEquals(listOf("secret-token-1"), fake.syncedTokens)
        assertTrue(log.entries.value.none { it.message.contains("secret-token") })
    }

    @Test
    fun skipsTeardownWhenAlreadyConnectedToSameRelay() = runTest {
        val fake = RecordingTunnelCoreClient()
        val coordinator = TunnelCoordinator(clientProvider = { fake })

        coordinator.connectIfNeeded("https://relay.a.example", FfiConnectReason.USER, null)
        coordinator.connectIfNeeded("https://relay.a.example", FfiConnectReason.USER, "tok-refresh")

        assertEquals(1, fake.connectCalls.size)
        assertEquals(listOf("tok-refresh"), fake.syncedTokens)
    }

    @Test
    fun reconnectsWhenRelayUrlChanges() = runTest {
        val fake = RecordingTunnelCoreClient()
        val coordinator = TunnelCoordinator(clientProvider = { fake })

        coordinator.connectIfNeeded("https://relay.a.example", FfiConnectReason.USER, null)
        coordinator.connectIfNeeded("https://relay.b.example", FfiConnectReason.USER, "tok-2")

        assertEquals(
            listOf(
                "https://relay.a.example" to FfiConnectReason.USER,
                "https://relay.b.example" to FfiConnectReason.USER,
            ),
            fake.connectCalls,
        )
        assertEquals(listOf("tok-2"), fake.syncedTokens)
    }

    @Test
    fun handleWakeFallsBackToConnectOnPushFailureAndSyncsToken() = runTest {
        val fake = RecordingTunnelCoreClient().apply { failOnPush = true }
        val coordinator = TunnelCoordinator(clientProvider = { fake })

        val ok = coordinator.handleWake(
            data = mapOf("t" to "wake", "rid" to "r1"),
            fallbackRelayUrl = "https://relay.a.example",
            fcmToken = "tok-wake",
        )

        assertTrue(ok)
        assertEquals(1, fake.onPushCalls.size)
        assertEquals(listOf("https://relay.a.example" to FfiConnectReason.PUSH_WAKE), fake.connectCalls)
        assertEquals(listOf("tok-wake"), fake.syncedTokens)
    }

    @Test
    fun disconnectAsyncSurvivesServiceScopeCancellation() = runTest {
        val fake = RecordingTunnelCoreClient().apply {
            tunnelState = "connected"
            disconnectDelayMs = 50L
        }
        val coordinator = TunnelCoordinator(clientProvider = { fake })
        val serviceScope = CoroutineScope(coroutineContext + SupervisorJob())
        val appScope = CoroutineScope(coroutineContext + SupervisorJob())

        coordinator.disconnectAsync(appScope)
        // Simulate TunnelService.onDestroy cancelling serviceScope immediately.
        serviceScope.cancel()
        delay(150L)

        assertEquals(1, fake.disconnectCalls)
        assertEquals("disconnected", fake.tunnelState)
        appScope.cancel()
    }

    @Test
    fun connectWithRetrySucceedsOnFirstAttempt() = runTest {
        val fake = RecordingTunnelCoreClient()
        val coordinator = TunnelCoordinator(clientProvider = { fake })
        val delays = mutableListOf<Long>()

        val ok = coordinator.connectWithRetry(
            relayUrl = "https://relay.a.example",
            reason = FfiConnectReason.STARTUP,
            fcmToken = "tok-boot-1",
            retryDelaysMs = listOf(100L, 200L),
            waitBeforeRetry = { delays.add(it) },
        )

        assertTrue(ok)
        assertEquals(listOf("https://relay.a.example" to FfiConnectReason.STARTUP), fake.connectCalls)
        assertEquals(listOf("tok-boot-1"), fake.syncedTokens)
        assertTrue(delays.isEmpty())
    }

    @Test
    fun connectWithRetryRetriesTransientFailures() = runTest {
        val fake = RecordingTunnelCoreClient().apply { failConnectTimes = 2 }
        val log = DebugLogBuffer()
        val coordinator = TunnelCoordinator(clientProvider = { fake }, debugLog = log)
        val delays = mutableListOf<Long>()

        val ok = coordinator.connectWithRetry(
            relayUrl = "https://relay.a.example",
            reason = FfiConnectReason.STARTUP,
            fcmToken = "secret-boot-token",
            retryDelaysMs = listOf(10L, 20L, 30L),
            waitBeforeRetry = { delays.add(it) },
        )

        assertTrue(ok)
        assertEquals(3, fake.connectCalls.size)
        assertTrue(fake.connectCalls.all { it == ("https://relay.a.example" to FfiConnectReason.STARTUP) })
        assertEquals(listOf(10L, 20L), delays)
        assertEquals(listOf("secret-boot-token"), fake.syncedTokens)
        assertTrue(log.entries.value.none { it.message.contains("secret-boot-token") })
    }

    @Test
    fun connectWithRetryWakesEarlyOnNetworkAvailable() = runTest {
        val fake = RecordingTunnelCoreClient().apply { failConnectTimes = 1 }
        val coordinator = TunnelCoordinator(clientProvider = { fake })

        val deferred = async {
            coordinator.connectWithRetry(
                relayUrl = "https://relay.a.example",
                reason = FfiConnectReason.STARTUP,
                fcmToken = null,
                retryDelaysMs = listOf(30_000L),
            )
        }
        delay(50L)
        assertEquals(1, fake.connectCalls.size)
        coordinator.onNetworkAvailable()
        assertTrue(deferred.await())
        assertEquals(2, fake.connectCalls.size)
    }

    @Test
    fun connectWithRetryReturnsFalseForBlankUrlWithoutRetrying() = runTest {
        val fake = RecordingTunnelCoreClient()
        val coordinator = TunnelCoordinator(clientProvider = { fake })
        val delays = mutableListOf<Long>()

        val ok = coordinator.connectWithRetry(
            relayUrl = "   ",
            reason = FfiConnectReason.STARTUP,
            fcmToken = "tok",
            retryDelaysMs = listOf(10L, 20L),
            waitBeforeRetry = { delays.add(it) },
        )

        assertFalse(ok)
        assertTrue(fake.connectCalls.isEmpty())
        assertTrue(delays.isEmpty())
    }

    @Test
    fun connectWithRetryReturnsFalseWhenExhaustedWithoutLoggingToken() = runTest {
        val fake = RecordingTunnelCoreClient().apply { failConnectTimes = 10 }
        val log = DebugLogBuffer()
        val coordinator = TunnelCoordinator(clientProvider = { fake }, debugLog = log)
        val delays = mutableListOf<Long>()

        val ok = coordinator.connectWithRetry(
            relayUrl = "https://relay.a.example",
            reason = FfiConnectReason.STARTUP,
            fcmToken = "super-secret-fcm",
            retryDelaysMs = listOf(5L, 10L),
            waitBeforeRetry = { delays.add(it) },
        )

        assertFalse(ok)
        assertEquals(3, fake.connectCalls.size)
        assertEquals(listOf(5L, 10L), delays)
        assertTrue(fake.syncedTokens.isEmpty())
        assertTrue(log.entries.value.none { it.message.contains("super-secret-fcm") })
    }

    @Test(expected = CancellationException::class)
    fun connectWithRetryPropagatesCancellationException() = runTest {
        val fake = RecordingTunnelCoreClient().apply {
            connectError = CancellationException("cancelled")
        }
        val coordinator = TunnelCoordinator(clientProvider = { fake })

        coordinator.connectWithRetry(
            relayUrl = "https://relay.a.example",
            reason = FfiConnectReason.STARTUP,
            fcmToken = null,
            retryDelaysMs = listOf(10L),
        )
    }
}
