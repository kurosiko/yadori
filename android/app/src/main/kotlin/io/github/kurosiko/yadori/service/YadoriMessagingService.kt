package io.github.kurosiko.yadori.service

import android.app.ForegroundServiceStartNotAllowedException
import android.content.Intent
import android.os.Build
import android.util.Log
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import io.github.kurosiko.yadori.YadoriApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Receives high-priority FCM wake pushes (`{ t: "wake", rid }`).
 * Logs only delivery metadata (never tokens, request payloads, or secrets).
 */
class YadoriMessagingService : FirebaseMessagingService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) {
        val container = (application as YadoriApp).container
        container.preferences.fcmToken = token
        scope.launch {
            runCatching { container.coreClient.updateFcmToken(token) }
                .onFailure { Log.i(TAG, "FCM token refresh deferred until registration") }
        }
    }

    override fun onMessageReceived(message: RemoteMessage) {
        val data = message.data
        if (data["t"] != "wake") return
        val rid = data["rid"] ?: return
        Log.i(
            TAG,
            "wake received rid=$rid priority=${message.priority} originalPriority=${message.originalPriority}",
        )
        if (message.priority != RemoteMessage.PRIORITY_HIGH) {
            Log.w(TAG, "wake push downgraded from high priority")
        }
        try {
            startForegroundService(
                Intent(this, TunnelService::class.java).setAction(TunnelService.ACTION_CONNECT),
            )
        } catch (e: IllegalStateException) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                e is ForegroundServiceStartNotAllowedException
            ) {
                Log.w(TAG, "background FGS start denied on wake")
                return
            }
            throw e
        }
        val container = (application as YadoriApp).container
        scope.launch {
            runCatching { container.coreClient.onPush(data) }
                .onFailure { err -> Log.w(TAG, "onPush failed: ${err.javaClass.simpleName}") }
        }
    }

    companion object {
        private const val TAG = "YadoriApp"
    }
}
