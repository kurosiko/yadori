package io.github.kurosiko.yadori.service

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import io.github.kurosiko.yadori.MainActivity
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.ui.ConsentActivity
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiNotification

class NotificationHelper(private val context: Context) : NotificationSink {
    private val manager: NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    init {
        ensureChannels()
    }

    private fun ensureChannels() {
        val channels = listOf(
            NotificationChannel(
                CHANNEL_TUNNEL,
                context.getString(R.string.notif_channel_tunnel),
                NotificationManager.IMPORTANCE_LOW,
            ),
            NotificationChannel(
                CHANNEL_APPROVALS,
                context.getString(R.string.notif_channel_approvals),
                NotificationManager.IMPORTANCE_HIGH,
            ),
            NotificationChannel(
                CHANNEL_CONSENTS,
                context.getString(R.string.notif_channel_consents),
                NotificationManager.IMPORTANCE_HIGH,
            ),
            NotificationChannel(
                CHANNEL_PLUGINS,
                context.getString(R.string.notif_channel_plugins),
                NotificationManager.IMPORTANCE_DEFAULT,
            ),
        )
        manager.createNotificationChannels(channels)
    }

    private fun canPostNotifications(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.POST_NOTIFICATIONS,
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun buildTunnelNotification(text: String): Notification {
        val openIntent = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Notification.Builder(context, CHANNEL_TUNNEL)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(context.getString(R.string.notif_tunnel_title))
            .setContentText(text)
            .setContentIntent(openIntent)
            .setOngoing(true)
            .build()
    }

    override fun showPluginNotification(notification: FfiNotification) {
        if (!canPostNotifications()) return
        val id = PLUGIN_NOTIF_BASE_ID + (notification.title.hashCode() and 0x0FFF)
        val built = Notification.Builder(context, CHANNEL_PLUGINS)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle(notification.title)
            .setContentText(notification.body)
            .setAutoCancel(true)
            .build()
        manager.notify(id, built)
    }

    override fun showApprovalNotification(req: FfiApprovalRequest) {
        if (!canPostNotifications()) return
        val notifId = approvalNotificationId(req.id)

        fun action(code: Int, labelRes: Int, actionStr: String): Notification.Action {
            val intent = Intent(context, ApprovalReceiver::class.java).apply {
                action = actionStr
                putExtra(ApprovalReceiver.EXTRA_APPROVAL_ID, req.id)
                putExtra(ApprovalReceiver.EXTRA_NOTIFICATION_ID, notifId)
            }
            val pi = PendingIntent.getBroadcast(
                context,
                (req.id.hashCode() shl 2) + code,
                intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            return Notification.Action.Builder(null, context.getString(labelRes), pi).build()
        }

        val openMainPi = PendingIntent.getActivity(
            context,
            req.id.hashCode() shl 2,
            Intent(context, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        val built = Notification.Builder(context, CHANNEL_APPROVALS)
            .setSmallIcon(android.R.drawable.ic_dialog_alert)
            .setContentTitle(context.getString(R.string.notif_approval_title, req.pluginId, req.tool))
            .setContentText(context.getString(R.string.notif_approval_body, req.clientId))
            .setContentIntent(openMainPi)
            .addAction(action(1, R.string.action_allow_once, ApprovalReceiver.ACTION_ALLOW_ONCE))
            .addAction(action(2, R.string.action_allow_hour, ApprovalReceiver.ACTION_ALLOW_HOUR))
            .addAction(action(3, R.string.action_deny, ApprovalReceiver.ACTION_DENY))
            .setTimeoutAfter(req.timeoutSecs.toLong() * 1000L)
            .setAutoCancel(true)
            .build()
        manager.notify(notifId, built)
    }

    override fun cancelApprovalNotification(approvalId: String) {
        manager.cancel(approvalNotificationId(approvalId))
    }

    override fun showConsentNotification(req: FfiConsentRequest) {
        if (!canPostNotifications()) return
        val notifId = CONSENT_NOTIF_BASE_ID + (req.id.hashCode() and 0x0FFF)
        val openConsent = PendingIntent.getActivity(
            context,
            req.id.hashCode(),
            Intent(context, ConsentActivity::class.java).apply {
                putExtra(ConsentActivity.EXTRA_CONSENT_ID, req.id)
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val built = Notification.Builder(context, CHANNEL_CONSENTS)
            .setSmallIcon(android.R.drawable.ic_lock_lock)
            .setContentTitle(context.getString(R.string.notif_consent_title, req.matchCode))
            .setContentText(
                context.getString(
                    R.string.notif_consent_body,
                    req.clientName ?: req.clientId,
                    req.profileSlug,
                ),
            )
            .setContentIntent(openConsent)
            .setAutoCancel(true)
            .build()
        manager.notify(notifId, built)
    }

    fun cancel(notificationId: Int) {
        manager.cancel(notificationId)
    }

    companion object {
        const val CHANNEL_TUNNEL = "tunnel"
        const val CHANNEL_APPROVALS = "approvals"
        const val CHANNEL_CONSENTS = "consents"
        const val CHANNEL_PLUGINS = "plugins"
        const val TUNNEL_NOTIF_ID = 1001
        private const val PLUGIN_NOTIF_BASE_ID = 2000
        private const val APPROVAL_NOTIF_BASE_ID = 3000
        private const val CONSENT_NOTIF_BASE_ID = 4000

        fun approvalNotificationId(approvalId: String): Int =
            APPROVAL_NOTIF_BASE_ID + (approvalId.hashCode() and 0x0FFF)
    }
}
