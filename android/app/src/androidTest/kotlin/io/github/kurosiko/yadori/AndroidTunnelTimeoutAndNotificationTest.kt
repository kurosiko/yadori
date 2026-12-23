package io.github.kurosiko.yadori

import android.Manifest
import android.app.NotificationManager
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import io.github.kurosiko.yadori.core.PermanentModePolicy
import io.github.kurosiko.yadori.service.NotificationHelper
import io.github.kurosiko.yadori.service.TunnelService
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalRequest

class AndroidTunnelTimeoutAndNotificationTest {
    private fun grantPostNotifications(packageName: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            InstrumentationRegistry.getInstrumentation().uiAutomation.grantRuntimePermission(
                packageName,
                Manifest.permission.POST_NOTIFICATIONS,
            )
        }
    }

    private fun waitUntil(timeoutMs: Long, intervalMs: Long = 100L, predicate: () -> Boolean): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return true
            Thread.sleep(intervalMs)
        }
        return predicate()
    }

    @Test
    fun tunnelServiceHandlesDataSyncTimeoutWithoutCrashAndRecordsQuota() {
        val args = InstrumentationRegistry.getArguments()
        Assume.assumeTrue(
            "Skipping without yadori.testOnTimeout=true",
            args.getString("yadori.testOnTimeout") == "true",
        )
        val testPermanent = args.getString("yadori.testPermanentMode") == "true"

        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        grantPostNotifications(context.packageName)

        val app = context.applicationContext as YadoriApp
        val container = app.container
        val prefs = container.preferences

        prefs.fgsDayEpoch = -1L
        prefs.fgsElapsedMs = 0L
        prefs.permanentMode = testPermanent
        prefs.permanentChargingOnly = false
        prefs.permanentTimedOutDayEpoch = -1L
        prefs.relayUrl = ""

        val activity = instrumentation.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        try {
            val startIntent = Intent(context, TunnelService::class.java).setAction(TunnelService.ACTION_CONNECT)
            context.startForegroundService(startIntent)
            assertTrue("TunnelService did not start within 5s", waitUntil(5_000L) { TunnelService.isRunning })
            assertTrue("TunnelService did not stop on timeout within 25s", waitUntil(25_000L) { !TunnelService.isRunning })

            val elapsedMs = container.quotaTracker.todayElapsedMs()
            val todayEpoch = PermanentModePolicy.todayUtcEpoch()
            assertFalse(TunnelService.isRunning)
            assertTrue("Expected elapsedMs >= 8000, got $elapsedMs", elapsedMs >= 8_000L)
            assertTrue("Expected prefs.fgsElapsedMs >= 8000, got ${prefs.fgsElapsedMs}", prefs.fgsElapsedMs >= 8_000L)
            assertEquals(todayEpoch, prefs.fgsDayEpoch)
            if (testPermanent && !BuildConfig.IS_GITHUB_FLAVOR) {
                assertEquals(todayEpoch, prefs.permanentTimedOutDayEpoch)
            }
            Log.i(
                TAG,
                "onTimeout verified flavor_github=${BuildConfig.IS_GITHUB_FLAVOR} permanent=$testPermanent elapsed_ms=$elapsedMs timed_out_day=${prefs.permanentTimedOutDayEpoch}",
            )
        } finally {
            instrumentation.runOnMainSync {
                activity.finish()
            }
            context.stopService(Intent(context, TunnelService::class.java))
        }
    }

    @Test
    fun approvalNotificationPostsRealActionsAndBroadcastResolvesPendingApproval() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        grantPostNotifications(context.packageName)

        val app = context.applicationContext as YadoriApp
        val container = app.container
        val notificationManager = context.getSystemService(NotificationManager::class.java)

        val req = FfiApprovalRequest(
            id = "apr-notif-test-1",
            requestId = "req-notif-test-1",
            clientId = "test-client",
            profileId = "default",
            pluginId = "hello",
            tool = "greet",
            reason = "ask",
            timeoutSecs = 30u,
        )
        val notifId = NotificationHelper.approvalNotificationId(req.id)

        try {
            container.platformBridge.requestApproval(req)
            assertTrue(
                "Approval notification did not appear",
                waitUntil(3_000L) { notificationManager.activeNotifications.any { it.id == notifId } },
            )
            val posted = notificationManager.activeNotifications.firstOrNull { it.id == notifId }
            assertNotNull(posted)
            assertEquals(3, posted!!.notification.actions.size)

            container.notifications.cancelApprovalNotification(req.id)
            assertTrue(
                "Approval notification was not cancelled",
                waitUntil(3_000L) { notificationManager.activeNotifications.none { it.id == notifId } },
            )

            container.platformBridge.requestApproval(req)
            assertTrue(
                "Re-posted approval notification did not appear",
                waitUntil(3_000L) { notificationManager.activeNotifications.any { it.id == notifId } },
            )
            val reposted = notificationManager.activeNotifications.first { it.id == notifId }
            assertEquals(3, reposted.notification.actions.size)
            reposted.notification.actions[0].actionIntent.send()

            assertTrue(
                "Approval action broadcast did not clear notification",
                waitUntil(5_000L) { notificationManager.activeNotifications.none { it.id == notifId } },
            )
            assertTrue(
                "Approval action broadcast did not clear pending approval",
                waitUntil(5_000L) { container.platformBridge.pendingApprovals.value.none { it.id == req.id } },
            )
            Log.i(TAG, "approval notification actions and broadcast resolution verified")
        } finally {
            container.platformBridge.clearPendingApproval(req.id)
        }
    }

    companion object {
        private const val TAG = "YadoriTest"
    }
}
