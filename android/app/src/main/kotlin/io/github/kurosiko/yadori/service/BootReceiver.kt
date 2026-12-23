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
import io.github.kurosiko.yadori.core.EffectiveFgsMode
import io.github.kurosiko.yadori.core.PermanentModePolicy

/**
 * Restarts [TunnelService] after reboot only when the user opted into permanent mode (F-24).
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != Intent.ACTION_BOOT_COMPLETED) return
        val container = (context.applicationContext as YadoriApp).container
        val prefs = container.preferences
        if (prefs.relayUrl.isBlank()) return

        val bm = context.getSystemService(BatteryManager::class.java)
        val isCharging = bm?.isCharging ?: false
        val timedOutToday = prefs.permanentTimedOutDayEpoch == PermanentModePolicy.todayUtcEpoch()
        val mode = PermanentModePolicy.resolve(
            permanentMode = prefs.permanentMode,
            chargingOnly = prefs.permanentChargingOnly,
            isCharging = isCharging,
            isGithubFlavor = BuildConfig.IS_GITHUB_FLAVOR,
            timedOutToday = timedOutToday,
        )
        if (mode == EffectiveFgsMode.ON_DEMAND_DATA_SYNC) return

        val serviceIntent = Intent(context, TunnelService::class.java)
            .setAction(TunnelService.ACTION_CONNECT)
        try {
            context.startForegroundService(serviceIntent)
        } catch (e: IllegalStateException) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                e is ForegroundServiceStartNotAllowedException
            ) {
                Log.w(TAG, "boot start denied by OS background restriction")
            } else {
                Log.w(TAG, "boot start failed: ${e.javaClass.simpleName}")
            }
        } catch (e: SecurityException) {
            Log.w(TAG, "boot start denied by security policy: ${e.javaClass.simpleName}")
        }
    }

    companion object {
        private const val TAG = "YadoriApp"
    }
}
