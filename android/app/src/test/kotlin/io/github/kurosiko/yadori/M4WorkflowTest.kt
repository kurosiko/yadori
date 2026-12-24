package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.DebugLogBuffer
import io.github.kurosiko.yadori.core.FgsQuotaTracker
import io.github.kurosiko.yadori.core.InMemoryQuotaStore
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.data.YadoriCoreClient
import io.github.kurosiko.yadori.security.KeystoreCrypto
import io.github.kurosiko.yadori.ui.AuditFilterState
import io.github.kurosiko.yadori.ui.YadoriViewModel
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
import uniffi.yadori_ffi.FfiPluginSecretInfo
import uniffi.yadori_ffi.FfiPluginToolInfo
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiProfileInfo
import uniffi.yadori_ffi.FfiTofuStatus
import uniffi.yadori_ffi.FfiToolPolicyInfo
import uniffi.yadori_ffi.FfiToolPreview

private class M4FakeCoreClient : YadoriCoreClient {
    val plugins = mutableListOf<FfiPluginInfo>()
    val details = mutableMapOf<String, FfiPluginDetail>()
    val policies = mutableListOf<FfiToolPolicyInfo>()
    val profiles = mutableListOf(FfiProfileInfo("default", "default", "Default", emptyList()))
    val grants = mutableListOf(
        FfiGrantInfo("g1", "client-a", "Client A", "default", listOf("tools:read"), 1L, 999L, null),
    )
    val audit = mutableListOf(
        FfiAuditEntry(1L, 100L, "req-1", "client-a", "default", "echo_http", "fetch", "allow", "ok", 12L, "ok", null, 64L, null),
        FfiAuditEntry(2L, 101L, "req-2", "client-a", "default", "modile", "submit", "ask_rejected", "approval_rejected", null, "approval_rejected", null, null, null),
    )
    val savedSecrets = mutableMapOf<Pair<String, String>, String>()
    val resolvedApprovals = mutableListOf<Pair<String, FfiApprovalDecision>>()
    var previewToReturn: FfiInstallPreview = FfiInstallPreview(
        previewId = "prev-1",
        pluginId = "echo_http",
        name = "Echo HTTP",
        version = "0.1.0",
        description = "Fetch allowed URL",
        publisherKey = "pub_aaa",
        publisherFingerprint = "fp:aaa",
        tofuStatus = FfiTofuStatus.FirstInstall,
        requiredNetworkHosts = listOf("api.example.com"),
        requestsStorage = false,
        requestsNotifications = false,
        secrets = listOf("api_key"),
        tools = listOf(FfiToolPreview("fetch", true, false, true, true)),
        warnings = emptyList(),
    )
    var lastDecisions: FfiPermissionDecisions? = null
    var lastExportQuery: FfiAuditQuery? = null

    override suspend fun start() {}
    override suspend fun stop() {}
    override fun status() = FfiCoreStatus(
        running = true,
        executionMode = "cranelift",
        tunnelState = "disconnected",
        deviceId = "dev_1",
        relayUrl = "https://relay.example.com",
        pluginCount = plugins.size.toUInt(),
        enabledPluginCount = plugins.count { it.enabled }.toUInt(),
        toolCount = plugins.sumOf { it.toolCount.toInt() }.toUInt(),
    )
    override suspend fun onPush(data: Map<String, String>) {}
    override suspend fun connectTunnel(relayUrl: String, reason: FfiConnectReason) = "dev_1"
    override suspend fun disconnectTunnel() {}
    override fun triggerReconnect() {}
    override suspend fun updateFcmToken(fcmToken: String) {}
    override fun setFrameRecorder(path: String, recordBodies: Boolean) {}

    override suspend fun inspectPackage(bytes: ByteArray): FfiInstallPreview = previewToReturn
    override suspend fun installPackage(previewId: String, decisions: FfiPermissionDecisions): FfiPluginInfo {
        assertEquals(previewToReturn.previewId, previewId)
        lastDecisions = decisions
        val info = FfiPluginInfo("echo_http", "0.1.0", "Echo HTTP", true, "pub_aaa", "sha256", 1u)
        plugins.removeAll { it.id == info.id }
        plugins.add(info)
        details[info.id] = FfiPluginDetail(
            id = "echo_http",
            version = "0.1.0",
            name = "Echo HTTP",
            description = "Fetch allowed URL",
            enabled = true,
            publisherKey = "pub_aaa",
            wasmSha256 = "sha256",
            configSchemaJson = """{"type":"object","properties":{"base_url":{"type":"string","format":"uri"}},"required":["base_url"]}""",
            configJson = "{}",
            declaredNetworkHosts = listOf("api.example.com"),
            approvedNetwork = decisions.network,
            requestsStorage = false,
            approvedStorage = decisions.storage,
            requestsNotifications = false,
            approvedNotifications = decisions.notifications,
            secrets = listOf(FfiPluginSecretInfo("api_key", "API Key", true, false)),
            tools = listOf(
                FfiPluginToolInfo("fetch", "Fetch URL", "Fetches HTTPS", true, false, true, true, "allow", "allow", null, null),
            ),
        )
        return info
    }
    override suspend fun installPackageDirect(bytes: ByteArray, decisions: FfiPermissionDecisions) =
        installPackage("prev-1", decisions)
    override suspend fun uninstallPlugin(id: String) {
        plugins.removeAll { it.id == id }
        details.remove(id)
    }
    override fun listPlugins() = plugins.toList()
    override fun getPluginDetail(id: String) = details[id] ?: error("not found: $id")
    override suspend fun setPluginEnabled(id: String, enabled: Boolean) {
        val idx = plugins.indexOfFirst { it.id == id }
        if (idx >= 0) plugins[idx] = plugins[idx].copy(enabled = enabled)
        details[id]?.let { details[id] = it.copy(enabled = enabled) }
    }
    override fun setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) {
        val scopeKey = when (scope) {
            FfiPolicyScope.Global -> "global"
            is FfiPolicyScope.Profile -> "profile:${scope.slug}"
            is FfiPolicyScope.Client -> "client:${scope.id}"
        }
        val (policyName, until) = when (rule) {
            FfiPolicyRule.Allow -> "allow" to null
            FfiPolicyRule.Ask -> "ask" to null
            FfiPolicyRule.Deny -> "deny" to null
            is FfiPolicyRule.AllowUntil -> (if (rule.fallbackDeny) "allow_until_deny" else "allow_until_ask") to rule.expiresAt
        }
        policies.removeAll { it.scope == scopeKey && it.pluginId == pluginId && it.tool == tool }
        policies.add(FfiToolPolicyInfo(scopeKey, pluginId, tool, policyName, until))
        if (scopeKey == "global") {
            details[pluginId]?.let { d ->
                details[pluginId] = d.copy(
                    tools = d.tools.map { t ->
                        if (t.name == tool) t.copy(globalPolicy = policyName, globalUntilTs = until) else t
                    },
                )
            }
        }
    }
    override fun deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) {
        val scopeKey = when (scope) {
            FfiPolicyScope.Global -> "global"
            is FfiPolicyScope.Profile -> "profile:${scope.slug}"
            is FfiPolicyScope.Client -> "client:${scope.id}"
        }
        policies.removeAll { it.scope == scopeKey && it.pluginId == pluginId && it.tool == tool }
        if (scopeKey == "global") {
            details[pluginId]?.let { d ->
                details[pluginId] = d.copy(
                    tools = d.tools.map { t ->
                        if (t.name == tool) t.copy(globalPolicy = null, globalUntilTs = null) else t
                    },
                )
            }
        }
    }
    override fun listToolPolicies() = policies.toList()
    override fun setPluginConfig(id: String, configJson: String) {
        details[id]?.let { details[id] = it.copy(configJson = configJson) }
    }
    override fun setPluginSecret(id: String, key: String, value: String) {
        savedSecrets[id to key] = value
        details[id]?.let { d ->
            details[id] = d.copy(
                secrets = d.secrets.map { if (it.key == key) it.copy(configured = true) else it },
            )
        }
    }
    override fun listProfiles() = profiles.toList()
    override fun upsertProfile(id: String, slug: String, name: String): FfiProfileInfo {
        val existing = profiles.firstOrNull { it.id == id }
        val p = FfiProfileInfo(id, slug, name, existing?.pluginIds.orEmpty())
        profiles.removeAll { it.id == id }
        profiles.add(p)
        return p
    }
    override fun setProfilePlugins(profileId: String, pluginIds: List<String>) {
        val idx = profiles.indexOfFirst { it.id == profileId }
        if (idx >= 0) profiles[idx] = profiles[idx].copy(pluginIds = pluginIds)
    }
    override fun deleteProfile(id: String) { profiles.removeAll { it.id == id } }
    override fun endpointUrl(profileSlug: String) = "https://relay.example.com/d/dev_1/p/$profileSlug/mcp"
    override fun listGrants() = grants.toList()
    override suspend fun revokeGrant(id: String) {
        val idx = grants.indexOfFirst { it.id == id }
        if (idx >= 0) grants[idx] = grants[idx].copy(revokedAt = 200L)
    }
    override fun resolveApproval(id: String, decision: FfiApprovalDecision) {
        resolvedApprovals.add(id to decision)
    }
    override fun resolveConsent(id: String, approved: Boolean) {}
    override fun queryAudit(query: FfiAuditQuery): List<FfiAuditEntry> =
        audit.filter { entry ->
            (query.pluginId == null || entry.pluginId == query.pluginId) &&
                (query.profileId == null || entry.profileId == query.profileId) &&
                (query.decision == null || entry.decision == query.decision)
        }
    override fun exportAuditJsonl(query: FfiAuditQuery): String {
        lastExportQuery = query
        return queryAudit(query).joinToString("\n") { """{"request_id":"${it.requestId}","decision":"${it.decision}"}""" }
    }
}

class M4WorkflowTest {
    @Test
    fun installPolicyConfigSecretProfileApprovalAndAuditFlows() = runTest {
        val fake = M4FakeCoreClient()
        val cancelled = mutableListOf<String>()
        val debugLog = DebugLogBuffer()
        val bridge = PlatformBridge(
            crypto = object : KeystoreCrypto {
                override fun devicePublicKeySec1() = ByteArray(65)
                override fun sign(data: ByteArray) = data
                override fun seal(plaintext: ByteArray) = plaintext
                override fun open(sealed: ByteArray) = sealed
            },
            notifications = object : NotificationSink {
                override fun showPluginNotification(notification: FfiNotification) {}
                override fun showApprovalNotification(req: FfiApprovalRequest) {}
                override fun cancelApprovalNotification(approvalId: String) { cancelled.add(approvalId) }
                override fun showConsentNotification(req: FfiConsentRequest) {}
            },
            debugLog = debugLog,
        )
        val vm = YadoriViewModel(fake, bridge, FgsQuotaTracker(InMemoryQuotaStore()), debugLog)
        vm.refresh()

        // 1. Inspect & install with explicit network decision
        vm.inspectPackageBytes(ByteArray(32) { 1 })
        assertNotNull(vm.state.value.pendingInstallPreview)
        assertTrue(vm.confirmInstallPackage(FfiPermissionDecisions(network = true, storage = false, notifications = false)))
        assertNull(vm.state.value.pendingInstallPreview)
        assertEquals(true, fake.lastDecisions?.network)
        assertTrue(vm.state.value.profiles.first { it.slug == "default" }.pluginIds.contains("echo_http"))
        assertNotNull(vm.state.value.catalogRefreshNotice)

        // 2. Policy allow-until + reset
        val until = (System.currentTimeMillis() / 1000L) + 3600L
        vm.setToolPolicy(
            FfiPolicyScope.Global,
            "echo_http",
            "fetch",
            FfiPolicyRule.AllowUntil(expiresAt = until, fallbackDeny = true),
        )
        assertEquals("allow_until_deny", vm.state.value.pluginDetails["echo_http"]?.tools?.first()?.globalPolicy)
        assertEquals("1h 0m", YadoriViewModel.formatRemainingSeconds(1000L + 3600L, 1000L))
        vm.resetToolPolicy(FfiPolicyScope.Global, "echo_http", "fetch")
        assertTrue(vm.state.value.toolPolicies.isEmpty())

        // 3. Config save + write-only secret (verify secret never enters UI state or debug log)
        val secretSentinel = "SUPER_SECRET_TOKEN_12345"
        assertTrue(vm.savePluginConfig("echo_http", """{"base_url":"https://api.example.com"}"""))
        assertTrue(vm.savePluginSecret("echo_http", "api_key", secretSentinel))
        assertEquals(secretSentinel, fake.savedSecrets["echo_http" to "api_key"])
        assertTrue(vm.state.value.pluginDetails["echo_http"]!!.secrets.first().configured)
        assertFalse(vm.state.value.toString().contains(secretSentinel))
        assertFalse(debugLog.entries.value.any { it.message.contains(secretSentinel) })

        // 4. Profile update, catalog resend, delete
        vm.createProfile("uni", "University")
        vm.updateProfile("uni", "uni", "Uni Lab", listOf("echo_http"))
        assertEquals(listOf("echo_http"), vm.state.value.profiles.first { it.id == "uni" }.pluginIds)
        vm.resendProfileCatalog(vm.state.value.profiles.first { it.id == "uni" })
        vm.deleteProfile("uni")
        assertFalse(vm.state.value.profiles.any { it.id == "uni" })

        // 5. Approval resolution clears notification
        val req = FfiApprovalRequest("apr-1", "req-9", "cid", "default", "echo_http", "fetch", "ask", 45u)
        bridge.requestApproval(req)
        vm.refresh()
        assertEquals(1, vm.state.value.pendingApprovals.size)
        vm.resolveApproval("apr-1", FfiApprovalDecision.ALLOW_FOR_HOUR)
        assertEquals(listOf("apr-1" to FfiApprovalDecision.ALLOW_FOR_HOUR), fake.resolvedApprovals)
        assertTrue(vm.state.value.pendingApprovals.isEmpty())
        assertTrue(cancelled.contains("apr-1"))

        // 6. Audit filter + JSONL export
        vm.updateAuditFilter(AuditFilterState(decision = "ask_rejected"))
        assertEquals(1, vm.state.value.auditEntries.size)
        assertEquals("req-2", vm.state.value.auditEntries.first().requestId)
        val jsonl = vm.exportFilteredAuditJsonl().getOrThrow()
        assertTrue(jsonl.contains("req-2"))
        assertFalse(jsonl.contains("req-1"))
        assertEquals(AuditFilterState.EXPORT_AUDIT_LIMIT, fake.lastExportQuery?.limit)

        // 7. Disable + uninstall
        vm.setPluginEnabled("echo_http", false)
        assertFalse(vm.state.value.plugins.first { it.id == "echo_http" }.enabled)
        vm.uninstallPlugin("echo_http")
        assertTrue(vm.state.value.plugins.isEmpty())
    }

    @Test
    fun writeToolBulkAllowAndResetClearsTemporaryAskButKeepsDeny() = runTest {
        val fake = M4FakeCoreClient()
        fake.plugins.add(FfiPluginInfo("modile", "0.2.0", "Modile", true, "pub_m", "sha_m", 3u))
        fake.details["modile"] = FfiPluginDetail(
            id = "modile",
            version = "0.2.0",
            name = "Modile",
            description = "Moodle",
            enabled = true,
            publisherKey = "pub_m",
            wasmSha256 = "sha_m",
            configSchemaJson = null,
            configJson = "{}",
            declaredNetworkHosts = listOf("moodle.example.edu"),
            approvedNetwork = true,
            requestsStorage = false,
            approvedStorage = false,
            requestsNotifications = false,
            approvedNotifications = false,
            secrets = emptyList(),
            tools = listOf(
                FfiPluginToolInfo("list_courses", "List courses", null, true, false, true, true, "allow", "allow", null, null),
                FfiPluginToolInfo("save_assignment_draft", "Save draft", null, false, false, false, true, "ask", "ask", null, null),
                FfiPluginToolInfo("submit_assignment", "Submit", null, false, true, false, true, "ask", "ask", null, null),
            ),
        )
        fake.policies.add(
            FfiToolPolicyInfo("client:chatgpt", "modile", "save_assignment_draft", "allow_until_ask", 100L),
        )
        fake.policies.add(
            FfiToolPolicyInfo("client:other", "modile", "submit_assignment", "deny", null),
        )
        val bridge = PlatformBridge(
            crypto = object : KeystoreCrypto {
                override fun devicePublicKeySec1() = ByteArray(65)
                override fun sign(data: ByteArray) = data
                override fun seal(plaintext: ByteArray) = plaintext
                override fun open(sealed: ByteArray) = sealed
            },
            notifications = object : NotificationSink {
                override fun showPluginNotification(notification: FfiNotification) {}
                override fun showApprovalNotification(req: FfiApprovalRequest) {}
                override fun cancelApprovalNotification(approvalId: String) {}
                override fun showConsentNotification(req: FfiConsentRequest) {}
            },
        )
        val vm = YadoriViewModel(fake, bridge, FgsQuotaTracker(InMemoryQuotaStore()))
        vm.refresh()

        vm.setWriteToolsPolicy("modile", allowWithoutAsk = true)
        val toolsAfterAllow = vm.state.value.pluginDetails["modile"]!!.tools.associateBy { it.name }
        assertNull(toolsAfterAllow["list_courses"]!!.globalPolicy)
        assertEquals("allow", toolsAfterAllow["save_assignment_draft"]!!.globalPolicy)
        assertEquals("allow", toolsAfterAllow["submit_assignment"]!!.globalPolicy)
        assertFalse(fake.policies.any { it.scope == "client:chatgpt" && it.policy == "allow_until_ask" })
        assertTrue(fake.policies.any { it.scope == "client:other" && it.tool == "submit_assignment" && it.policy == "deny" })

        vm.setWriteToolsPolicy("modile", allowWithoutAsk = false)
        val toolsAfterReset = vm.state.value.pluginDetails["modile"]!!.tools.associateBy { it.name }
        assertNull(toolsAfterReset["save_assignment_draft"]!!.globalPolicy)
        assertNull(toolsAfterReset["submit_assignment"]!!.globalPolicy)
        assertTrue(fake.policies.any { it.scope == "client:other" && it.tool == "submit_assignment" && it.policy == "deny" })
    }

    @Test
    fun globalAllowClearsStaleClientAllowUntilAskOnly() = runTest {
        val fake = M4FakeCoreClient()
        fake.policies.add(FfiToolPolicyInfo("client:c1", "modile", "submit_assignment", "allow_until_ask", 100L))
        fake.policies.add(FfiToolPolicyInfo("client:c2", "modile", "submit_assignment", "ask", null))
        fake.policies.add(FfiToolPolicyInfo("client:c3", "modile", "submit_assignment", "deny", null))
        val bridge = PlatformBridge(
            crypto = object : KeystoreCrypto {
                override fun devicePublicKeySec1() = ByteArray(65)
                override fun sign(data: ByteArray) = data
                override fun seal(plaintext: ByteArray) = plaintext
                override fun open(sealed: ByteArray) = sealed
            },
            notifications = object : NotificationSink {
                override fun showPluginNotification(notification: FfiNotification) {}
                override fun showApprovalNotification(req: FfiApprovalRequest) {}
                override fun cancelApprovalNotification(approvalId: String) {}
                override fun showConsentNotification(req: FfiConsentRequest) {}
            },
        )
        val vm = YadoriViewModel(fake, bridge, FgsQuotaTracker(InMemoryQuotaStore()))
        vm.setToolPolicy(FfiPolicyScope.Global, "modile", "submit_assignment", FfiPolicyRule.Allow)

        assertFalse(fake.policies.any { it.scope == "client:c1" })
        assertTrue(fake.policies.any { it.scope == "client:c2" && it.policy == "ask" })
        assertTrue(fake.policies.any { it.scope == "client:c3" && it.policy == "deny" })
        assertTrue(fake.policies.any { it.scope == "global" && it.policy == "allow" })
    }

    @Test
    fun approveAlwaysSetsClientAllowAndResolvesOnce() = runTest {
        val fake = M4FakeCoreClient()
        val cancelled = mutableListOf<String>()
        val bridge = PlatformBridge(
            crypto = object : KeystoreCrypto {
                override fun devicePublicKeySec1() = ByteArray(65)
                override fun sign(data: ByteArray) = data
                override fun seal(plaintext: ByteArray) = plaintext
                override fun open(sealed: ByteArray) = sealed
            },
            notifications = object : NotificationSink {
                override fun showPluginNotification(notification: FfiNotification) {}
                override fun showApprovalNotification(req: FfiApprovalRequest) {}
                override fun cancelApprovalNotification(approvalId: String) { cancelled.add(approvalId) }
                override fun showConsentNotification(req: FfiConsentRequest) {}
            },
        )
        val vm = YadoriViewModel(fake, bridge, FgsQuotaTracker(InMemoryQuotaStore()))
        val req = FfiApprovalRequest("apr-2", "req-10", "https://chatgpt.com/oauth/client.json", "default", "modile", "submit_assignment", "WriteRequiresAsk", 45u)
        bridge.requestApproval(req)
        vm.refresh()
        assertEquals(1, vm.state.value.pendingApprovals.size)

        vm.approveAlways(req)

        assertTrue(
            fake.policies.any {
                it.scope == "client:https://chatgpt.com/oauth/client.json" &&
                    it.pluginId == "modile" &&
                    it.tool == "submit_assignment" &&
                    it.policy == "allow"
            },
        )
        assertEquals(listOf("apr-2" to FfiApprovalDecision.ALLOW_ONCE), fake.resolvedApprovals)
        assertTrue(vm.state.value.pendingApprovals.isEmpty())
        assertTrue(cancelled.contains("apr-2"))
    }
}
