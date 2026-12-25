package io.github.kurosiko.yadori.service

import android.app.ForegroundServiceStartNotAllowedException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.BatteryManager
import android.os.Build
import android.util.Log
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.YadoriApp
import io.github.kurosiko.yadori.core.BootStartPolicy
import io.github.kurosiko.yadori.core.BootStartStrategy
import io.github.kurosiko.yadori.core.PermanentModePolicy

/**
 * Starts [TunnelService] or schedules [BootConnectJobService] after reboot when
 * boot auto-connect or permanent mode is enabled (ADR-0011, F-24).
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != Intent.ACTION_BOOT_COMPLETED) return
        val container = (context.applicationContext as YadoriApp).container
        val prefs = container.preferences

        val bm = context.getSystemService(BatteryManager::class.java)
        val isCharging = bm?.isCharging ?: false
        val timedOutToday = prefs.permanentTimedOutDayEpoch == PermanentModePolicy.todayUtcEpoch()
        val strategy = BootStartPolicy.resolve(
            relayUrlBlank = prefs.relayUrl.isBlank(),
            autoConnectOnBoot = prefs.autoConnectOnBoot,
            permanentMode = prefs.permanentMode,
            chargingOnly = prefs.permanentChargingOnly,
            isCharging = isCharging,
            isGithubFlavor = BuildConfig.IS_GITHUB_FLAVOR,
            timedOutToday = timedOutToday,
            sdkInt = Build.VERSION.SDK_INT,
        )
        when (strategy) {
            BootStartStrategy.SKIP -> return
            BootStartStrategy.JOB_FALLBACK -> {
                Log.i(TAG, "scheduling boot connect job fallback")
                BootConnectJobService.schedule(context)
                return
            }
            BootStartStrategy.FGS_SPECIAL_USE,
            BootStartStrategy.FGS_DATA_SYNC,
            -> Unit
        }

        val serviceIntent = Intent(context, TunnelService::class.java)
            .setAction(TunnelService.ACTION_BOOT_CONNECT)
        try {
            context.startForegroundService(serviceIntent)
        } catch (e: IllegalStateException) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                e is ForegroundServiceStartNotAllowedException
            ) {
                Log.w(TAG, "boot start denied by OS background restriction; falling back to job")
            } else {
                Log.w(TAG, "boot start failed: ${e.javaClass.simpleName}; falling back to job")
            }
            BootConnectJobService.schedule(context)
        } catch (e: SecurityException) {
            Log.w(TAG, "boot start denied by security policy: ${e.javaClass.simpleName}; falling back to job")
            BootConnectJobService.schedule(context)
        }
    }

    companion object {
        private const val TAG = "YadoriApp"
    }
}
