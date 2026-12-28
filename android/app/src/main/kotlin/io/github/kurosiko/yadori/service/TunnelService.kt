package io.github.kurosiko.yadori.service

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.YadoriApp
import io.github.kurosiko.yadori.core.EffectiveFgsMode
import io.github.kurosiko.yadori.core.PermanentModePolicy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiConnectReason

/**
 * Manages the relay WebSocket tunnel lifecycle.
 * - Default on-demand mode uses `dataSync` with a 120 s idle shutdown (ADR-0006, N-02).
 * - Optional permanent mode (F-24) uses `specialUse` on the GitHub flavor and `dataSync`
 *   with daily fallback to on-demand on `onTimeout` on the Play flavor (§7.11).
 */
class TunnelService : Service() {
    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val handler = Handler(Looper.getMainLooper())
    private var startedElapsedMs = 0L
    private var activeFgsType = ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
    private var sessionRecorded = false
    private var eventsJobStarted = false
    @Volatile
    private var lastIsPermanent = false
    private val idleStopRunnable = Runnable {
        Log.i(TAG, "idle timeout reached; stopping tunnel service")
        stopSelf()
    }

    override fun onCreate() {
        super.onCreate()
        isRunning = true
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val container = (application as YadoriApp).container
        val prefs = container.preferences
        val bm = getSystemService(BatteryManager::class.java)
        val isCharging = bm?.isCharging ?: false
        val timedOutToday = prefs.permanentTimedOutDayEpoch == PermanentModePolicy.todayUtcEpoch()
        val effectiveMode = PermanentModePolicy.resolve(
            permanentMode = prefs.permanentMode,
            chargingOnly = prefs.permanentChargingOnly,
            isCharging = isCharging,
            isGithubFlavor = BuildConfig.IS_GITHUB_FLAVOR,
            timedOutToday = timedOutToday,
        )
        val isPermanent = effectiveMode != EffectiveFgsMode.ON_DEMAND_DATA_SYNC
        lastIsPermanent = isPermanent
        val action = intent?.action ?: ACTION_CONNECT
        if (action == ACTION_DISCONNECT) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (action == ACTION_REFRESH_MODE && startedElapsedMs == 0L && !isPermanent) {
            stopSelf(startId)
            return START_NOT_STICKY
        }

        val fgsType = if (
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE &&
            (effectiveMode == EffectiveFgsMode.PERMANENT_SPECIAL_USE ||
                (action == ACTION_BOOT_CONNECT && BuildConfig.IS_GITHUB_FLAVOR))
        ) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        } else {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
        }

        if (startedElapsedMs == 0L || activeFgsType != fgsType) {
            try {
                val label = if (isPermanent) {
                    getString(R.string.notif_tunnel_permanent)
                } else {
                    getString(R.string.notif_tunnel_waiting)
                }
                val notification = container.notifications.buildTunnelNotification(label)
                startForeground(NotificationHelper.TUNNEL_NOTIF_ID, notification, fgsType)
                if (startedElapsedMs == 0L) {
                    startedElapsedMs = SystemClock.elapsedRealtime()
                    sessionRecorded = false
                }
                activeFgsType = fgsType
            } catch (e: IllegalStateException) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                    e is ForegroundServiceStartNotAllowedException
                ) {
                    Log.w(TAG, "foreground promotion denied; stopping cleanly")
                    if (action == ACTION_BOOT_CONNECT) {
                        BootConnectJobService.schedule(this)
                    }
                    stopSelf(startId)
                    return START_NOT_STICKY
                }
                throw e
            }
        }

        if (!eventsJobStarted) {
            eventsJobStarted = true
            serviceScope.launch {
                container.platformBridge.events.collect {
                    handler.post {
                        if (!lastIsPermanent) {
                            resetIdleTimer()
                        }
                    }
                }
            }
        }

        if (isPermanent) {
            handler.removeCallbacks(idleStopRunnable)
        } else {
            resetIdleTimer()
        }

        val relayUrl = prefs.relayUrl
        val fcmToken = prefs.fcmToken
        when (action) {
            ACTION_WAKE -> {
                val rid = intent?.getStringExtra(EXTRA_WAKE_RID).orEmpty()
                serviceScope.launch {
                    runCatching {
                        container.awaitInitialized()
                        if (rid.isNotBlank()) {
                            container.tunnelCoordinator.handleWake(
                                data = mapOf("t" to "wake", "rid" to rid),
                                fallbackRelayUrl = relayUrl,
                                fcmToken = fcmToken,
                            )
                        } else {
                            container.tunnelCoordinator.connectIfNeeded(
                                relayUrl = relayUrl,
                                reason = FfiConnectReason.PUSH_WAKE,
                                fcmToken = fcmToken,
                            )
                        }
                    }.onFailure { err ->
                        Log.w(TAG, "wake tunnel handling failed: ${err.javaClass.simpleName}")
                    }
                }
            }
            ACTION_BOOT_CONNECT -> {
                if (relayUrl.isNotBlank()) {
                    serviceScope.launch {
                        runCatching {
                            container.awaitInitialized()
                            container.tunnelCoordinator.connectWithRetry(
                                relayUrl = relayUrl,
                                reason = FfiConnectReason.STARTUP,
                                fcmToken = fcmToken,
                            )
                        }.onFailure { err ->
                            Log.w(TAG, "boot tunnel connect failed: ${err.javaClass.simpleName}")
                        }
                    }
                }
            }
            ACTION_CONNECT, ACTION_REFRESH_MODE -> {
                if (relayUrl.isNotBlank()) {
                    serviceScope.launch {
                        runCatching {
                            container.awaitInitialized()
                            container.tunnelCoordinator.connectIfNeeded(
                                relayUrl = relayUrl,
                                reason = FfiConnectReason.USER,
                                fcmToken = fcmToken,
                            )
                        }.onFailure { err ->
                            Log.w(TAG, "tunnel connect failed: ${err.javaClass.simpleName}")
                        }
                    }
                }
            }
        }
        return if (isPermanent) START_STICKY else START_NOT_STICKY
    }

    private fun resetIdleTimer() {
        handler.removeCallbacks(idleStopRunnable)
        handler.postDelayed(idleStopRunnable, IDLE_TIMEOUT_MS)
    }

    private fun recordElapsedOnce() {
        if (startedElapsedMs > 0L && !sessionRecorded && activeFgsType == ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC) {
            sessionRecorded = true
            val elapsed = SystemClock.elapsedRealtime() - startedElapsedMs
            (application as YadoriApp).container.quotaTracker.recordSession(elapsed)
        }
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "dataSync timeout reached for startId=$startId type=$fgsType")
        recordElapsedOnce()
        val container = (application as YadoriApp).container
        val prefs = container.preferences
        if (!BuildConfig.IS_GITHUB_FLAVOR && prefs.permanentMode) {
            // Play flavor falls back to on-demand mode for the rest of the UTC day (§7.11).
            prefs.permanentTimedOutDayEpoch = PermanentModePolicy.todayUtcEpoch()
        }
        container.tunnelCoordinator.disconnectAsync(container.appScope)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        isRunning = false
        handler.removeCallbacks(idleStopRunnable)
        recordElapsedOnce()
        val container = (application as YadoriApp).container
        container.tunnelCoordinator.disconnectAsync(container.appScope)
        serviceScope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val TAG = "YadoriApp"
        const val IDLE_TIMEOUT_MS = 120_000L
        const val ACTION_CONNECT = "io.github.kurosiko.yadori.action.CONNECT"
        const val ACTION_BOOT_CONNECT = "io.github.kurosiko.yadori.action.BOOT_CONNECT"
        const val ACTION_DISCONNECT = "io.github.kurosiko.yadori.action.DISCONNECT"
        const val ACTION_WAKE = "io.github.kurosiko.yadori.action.WAKE"
        const val ACTION_REFRESH_MODE = "io.github.kurosiko.yadori.action.REFRESH_MODE"
        const val EXTRA_WAKE_RID = "wake_rid"

        @Volatile
        var isRunning: Boolean = false
            private set
    }
}
