package io.github.kurosiko.yadori.core

import io.github.kurosiko.yadori.security.KeystoreCrypto
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreEvent
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPlatform

interface NotificationSink {
    fun showPluginNotification(notification: FfiNotification)
    fun showApprovalNotification(req: FfiApprovalRequest)
    fun showConsentNotification(req: FfiConsentRequest)
}

/**
 * Kotlin implementation of the UniFFI `FfiPlatform` callback trait.
 * Bridges Rust core crypto calls to Keystore and exposes async requests/events as Flows.
 */
class PlatformBridge(
    private val crypto: KeystoreCrypto,
    private val notifications: NotificationSink,
) : FfiPlatform {
    private val _pendingApprovals = MutableStateFlow<List<FfiApprovalRequest>>(emptyList())
    val pendingApprovals: StateFlow<List<FfiApprovalRequest>> = _pendingApprovals.asStateFlow()

    private val _pendingConsents = MutableStateFlow<List<FfiConsentRequest>>(emptyList())
    val pendingConsents: StateFlow<List<FfiConsentRequest>> = _pendingConsents.asStateFlow()

    private val _events = MutableSharedFlow<FfiCoreEvent>(extraBufferCapacity = 64)
    val events: SharedFlow<FfiCoreEvent> = _events.asSharedFlow()

    override fun devicePublicKey(): ByteArray = crypto.devicePublicKeySec1()

    override fun sign(data: ByteArray): ByteArray = crypto.sign(data)

    override fun seal(plaintext: ByteArray): ByteArray = crypto.seal(plaintext)

    override fun open(sealed: ByteArray): ByteArray = crypto.open(sealed)

    override fun notify(notification: FfiNotification) {
        notifications.showPluginNotification(notification)
    }

    override fun requestApproval(req: FfiApprovalRequest) {
        _pendingApprovals.value = _pendingApprovals.value.filterNot { it.id == req.id } + req
        notifications.showApprovalNotification(req)
    }

    override fun requestConsent(req: FfiConsentRequest) {
        _pendingConsents.value = _pendingConsents.value.filterNot { it.id == req.id } + req
        notifications.showConsentNotification(req)
    }

    override fun onEvent(ev: FfiCoreEvent) {
        _events.tryEmit(ev)
    }

    fun clearPendingApproval(id: String) {
        _pendingApprovals.value = _pendingApprovals.value.filterNot { it.id == id }
    }

    fun clearPendingConsent(id: String) {
        _pendingConsents.value = _pendingConsents.value.filterNot { it.id == id }
    }
}
