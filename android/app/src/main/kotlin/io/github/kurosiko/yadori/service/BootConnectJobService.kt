package io.github.kurosiko.yadori.service

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.BatteryManager
import android.util.Log
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.YadoriApp
import io.github.kurosiko.yadori.core.BootStartPolicy
import io.github.kurosiko.yadori.core.PermanentModePolicy
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiConnectReason

/**
 * Fallback boot connector scheduled via [JobScheduler] when direct FGS launch from
 * `BOOT_COMPLETED` is disallowed (e.g., Play flavor on Android 15+ or OEM restrictions).
 *
 * Security invariant: never logs FCM tokens, credentials, or secrets.
 */
class BootConnectJobService : JobService() {
    private val jobScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var activeJob: Job? = null

    @Volatile
    private var completed = false

    override fun onStartJob(params: JobParameters): Boolean {
        completed = false
        val container = (application as YadoriApp).container
        val prefs = container.preferences
        val bm = getSystemService(BatteryManager::class.java)
        val isCharging = bm?.isCharging ?: false
        val timedOutToday = prefs.permanentTimedOutDayEpoch == PermanentModePolicy.todayUtcEpoch()
        val relayUrl = prefs.relayUrl
        val shouldRun = BootStartPolicy.shouldAutoConnectOnBoot(
            relayUrlBlank = relayUrl.isBlank(),
            autoConnectOnBoot = prefs.autoConnectOnBoot,
            permanentMode = prefs.permanentMode,
            chargingOnly = prefs.permanentChargingOnly,
            isCharging = isCharging,
            isGithubFlavor = BuildConfig.IS_GITHUB_FLAVOR,
            timedOutToday = timedOutToday,
        )
        if (!shouldRun) {
            completed = true
            jobFinished(params, false)
            return false
        }

        val fcmToken = prefs.fcmToken
        activeJob = jobScope.launch {
            var reschedule = false
            try {
                container.awaitInitialized()
                val started = container.tunnelCoordinator.connectIfNeeded(
                    relayUrl = relayUrl,
                    reason = FfiConnectReason.STARTUP,
                    fcmToken = fcmToken,
                )
                if (started) {
                    var waitedMs = 0L
                    while (waitedMs < CONNECT_WAIT_TIMEOUT_MS) {
                        if (container.coreClient.status().tunnelState == "connected") {
                            delay(CATALOG_FLUSH_DELAY_MS)
                            break
                        }
                        delay(POLL_INTERVAL_MS)
                        waitedMs += POLL_INTERVAL_MS
                    }
                    if (!TunnelService.isRunning) {
                        container.tunnelCoordinator.disconnectAsync(container.appScope)
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (err: Throwable) {
                Log.w(TAG, "boot connect job failed: ${err.javaClass.simpleName}")
                reschedule = true
            } finally {
                if (!reschedule) {
                    completed = true
                }
                jobFinished(params, reschedule)
            }
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        activeJob?.cancel()
        return !completed
    }

    override fun onDestroy() {
        jobScope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "YadoriApp"
        const val JOB_ID = 4102
        private const val CONNECT_WAIT_TIMEOUT_MS = 15_000L
        private const val POLL_INTERVAL_MS = 250L
        private const val CATALOG_FLUSH_DELAY_MS = 1_000L
        private const val INITIAL_BACKOFF_MS = 10_000L

        fun schedule(context: Context): Boolean {
            val scheduler = context.getSystemService(JobScheduler::class.java) ?: return false
            val info = JobInfo.Builder(
                JOB_ID,
                ComponentName(context, BootConnectJobService::class.java),
            )
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setBackoffCriteria(INITIAL_BACKOFF_MS, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                .build()
            val result = scheduler.schedule(info)
            val ok = result == JobScheduler.RESULT_SUCCESS
            if (!ok) {
                Log.w(TAG, "failed to schedule BootConnectJobService")
            }
            return ok
        }
    }
}
