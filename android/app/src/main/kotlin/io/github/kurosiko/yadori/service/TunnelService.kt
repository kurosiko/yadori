package io.github.kurosiko.yadori.service

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.YadoriApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiConnectReason

/**
 * On-demand `dataSync` foreground service managing the relay WebSocket tunnel lifecycle.
 * Handles background start denial (`ForegroundServiceStartNotAllowedException`), 120 s idle
 * shutdown, and Android 15+ `onTimeout` safely without crashing (per S2 & ADR-0006).
 */
class TunnelService : Service() {
    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val handler = Handler(Looper.getMainLooper())
    private var startedElapsedMs = 0L
    private var sessionRecorded = false
    private val idleStopRunnable = Runnable {
        Log.i(TAG, "idle timeout reached; stopping tunnel service")
        stopSelf()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val container = (application as YadoriApp).container
        if (startedElapsedMs == 0L) {
            try {
                val notification = container.notifications.buildTunnelNotification(
                    getString(R.string.notif_tunnel_waiting),
                )
                startForeground(
                    NotificationHelper.TUNNEL_NOTIF_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                )
                startedElapsedMs = SystemClock.elapsedRealtime()
                sessionRecorded = false
            } catch (e: IllegalStateException) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                    e is ForegroundServiceStartNotAllowedException
                ) {
                    Log.w(TAG, "foreground promotion denied; stopping cleanly")
                    stopSelf(startId)
                    return START_NOT_STICKY
                }
                throw e
            }
        }

        val action = intent?.action ?: ACTION_CONNECT
        if (action == ACTION_DISCONNECT) {
            stopSelf(startId)
            return START_NOT_STICKY
        }

        resetIdleTimer()
        val relayUrl = container.preferences.relayUrl
        if (relayUrl.isNotBlank()) {
            serviceScope.launch {
                runCatching {
                    container.coreClient.connectTunnel(relayUrl, FfiConnectReason.USER)
                }.onFailure { err ->
                    Log.w(TAG, "tunnel connect failed: ${err.javaClass.simpleName}")
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun resetIdleTimer() {
        handler.removeCallbacks(idleStopRunnable)
        handler.postDelayed(idleStopRunnable, IDLE_TIMEOUT_MS)
    }

    private fun recordElapsedOnce() {
        if (startedElapsedMs > 0L && !sessionRecorded) {
            sessionRecorded = true
            val elapsed = SystemClock.elapsedRealtime() - startedElapsedMs
            (application as YadoriApp).container.quotaTracker.recordSession(elapsed)
        }
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "dataSync timeout reached for startId=$startId type=$fgsType")
        recordElapsedOnce()
        serviceScope.launch {
            runCatching { (application as YadoriApp).container.coreClient.disconnectTunnel() }
        }
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        handler.removeCallbacks(idleStopRunnable)
        recordElapsedOnce()
        val client = (application as YadoriApp).container.coreClient
        serviceScope.launch {
            runCatching { client.disconnectTunnel() }
        }
        serviceScope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val TAG = "YadoriApp"
        const val IDLE_TIMEOUT_MS = 120_000L
        const val ACTION_CONNECT = "io.github.kurosiko.yadori.action.CONNECT"
        const val ACTION_DISCONNECT = "io.github.kurosiko.yadori.action.DISCONNECT"
    }
}
