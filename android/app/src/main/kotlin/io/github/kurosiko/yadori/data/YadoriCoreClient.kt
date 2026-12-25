package io.github.kurosiko.yadori.data

import android.content.Context
import io.github.kurosiko.yadori.BuildConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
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
import uniffi.yadori_ffi.YadoriCoreHandle

interface YadoriCoreClient {
    suspend fun start()
    suspend fun stop()
    fun status(): FfiCoreStatus
    suspend fun onPush(data: Map<String, String>)
    suspend fun connectTunnel(relayUrl: String, reason: FfiConnectReason): String
    suspend fun disconnectTunnel()
    fun triggerReconnect()
    suspend fun updateFcmToken(fcmToken: String)
    fun setFrameRecorder(path: String, recordBodies: Boolean)
    suspend fun inspectPackage(bytes: ByteArray): FfiInstallPreview
    suspend fun installPackage(previewId: String, decisions: FfiPermissionDecisions): FfiPluginInfo
    suspend fun installPackageDirect(bytes: ByteArray, decisions: FfiPermissionDecisions): FfiPluginInfo
    suspend fun uninstallPlugin(id: String)
    fun listPlugins(): List<FfiPluginInfo>
    fun getPluginDetail(id: String): FfiPluginDetail
    suspend fun setPluginEnabled(id: String, enabled: Boolean)
    fun setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule)
    fun deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String)
    fun listToolPolicies(): List<FfiToolPolicyInfo>
    fun setPluginConfig(id: String, configJson: String)
    fun setPluginSecret(id: String, key: String, value: String)
    fun listProfiles(): List<FfiProfileInfo>
    fun upsertProfile(id: String, slug: String, name: String): FfiProfileInfo
    fun setProfilePlugins(profileId: String, pluginIds: List<String>)
    fun deleteProfile(id: String)
    fun endpointUrl(profileSlug: String): String
    fun listGrants(): List<FfiGrantInfo>
    suspend fun revokeGrant(id: String)
    fun resolveApproval(id: String, decision: FfiApprovalDecision)
    fun resolveConsent(id: String, approved: Boolean)
    fun queryAudit(query: FfiAuditQuery): List<FfiAuditEntry>
    fun exportAuditJsonl(query: FfiAuditQuery): String
}

class UniFfiYadoriCoreClient(private val handle: YadoriCoreHandle) : YadoriCoreClient {
    override suspend fun start() = withContext(Dispatchers.IO) { handle.start() }
    override suspend fun stop() = withContext(Dispatchers.IO) { handle.stop() }
    override fun status(): FfiCoreStatus = handle.status()
    override suspend fun onPush(data: Map<String, String>) = withContext(Dispatchers.IO) { handle.onPush(data) }
    override suspend fun connectTunnel(relayUrl: String, reason: FfiConnectReason): String =
        withContext(Dispatchers.IO) { handle.connectTunnel(relayUrl, reason) }
    override suspend fun disconnectTunnel() = withContext(Dispatchers.IO) { handle.disconnectTunnel() }
    override fun triggerReconnect() = handle.triggerReconnect()
    override suspend fun updateFcmToken(fcmToken: String) =
        withContext(Dispatchers.IO) { handle.updateFcmToken(fcmToken) }
    override fun setFrameRecorder(path: String, recordBodies: Boolean) = handle.setFrameRecorder(path, recordBodies)
    override suspend fun inspectPackage(bytes: ByteArray): FfiInstallPreview =
        withContext(Dispatchers.IO) { handle.inspectPackage(bytes) }
    override suspend fun installPackage(previewId: String, decisions: FfiPermissionDecisions): FfiPluginInfo =
        withContext(Dispatchers.IO) { handle.installPackage(previewId, decisions) }
    override suspend fun installPackageDirect(bytes: ByteArray, decisions: FfiPermissionDecisions): FfiPluginInfo =
        withContext(Dispatchers.IO) { handle.installPackageDirect(bytes, decisions) }
    override suspend fun uninstallPlugin(id: String) = withContext(Dispatchers.IO) { handle.uninstallPlugin(id) }
    override fun listPlugins(): List<FfiPluginInfo> = handle.listPlugins()
    override fun getPluginDetail(id: String): FfiPluginDetail = handle.getPluginDetail(id)
    override suspend fun setPluginEnabled(id: String, enabled: Boolean) =
        withContext(Dispatchers.IO) { handle.setPluginEnabled(id, enabled) }
    override fun setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) =
        handle.setToolPolicy(scope, pluginId, tool, rule)
    override fun deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) =
        handle.deleteToolPolicy(scope, pluginId, tool)
    override fun listToolPolicies(): List<FfiToolPolicyInfo> = handle.listToolPolicies()
    override fun setPluginConfig(id: String, configJson: String) = handle.setPluginConfig(id, configJson)
    override fun setPluginSecret(id: String, key: String, value: String) = handle.setPluginSecret(id, key, value)
    override fun listProfiles(): List<FfiProfileInfo> = handle.listProfiles()
    override fun upsertProfile(id: String, slug: String, name: String): FfiProfileInfo =
        handle.upsertProfile(id, slug, name)
    override fun setProfilePlugins(profileId: String, pluginIds: List<String>) =
        handle.setProfilePlugins(profileId, pluginIds)
    override fun deleteProfile(id: String) = handle.deleteProfile(id)
    override fun endpointUrl(profileSlug: String): String = handle.endpointUrl(profileSlug)
    override fun listGrants(): List<FfiGrantInfo> = handle.listGrants()
    override suspend fun revokeGrant(id: String) = withContext(Dispatchers.IO) { handle.revokeGrant(id) }
    override fun resolveApproval(id: String, decision: FfiApprovalDecision) = handle.resolveApproval(id, decision)
    override fun resolveConsent(id: String, approved: Boolean) = handle.resolveConsent(id, approved)
    override fun queryAudit(query: FfiAuditQuery): List<FfiAuditEntry> = handle.queryAudit(query)
    override fun exportAuditJsonl(query: FfiAuditQuery): String = handle.exportAuditJsonl(query)
}

class AppPreferences(context: Context) {
    private val prefs = context.getSharedPreferences("yadori_prefs", Context.MODE_PRIVATE)

    var relayUrl: String
        get() = prefs.getString(KEY_RELAY_URL, null) ?: BuildConfig.DEFAULT_RELAY_URL
        set(value) {
            prefs.edit().putString(KEY_RELAY_URL, normalizeRelayUrl(value)).apply()
        }

    val hasCustomRelayUrl: Boolean
        get() = prefs.contains(KEY_RELAY_URL)

    fun resetRelayUrlToDefault() {
        prefs.edit().remove(KEY_RELAY_URL).apply()
    }

    var usePulley: Boolean
        get() = prefs.getBoolean(KEY_USE_PULLEY, false)
        set(value) { prefs.edit().putBoolean(KEY_USE_PULLEY, value).apply() }

    var recordFrames: Boolean
        get() = prefs.getBoolean(KEY_RECORD_FRAMES, false)
        set(value) { prefs.edit().putBoolean(KEY_RECORD_FRAMES, value).apply() }

    var fcmToken: String?
        get() = prefs.getString(KEY_FCM_TOKEN, null)
        set(value) { prefs.edit().putString(KEY_FCM_TOKEN, value).apply() }

    var fgsDayEpoch: Long
        get() = prefs.getLong(KEY_FGS_DAY, -1L)
        set(value) { prefs.edit().putLong(KEY_FGS_DAY, value).apply() }

    var fgsElapsedMs: Long
        get() = prefs.getLong(KEY_FGS_ELAPSED_MS, 0L)
        set(value) { prefs.edit().putLong(KEY_FGS_ELAPSED_MS, value).apply() }

    var permanentMode: Boolean
        get() = prefs.getBoolean(KEY_PERMANENT_MODE, false)
        set(value) { prefs.edit().putBoolean(KEY_PERMANENT_MODE, value).apply() }

    var permanentChargingOnly: Boolean
        get() = prefs.getBoolean(KEY_PERMANENT_CHARGING_ONLY, false)
        set(value) { prefs.edit().putBoolean(KEY_PERMANENT_CHARGING_ONLY, value).apply() }

    var permanentTimedOutDayEpoch: Long
        get() = prefs.getLong(KEY_PERMANENT_TIMED_OUT_DAY, -1L)
        set(value) { prefs.edit().putLong(KEY_PERMANENT_TIMED_OUT_DAY, value).apply() }

    var autoConnectOnBoot: Boolean
        get() = prefs.getBoolean(KEY_AUTO_CONNECT_ON_BOOT, true)
        set(value) { prefs.edit().putBoolean(KEY_AUTO_CONNECT_ON_BOOT, value).apply() }

    companion object {
        private const val KEY_RELAY_URL = "relay_url"
        private const val KEY_USE_PULLEY = "use_pulley"
        private const val KEY_RECORD_FRAMES = "record_frames"
        private const val KEY_FCM_TOKEN = "fcm_token"
        private const val KEY_FGS_DAY = "fgs_day"
        private const val KEY_FGS_ELAPSED_MS = "fgs_elapsed_ms"
        private const val KEY_PERMANENT_MODE = "permanent_mode"
        private const val KEY_PERMANENT_CHARGING_ONLY = "permanent_charging_only"
        private const val KEY_PERMANENT_TIMED_OUT_DAY = "permanent_timed_out_day"
        private const val KEY_AUTO_CONNECT_ON_BOOT = "auto_connect_on_boot"

        fun normalizeRelayUrl(raw: String): String = raw.trim().trimEnd('/')

        fun isValidRelayUrl(raw: String): Boolean {
            val normalized = normalizeRelayUrl(raw)
            if (normalized.isEmpty() || normalized.any { it.isWhitespace() }) return false
            val uri = runCatching { java.net.URI(normalized) }.getOrNull() ?: return false
            val scheme = uri.scheme?.lowercase() ?: return false
            val host = uri.host?.lowercase() ?: return false
            if (host.isEmpty() || uri.rawUserInfo != null || uri.rawQuery != null || uri.rawFragment != null) {
                return false
            }
            return when (scheme) {
                "https" -> true
                "http" -> host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]"
                else -> false
            }
        }
    }
}
