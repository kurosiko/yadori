package io.github.kurosiko.yadori.core

import io.github.kurosiko.yadori.security.KeystoreCrypto
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreEvent
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPlatform

interface NotificationSink {
    fun showPluginNotification(notification: FfiNotification)
    fun showApprovalNotification(req: FfiApprovalRequest)
    fun cancelApprovalNotification(approvalId: String) {}
    fun showConsentNotification(req: FfiConsentRequest)
}

/**
 * Kotlin implementation of the UniFFI `FfiPlatform` callback trait.
 * Bridges Rust core crypto calls to Keystore and exposes async requests/events as Flows.
 */
class PlatformBridge(
    private val crypto: KeystoreCrypto,
    private val notifications: NotificationSink,
    private val scope: CoroutineScope? = null,
    private val debugLog: DebugLogBuffer? = null,
) : FfiPlatform {
    private val _pendingApprovals = MutableStateFlow<List<FfiApprovalRequest>>(emptyList())
    val pendingApprovals: StateFlow<List<FfiApprovalRequest>> = _pendingApprovals.asStateFlow()

    private val _pendingConsents = MutableStateFlow<List<FfiConsentRequest>>(emptyList())
    val pendingConsents: StateFlow<List<FfiConsentRequest>> = _pendingConsents.asStateFlow()

    private val _events = MutableSharedFlow<FfiCoreEvent>(extraBufferCapacity = 64)
    val events: SharedFlow<FfiCoreEvent> = _events.asSharedFlow()

    private val approvalTimersLock = Any()
    private val approvalTimers = HashMap<String, Job>()

    override fun devicePublicKey(): ByteArray = crypto.devicePublicKeySec1()

    override fun sign(data: ByteArray): ByteArray = crypto.sign(data)

    override fun seal(plaintext: ByteArray): ByteArray = crypto.seal(plaintext)

    override fun open(sealed: ByteArray): ByteArray = crypto.open(sealed)

    override fun notify(notification: FfiNotification) {
        debugLog?.append("notify", "I", "plugin notification: ${notification.title}")
        notifications.showPluginNotification(notification)
    }

    override fun requestApproval(req: FfiApprovalRequest) {
        _pendingApprovals.value = _pendingApprovals.value.filterNot { it.id == req.id } + req
        // Security invariant: never log tool arguments or secrets.
        debugLog?.append(
            "approval",
            "I",
            "approval requested id=${req.id} req=${req.requestId} plugin=${req.pluginId} tool=${req.tool} timeout=${req.timeoutSecs}s",
        )
        notifications.showApprovalNotification(req)
        scheduleApprovalTimeout(req)
    }

    override fun requestConsent(req: FfiConsentRequest) {
        _pendingConsents.value = _pendingConsents.value.filterNot { it.id == req.id } + req
        debugLog?.append(
            "consent",
            "I",
            "consent requested id=${req.id} client=${req.clientId} profile=${req.profileSlug} code=${req.matchCode}",
        )
        notifications.showConsentNotification(req)
    }

    override fun onEvent(ev: FfiCoreEvent) {
        debugLog?.append("core", "I", "event: $ev")
        _events.tryEmit(ev)
    }

    fun clearPendingApproval(id: String) {
        cancelApprovalTimer(id)
        _pendingApprovals.value = _pendingApprovals.value.filterNot { it.id == id }
        notifications.cancelApprovalNotification(id)
    }

    fun clearPendingConsent(id: String) {
        _pendingConsents.value = _pendingConsents.value.filterNot { it.id == id }
    }

    private fun scheduleApprovalTimeout(req: FfiApprovalRequest) {
        val coroutineScope = scope ?: return
        val timeoutMs = req.timeoutSecs.toLong().coerceAtLeast(0L) * 1000L
        val job = coroutineScope.launch {
            if (timeoutMs > 0L) {
                delay(timeoutMs)
            }
            val stillPending = _pendingApprovals.value.any { it.id == req.id }
            if (stillPending) {
                _pendingApprovals.value = _pendingApprovals.value.filterNot { it.id == req.id }
                notifications.cancelApprovalNotification(req.id)
                debugLog?.append("approval", "I", "approval timed out id=${req.id} req=${req.requestId}")
            }
            synchronized(approvalTimersLock) {
                approvalTimers.remove(req.id)
            }
        }
        synchronized(approvalTimersLock) {
            approvalTimers.remove(req.id)?.cancel()
            approvalTimers[req.id] = job
        }
    }

    private fun cancelApprovalTimer(id: String) {
        synchronized(approvalTimersLock) {
            approvalTimers.remove(id)?.cancel()
        }
    }
}
