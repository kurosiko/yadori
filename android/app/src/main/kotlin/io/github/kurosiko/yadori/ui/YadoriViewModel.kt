package io.github.kurosiko.yadori.ui

import io.github.kurosiko.yadori.core.FgsQuotaTracker
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.data.YadoriCoreClient
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.yadori_ffi.FfiAuditEntry
import uniffi.yadori_ffi.FfiAuditQuery
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreStatus
import uniffi.yadori_ffi.FfiGrantInfo
import uniffi.yadori_ffi.FfiProfileInfo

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
    val profiles: List<FfiProfileInfo> = emptyList(),
    val grants: List<FfiGrantInfo> = emptyList(),
    val recentAudit: List<FfiAuditEntry> = emptyList(),
    val pendingConsents: List<FfiConsentRequest> = emptyList(),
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
) {
    private val _state = MutableStateFlow(YadoriUiState())
    val state: StateFlow<YadoriUiState> = _state.asStateFlow()

    fun refresh() {
        runCatching {
            val status = client.status()
            val profiles = client.listProfiles()
            val grants = client.listGrants()
            val audit = client.queryAudit(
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
            val urls = buildMap {
                for (profile in profiles) {
                    runCatching { client.endpointUrl(profile.slug) }.getOrNull()?.let { url ->
                        put(profile.slug, url)
                    }
                }
            }
            _state.value = _state.value.copy(
                status = status,
                profiles = profiles,
                grants = grants,
                recentAudit = audit,
                pendingConsents = bridge.pendingConsents.value,
                endpointUrls = urls,
                fgsElapsedMs = quotaTracker.todayElapsedMs(),
                fgsWarning = quotaTracker.isWarningThresholdReached(),
            )
        }.onFailure { err ->
            _state.value = _state.value.copy(errorMessage = err.message ?: err.javaClass.simpleName)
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
            _state.value = _state.value.copy(errorMessage = err.message ?: err.javaClass.simpleName)
        }
    }

    suspend fun disconnect() {
        runCatching {
            client.disconnectTunnel()
            refresh()
        }.onFailure { err ->
            _state.value = _state.value.copy(errorMessage = err.message ?: err.javaClass.simpleName)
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
            refresh()
        }.onFailure { err ->
            _state.value = _state.value.copy(errorMessage = err.message ?: err.javaClass.simpleName)
        }
    }

    suspend fun revokeGrant(grantId: String) {
        runCatching {
            client.revokeGrant(grantId)
            refresh()
        }.onFailure { err ->
            _state.value = _state.value.copy(errorMessage = err.message ?: err.javaClass.simpleName)
        }
    }

    fun resolveConsent(consentId: String, approved: Boolean) {
        client.resolveConsent(consentId, approved)
        bridge.clearPendingConsent(consentId)
        refresh()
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
}
