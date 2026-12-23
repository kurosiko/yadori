package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.FgsQuotaTracker
import io.github.kurosiko.yadori.core.InMemoryQuotaStore
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.data.YadoriCoreClient
import io.github.kurosiko.yadori.security.KeystoreCrypto
import io.github.kurosiko.yadori.ui.YadoriViewModel
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiAuditEntry
import uniffi.yadori_ffi.FfiAuditQuery
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreStatus
import uniffi.yadori_ffi.FfiGrantInfo
import uniffi.yadori_ffi.FfiInstallPreview
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiPluginDetail
import uniffi.yadori_ffi.FfiPluginInfo
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiProfileInfo
import uniffi.yadori_ffi.FfiToolPolicyInfo

private class FakeCoreClient : YadoriCoreClient {
    var running = true
    var relayUrl: String? = null
    var tunnelState = "disconnected"
    val profiles = mutableListOf(FfiProfileInfo("default", "default", "Default", listOf("hello")))
    val grants = mutableListOf(
        FfiGrantInfo("g1", "client-a", "Client A", "default", listOf("tools:read"), 1L, 999L, null),
    )
    val resolvedConsents = mutableListOf<Pair<String, Boolean>>()

    override suspend fun start() { running = true }
    override suspend fun stop() { running = false }
    override fun status() = FfiCoreStatus(running, "cranelift", tunnelState, "dev_1", relayUrl, 1u, 1u, 1u)
    override suspend fun onPush(data: Map<String, String>) {}
    override suspend fun connectTunnel(relayUrl: String, reason: FfiConnectReason): String {
        this.relayUrl = relayUrl
        this.tunnelState = "connected"
        return "dev_1"
    }
    override suspend fun disconnectTunnel() { tunnelState = "disconnected" }
    override fun triggerReconnect() {}
    override suspend fun updateFcmToken(fcmToken: String) {}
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
    override fun listProfiles(): List<FfiProfileInfo> = profiles.toList()
    override fun upsertProfile(id: String, slug: String, name: String): FfiProfileInfo {
        val p = FfiProfileInfo(id, slug, name, emptyList())
        profiles.removeAll { it.id == id }
        profiles.add(p)
        return p
    }
    override fun setProfilePlugins(profileId: String, pluginIds: List<String>) {}
    override fun deleteProfile(id: String) { profiles.removeAll { it.id == id } }
    override fun endpointUrl(profileSlug: String): String {
        val base = relayUrl ?: error("not registered")
        return "$base/d/dev_1/p/$profileSlug/mcp"
    }
    override fun listGrants(): List<FfiGrantInfo> = grants.toList()
    override suspend fun revokeGrant(id: String) {
        val idx = grants.indexOfFirst { it.id == id }
        if (idx >= 0) {
            val g = grants[idx]
            grants[idx] = g.copy(revokedAt = 500L)
        }
    }
    override fun resolveApproval(id: String, decision: FfiApprovalDecision) {}
    override fun resolveConsent(id: String, approved: Boolean) { resolvedConsents.add(id to approved) }
    override fun queryAudit(query: FfiAuditQuery): List<FfiAuditEntry> = emptyList()
    override fun exportAuditJsonl(query: FfiAuditQuery): String = ""
}

class YadoriViewModelTest {
    @Test
    fun managesProfilesConnectionsGrantsAndConsents() = runTest {
        val fakeClient = FakeCoreClient()
        val bridge = PlatformBridge(
            object : KeystoreCrypto {
                override fun devicePublicKeySec1() = ByteArray(65)
                override fun sign(data: ByteArray) = data
                override fun seal(plaintext: ByteArray) = plaintext
                override fun open(sealed: ByteArray) = sealed
            },
            object : NotificationSink {
                override fun showPluginNotification(notification: FfiNotification) {}
                override fun showApprovalNotification(req: FfiApprovalRequest) {}
                override fun showConsentNotification(req: FfiConsentRequest) {}
            },
        )
        val quota = FgsQuotaTracker(InMemoryQuotaStore())
        val vm = YadoriViewModel(fakeClient, bridge, quota)

        vm.refresh()
        assertEquals("disconnected", vm.state.value.status.tunnelState)

        vm.connect("https://relay.example.com")
        assertEquals("connected", vm.state.value.status.tunnelState)
        assertEquals(
            "https://relay.example.com/d/dev_1/p/default/mcp",
            vm.state.value.endpointUrls["default"],
        )

        vm.createProfile("Uni-1", "University")
        assertTrue(vm.state.value.profiles.any { it.slug == "uni-1" })

        val consent = FfiConsentRequest("cs9", "cid", "ChatGPT", "chatgpt.com", "uni-1", listOf("tools:read"), "77", 999L)
        bridge.requestConsent(consent)
        vm.resolveConsent("cs9", true)
        assertEquals(listOf("cs9" to true), fakeClient.resolvedConsents)
        assertTrue(vm.state.value.pendingConsents.isEmpty())

        vm.revokeGrant("g1")
        assertNotNull(vm.state.value.grants.first { it.id == "g1" }.revokedAt)
        assertTrue(vm.dumpStatusMessage().contains("connected"))
    }
}
