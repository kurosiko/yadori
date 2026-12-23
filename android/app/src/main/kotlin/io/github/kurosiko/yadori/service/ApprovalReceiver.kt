package io.github.kurosiko.yadori.service

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import io.github.kurosiko.yadori.YadoriApp
import uniffi.yadori_ffi.FfiApprovalDecision

class ApprovalReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val approvalId = intent.getStringExtra(EXTRA_APPROVAL_ID) ?: return
        val notificationId = intent.getIntExtra(EXTRA_NOTIFICATION_ID, -1)
        val decision = when (intent.action) {
            ACTION_ALLOW_ONCE -> FfiApprovalDecision.ALLOW_ONCE
            ACTION_ALLOW_HOUR -> FfiApprovalDecision.ALLOW_FOR_HOUR
            ACTION_DENY -> FfiApprovalDecision.DENY
            else -> return
        }
        val container = (context.applicationContext as YadoriApp).container
        container.coreClient.resolveApproval(approvalId, decision)
        container.platformBridge.clearPendingApproval(approvalId)
        if (notificationId >= 0) {
            container.notifications.cancel(notificationId)
        }
    }

    companion object {
        const val ACTION_ALLOW_ONCE = "io.github.kurosiko.yadori.APPROVE_ONCE"
        const val ACTION_ALLOW_HOUR = "io.github.kurosiko.yadori.APPROVE_HOUR"
        const val ACTION_DENY = "io.github.kurosiko.yadori.APPROVE_DENY"
        const val EXTRA_APPROVAL_ID = "approval_id"
        const val EXTRA_NOTIFICATION_ID = "notification_id"
    }
}
