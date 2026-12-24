package io.github.kurosiko.yadori.core

import io.github.kurosiko.yadori.data.YadoriCoreClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiConnectReason

/**
 * Coordinates tunnel connections, FCM wakes, and graceful shutdowns across components
 * so `TunnelService`, `YadoriMessagingService`, and UI actions do not race.
 *
 * Security invariant: never logs FCM tokens, payloads, or secrets.
 */
class TunnelCoordinator(
    private val clientProvider: () -> YadoriCoreClient,
    private val debugLog: DebugLogBuffer? = null,
) {
    suspend fun connectIfNeeded(
        relayUrl: String,
        reason: FfiConnectReason,
        fcmToken: String?,
    ): Boolean {
        val normalizedUrl = relayUrl.trim()
        if (normalizedUrl.isBlank()) return false
        val client = clientProvider()
        val status = client.status()
        val alreadyActiveForSameRelay =
            (status.tunnelState == "connected" || status.tunnelState == "connecting") &&
                status.relayUrl?.trim() == normalizedUrl
        if (!alreadyActiveForSameRelay) {
            client.connectTunnel(normalizedUrl, reason)
            debugLog?.append("tunnel", "I", "tunnel connect requested reason=$reason")
        }
        syncFcmToken(client, fcmToken)
        return true
    }

    suspend fun handleWake(
        data: Map<String, String>,
        fallbackRelayUrl: String,
        fcmToken: String?,
    ): Boolean {
        val client = clientProvider()
        val wakeOk = runCatching {
            client.onPush(data)
        }.onFailure { err ->
            debugLog?.append("tunnel", "W", "onPush failed: ${err.javaClass.simpleName}; attempting fallback connect")
        }.isSuccess

        if (!wakeOk) {
            val normalizedFallback = fallbackRelayUrl.trim()
            if (normalizedFallback.isBlank()) return false
            val connected = runCatching {
                client.connectTunnel(normalizedFallback, FfiConnectReason.PUSH_WAKE)
            }.onFailure { err ->
                debugLog?.append("tunnel", "W", "fallback wake connect failed: ${err.javaClass.simpleName}")
            }.isSuccess
            if (!connected) return false
        }

        syncFcmToken(client, fcmToken)
        return true
    }

    /**
     * Runs `disconnectTunnel()` on a scope that outlives `TunnelService` so teardown
     * completes even when `onDestroy()` / `onTimeout()` immediately cancels `serviceScope` (N-02).
     */
    fun disconnectAsync(appScope: CoroutineScope) {
        appScope.launch {
            runCatching {
                clientProvider().disconnectTunnel()
            }.onFailure { err ->
                debugLog?.append("tunnel", "W", "tunnel disconnect failed: ${err.javaClass.simpleName}")
            }
        }
    }

    private suspend fun syncFcmToken(client: YadoriCoreClient, fcmToken: String?) {
        val token = fcmToken?.takeIf { it.isNotBlank() } ?: return
        runCatching {
            client.updateFcmToken(token)
        }.onFailure { err ->
            debugLog?.append("tunnel", "W", "FCM token sync deferred: ${err.javaClass.simpleName}")
        }
    }
}
