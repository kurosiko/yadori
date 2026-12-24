package io.github.kurosiko.yadori.ui

import io.github.kurosiko.yadori.core.DebugLogBuffer
import io.github.kurosiko.yadori.core.FgsQuotaTracker
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.data.YadoriCoreClient
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiAuditEntry
import uniffi.yadori_ffi.FfiAuditQuery
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiConsentRequest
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

data class AuditFilterState(
    val pluginId: String? = null,
    val profileId: String? = null,
    val clientId: String? = null,
    val decision: String? = null,
) {
    fun toQuery(limit: UInt? = DEFAULT_AUDIT_LIMIT): FfiAuditQuery = FfiAuditQuery(
        pluginId = pluginId?.takeIf { it.isNotBlank() },
        profileId = profileId?.takeIf { it.isNotBlank() },
        clientId = clientId?.takeIf { it.isNotBlank() },
        decision = decision?.takeIf { it.isNotBlank() },
        sinceTs = null,
        untilTs = null,
        limit = limit,
    )

    companion object {
        const val DEFAULT_AUDIT_LIMIT: UInt = 100u
        const val EXPORT_AUDIT_LIMIT: UInt = 10_000u
    }
}

data class YadoriUiState(
    val status: FfiCoreStatus = FfiCoreStatus(
        running = false,
        executionMode = "cranelift",
        tunnelState = "disconnected",
        deviceId = null,
        relayUrl = null,
        pluginCount = 0u,
        enabledPluginCount = 0u,
        toolCount = 0u,
    ),
    val plugins: List<FfiPluginInfo> = emptyList(),
    val pluginDetails: Map<String, FfiPluginDetail> = emptyMap(),
    val toolPolicies: List<FfiToolPolicyInfo> = emptyList(),
    val profiles: List<FfiProfileInfo> = emptyList(),
    val grants: List<FfiGrantInfo> = emptyList(),
    val recentAudit: List<FfiAuditEntry> = emptyList(),
    val auditEntries: List<FfiAuditEntry> = emptyList(),
    val auditFilter: AuditFilterState = AuditFilterState(),
    val pendingApprovals: List<FfiApprovalRequest> = emptyList(),
    val pendingConsents: List<FfiConsentRequest> = emptyList(),
    val pendingInstallPreview: FfiInstallPreview? = null,
    val catalogRefreshNotice: String? = null,
    val endpointUrls: Map<String, String> = emptyMap(),
    val fgsElapsedMs: Long = 0L,
    val fgsWarning: Boolean = false,
    val errorMessage: String? = null,
    val infoMessage: String? = null,
)

/**
 * Pure Kotlin state holder so ViewModel logic can be unit-tested on JVM without Robolectric.
 */
class YadoriViewModel(
    private val client: YadoriCoreClient,
    private val bridge: PlatformBridge,
    private val quotaTracker: FgsQuotaTracker,
    private val debugLog: DebugLogBuffer? = null,
) {
    private val _state = MutableStateFlow(YadoriUiState())
    val state: StateFlow<YadoriUiState> = _state.asStateFlow()

    fun refresh() {
        runCatching {
            val status = client.status()
            val plugins = client.listPlugins()
            val details = buildMap {
                for (plugin in plugins) {
                    runCatching { client.getPluginDetail(plugin.id) }.getOrNull()?.let { detail ->
                        put(plugin.id, detail)
                    }
                }
            }
            val policies = client.listToolPolicies()
            val profiles = client.listProfiles()
            val grants = client.listGrants()
            val recentAudit = client.queryAudit(
                FfiAuditQuery(
                    pluginId = null,
                    profileId = null,
                    clientId = null,
                    decision = null,
                    sinceTs = null,
                    untilTs = null,
                    limit = 10u,
                ),
            )
            val filteredAudit = client.queryAudit(_state.value.auditFilter.toQuery())
            val urls = buildMap {
                for (profile in profiles) {
                    runCatching { client.endpointUrl(profile.slug) }.getOrNull()?.let { url ->
                        put(profile.slug, url)
                    }
                }
            }
            _state.value = _state.value.copy(
                status = status,
                plugins = plugins,
                pluginDetails = details,
                toolPolicies = policies,
                profiles = profiles,
                grants = grants,
                recentAudit = recentAudit,
                auditEntries = filteredAudit,
                pendingApprovals = bridge.pendingApprovals.value,
                pendingConsents = bridge.pendingConsents.value,
                endpointUrls = urls,
                fgsElapsedMs = quotaTracker.todayElapsedMs(),
                fgsWarning = quotaTracker.isWarningThresholdReached(),
            )
        }.onFailure { err ->
            setError(err)
        }
    }

    suspend fun connect(relayUrl: String, reason: FfiConnectReason = FfiConnectReason.USER) {
        if (relayUrl.isBlank()) {
            _state.value = _state.value.copy(errorMessage = "Relay URL is required")
            return
        }
        runCatching {
            client.connectTunnel(relayUrl, reason)
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    suspend fun disconnect() {
        runCatching {
            client.disconnectTunnel()
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    suspend fun inspectPackageBytes(bytes: ByteArray) {
        if (bytes.isEmpty()) {
            _state.value = _state.value.copy(errorMessage = "Package file is empty")
            return
        }
        if (bytes.size > MAX_PACKAGE_BYTES) {
            _state.value = _state.value.copy(errorMessage = "Package exceeds 50 MB limit")
            return
        }
        runCatching {
            val preview = client.inspectPackage(bytes)
            debugLog?.append("plugin", "I", "inspected package id=${preview.pluginId} version=${preview.version}")
            _state.value = _state.value.copy(pendingInstallPreview = preview)
        }.onFailure { err ->
            setError(err)
        }
    }

    fun dismissInstallPreview() {
        _state.value = _state.value.copy(pendingInstallPreview = null)
    }

    suspend fun confirmInstallPackage(
        decisions: FfiPermissionDecisions,
        assignToDefaultProfile: Boolean = true,
    ): Boolean {
        val preview = _state.value.pendingInstallPreview ?: return false
        return runCatching {
            val info = client.installPackage(preview.previewId, decisions)
            if (assignToDefaultProfile) {
                val defaultProfile = client.listProfiles().firstOrNull { it.slug == "default" }
                if (defaultProfile != null && !defaultProfile.pluginIds.contains(info.id)) {
                    client.setProfilePlugins(defaultProfile.id, defaultProfile.pluginIds + info.id)
                }
            }
            debugLog?.append("plugin", "I", "installed plugin id=${info.id} version=${info.version}")
            _state.value = _state.value.copy(
                pendingInstallPreview = null,
                infoMessage = "Installed ${info.name} v${info.version}",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
            true
        }.getOrElse { err ->
            setError(err)
            false
        }
    }

    suspend fun setPluginEnabled(id: String, enabled: Boolean) {
        runCatching {
            client.setPluginEnabled(id, enabled)
            debugLog?.append("plugin", "I", "plugin id=$id enabled=$enabled")
            _state.value = _state.value.copy(catalogRefreshNotice = CATALOG_REFRESH_MESSAGE)
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    suspend fun uninstallPlugin(id: String) {
        runCatching {
            client.uninstallPlugin(id)
            debugLog?.append("plugin", "I", "uninstalled plugin id=$id")
            _state.value = _state.value.copy(
                infoMessage = "Uninstalled $id",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun loadPluginDetail(id: String): FfiPluginDetail? =
        runCatching {
            val detail = client.getPluginDetail(id)
            val updated = _state.value.pluginDetails + (id to detail)
            _state.value = _state.value.copy(pluginDetails = updated)
            detail
        }.onFailure { err ->
            setError(err)
        }.getOrNull()

    fun setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) {
        runCatching {
            client.setToolPolicy(scope, pluginId, tool, rule)
            if (scope is FfiPolicyScope.Global && rule is FfiPolicyRule.Allow) {
                clearTemporaryAskOverridesForTool(pluginId, tool)
            }
            debugLog?.append("policy", "I", "set policy plugin=$pluginId tool=$tool scope=${scopeLabel(scope)}")
            _state.value = _state.value.copy(
                infoMessage = "Updated policy for $pluginId.$tool",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    /**
     * Bulk-sets all write tools (`!readOnlyHint`) for a plugin to either global `Allow`
     * (without per-call approval) or resets them back to their manifest default (`ask`).
     * Clears stale temporary `client:*` `allow_until_ask` rows while strictly preserving
     * explicit `deny`, `allow_until_deny`, `ask`, and `profile:` rules.
     */
    fun setWriteToolsPolicy(pluginId: String, allowWithoutAsk: Boolean) {
        runCatching {
            val detail = client.getPluginDetail(pluginId)
            val writeTools = detail.tools.filter { !it.readOnlyHint }
            if (writeTools.isEmpty()) return@runCatching
            for (tool in writeTools) {
                if (allowWithoutAsk) {
                    client.setToolPolicy(FfiPolicyScope.Global, pluginId, tool.name, FfiPolicyRule.Allow)
                } else {
                    client.deleteToolPolicy(FfiPolicyScope.Global, pluginId, tool.name)
                }
                clearTemporaryAskOverridesForTool(pluginId, tool.name)
            }
            val action = if (allowWithoutAsk) "allow" else "reset_to_ask"
            debugLog?.append(
                "policy",
                "I",
                "bulk write policy plugin=$pluginId action=$action count=${writeTools.size}",
            )
            _state.value = _state.value.copy(
                infoMessage = if (allowWithoutAsk) {
                    "Allowed ${writeTools.size} write tools for $pluginId"
                } else {
                    "Reset ${writeTools.size} write tools to ask for $pluginId"
                },
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    /**
     * Removes only temporary `client:*` `allow_until_ask` overrides for a tool so an expired
     * 1-hour approval cannot shadow an explicit global `Allow` or reset-to-default action.
     * Never removes `deny`, `allow_until_deny`, explicit `ask`, or `profile:` rules.
     */
    private fun clearTemporaryAskOverridesForTool(pluginId: String, tool: String) {
        val stale = client.listToolPolicies().filter { row ->
            row.scope.startsWith("client:") &&
                row.pluginId == pluginId &&
                row.tool == tool &&
                row.policy == "allow_until_ask"
        }
        for (row in stale) {
            val clientId = row.scope.removePrefix("client:")
            client.deleteToolPolicy(FfiPolicyScope.Client(clientId), pluginId, tool)
        }
    }

    fun resetToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) {
        runCatching {
            client.deleteToolPolicy(scope, pluginId, tool)
            debugLog?.append("policy", "I", "reset policy plugin=$pluginId tool=$tool scope=${scopeLabel(scope)}")
            _state.value = _state.value.copy(
                infoMessage = "Reset policy for $pluginId.$tool",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun savePluginConfig(id: String, configJson: String): Boolean =
        runCatching {
            client.setPluginConfig(id, configJson)
            debugLog?.append("plugin", "I", "saved config for plugin=$id")
            _state.value = _state.value.copy(infoMessage = "Configuration saved")
            refresh()
            true
        }.getOrElse { err ->
            setError(err)
            false
        }

    /**
     * Security invariant: secret values are forwarded straight to Rust sealing and are NEVER
     * stored in `YadoriUiState` or written to logs.
     */
    fun savePluginSecret(id: String, key: String, value: String): Boolean {
        if (value.isEmpty()) {
            _state.value = _state.value.copy(errorMessage = "Secret value cannot be empty")
            return false
        }
        return runCatching {
            client.setPluginSecret(id, key, value)
            debugLog?.append("plugin", "I", "updated secret key=$key for plugin=$id")
            _state.value = _state.value.copy(infoMessage = "Secret updated: $key")
            refresh()
            true
        }.getOrElse { err ->
            setError(err)
            false
        }
    }

    fun createProfile(slug: String, name: String) {
        val cleanSlug = slug.trim().lowercase()
        val cleanName = name.trim().ifEmpty { cleanSlug }
        if (!cleanSlug.matches(Regex("[a-z0-9][a-z0-9-]{0,31}"))) {
            _state.value = _state.value.copy(errorMessage = "Invalid profile slug")
            return
        }
        runCatching {
            client.upsertProfile(cleanSlug, cleanSlug, cleanName)
            _state.value = _state.value.copy(catalogRefreshNotice = CATALOG_REFRESH_MESSAGE)
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun updateProfile(id: String, slug: String, name: String, pluginIds: List<String>) {
        val cleanName = name.trim().ifEmpty { slug }
        runCatching {
            client.upsertProfile(id, slug, cleanName)
            client.setProfilePlugins(id, pluginIds)
            debugLog?.append("profile", "I", "updated profile slug=$slug plugins=${pluginIds.size}")
            _state.value = _state.value.copy(
                infoMessage = "Profile updated: $cleanName",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun deleteProfile(id: String) {
        runCatching {
            client.deleteProfile(id)
            debugLog?.append("profile", "I", "deleted profile id=$id")
            _state.value = _state.value.copy(
                infoMessage = "Profile deleted",
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun resendProfileCatalog(profile: FfiProfileInfo) {
        runCatching {
            client.upsertProfile(profile.id, profile.slug, profile.name)
            debugLog?.append("profile", "I", "catalog resend requested slug=${profile.slug}")
            _state.value = _state.value.copy(
                catalogRefreshNotice = CATALOG_REFRESH_MESSAGE,
                infoMessage = "Catalog refreshed: ${profile.slug}",
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun dismissCatalogRefreshNotice() {
        _state.value = _state.value.copy(catalogRefreshNotice = null)
    }

    suspend fun revokeGrant(grantId: String) {
        runCatching {
            client.revokeGrant(grantId)
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun resolveApproval(approvalId: String, decision: FfiApprovalDecision) {
        client.resolveApproval(approvalId, decision)
        bridge.clearPendingApproval(approvalId)
        refresh()
    }

    /**
     * Persists a client-scoped `Allow` policy for the requested tool (respecting deny-wins layers)
     * and immediately approves the waiting request once.
     */
    fun approveAlways(req: FfiApprovalRequest) {
        runCatching {
            client.setToolPolicy(
                FfiPolicyScope.Client(req.clientId),
                req.pluginId,
                req.tool,
                FfiPolicyRule.Allow,
            )
            client.resolveApproval(req.id, FfiApprovalDecision.ALLOW_ONCE)
            bridge.clearPendingApproval(req.id)
            debugLog?.append(
                "policy",
                "I",
                "always allowed plugin=${req.pluginId} tool=${req.tool} client=${req.clientId}",
            )
            _state.value = _state.value.copy(
                infoMessage = "Always allowed ${req.pluginId}.${req.tool} for client",
            )
            refresh()
        }.onFailure { err ->
            setError(err)
        }
    }

    fun resolveConsent(consentId: String, approved: Boolean) {
        client.resolveConsent(consentId, approved)
        bridge.clearPendingConsent(consentId)
        refresh()
    }

    fun updateAuditFilter(filter: AuditFilterState) {
        _state.value = _state.value.copy(auditFilter = filter)
        runCatching {
            val entries = client.queryAudit(filter.toQuery())
            _state.value = _state.value.copy(auditEntries = entries)
        }.onFailure { err ->
            setError(err)
        }
    }

    fun exportFilteredAuditJsonl(): Result<String> = runCatching {
        client.exportAuditJsonl(
            _state.value.auditFilter.toQuery(limit = AuditFilterState.EXPORT_AUDIT_LIMIT),
        )
    }.onFailure { err ->
        setError(err)
    }

    fun dumpStatusMessage(): String {
        val st = client.status()
        val msg = "running=${st.running} engine=${st.executionMode} tunnel=${st.tunnelState} " +
            "plugins=${st.enabledPluginCount}/${st.pluginCount} tools=${st.toolCount} " +
            "device=${st.deviceId ?: "unregistered"}"
        _state.value = _state.value.copy(infoMessage = msg)
        return msg
    }

    fun clearMessages() {
        _state.value = _state.value.copy(errorMessage = null, infoMessage = null)
    }

    private fun setError(err: Throwable) {
        val message = err.message ?: err.javaClass.simpleName
        debugLog?.append("vm", "E", message)
        _state.value = _state.value.copy(errorMessage = message)
    }

    private fun scopeLabel(scope: FfiPolicyScope): String = when (scope) {
        FfiPolicyScope.Global -> "global"
        is FfiPolicyScope.Profile -> "profile:${scope.slug}"
        is FfiPolicyScope.Client -> "client:${scope.id}"
    }

    companion object {
        const val MAX_PACKAGE_BYTES = 50 * 1024 * 1024
        const val CATALOG_REFRESH_MESSAGE =
            "Catalog updated. Refresh the connection in your AI client if tools are cached."

        fun formatRemainingSeconds(untilTs: Long, nowTs: Long = System.currentTimeMillis() / 1000L): String {
            val remaining = (untilTs - nowTs).coerceAtLeast(0L)
            if (remaining <= 0L) return "expired"
            val hours = remaining / 3600L
            val minutes = (remaining % 3600L) / 60L
            val seconds = remaining % 60L
            return when {
                hours > 0L -> "${hours}h ${minutes}m"
                minutes > 0L -> "${minutes}m ${seconds}s"
                else -> "${seconds}s"
            }
        }
    }
}
