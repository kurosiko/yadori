package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.core.DebugLogBuffer
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.security.KeystoreCrypto
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreEvent
import uniffi.yadori_ffi.FfiNotification

private class FakeCrypto : KeystoreCrypto {
    override fun devicePublicKeySec1() = ByteArray(65) { 0x04 }
    override fun sign(data: ByteArray) = data.reversedArray()
    override fun seal(plaintext: ByteArray) = plaintext.map { (it + 1).toByte() }.toByteArray()
    override fun open(sealed: ByteArray) = sealed.map { (it - 1).toByte() }.toByteArray()
}

private class RecordingSink : NotificationSink {
    val plugins = mutableListOf<FfiNotification>()
    val approvals = mutableListOf<FfiApprovalRequest>()
    val cancelledApprovals = mutableListOf<String>()
    val consents = mutableListOf<FfiConsentRequest>()
    override fun showPluginNotification(notification: FfiNotification) { plugins.add(notification) }
    override fun showApprovalNotification(req: FfiApprovalRequest) { approvals.add(req) }
    override fun cancelApprovalNotification(approvalId: String) { cancelledApprovals.add(approvalId) }
    override fun showConsentNotification(req: FfiConsentRequest) { consents.add(req) }
}

class PlatformBridgeTest {
    @Test
    fun delegatesCryptoNotificationsAndFlows() = runTest {
        val sink = RecordingSink()
        val debugLog = DebugLogBuffer()
        val bridge = PlatformBridge(FakeCrypto(), sink, debugLog = debugLog)

        assertEquals(65, bridge.devicePublicKey().size)
        assertArrayEquals(byteArrayOf(3, 2, 1), bridge.sign(byteArrayOf(1, 2, 3)))
        assertArrayEquals(byteArrayOf(10, 20), bridge.open(bridge.seal(byteArrayOf(10, 20))))

        val approval = FfiApprovalRequest("a1", "r1", "c1", "default", "hello", "greet", "ask", 45u)
        bridge.requestApproval(approval)
        assertEquals(1, bridge.pendingApprovals.value.size)
        assertEquals(1, sink.approvals.size)
        bridge.clearPendingApproval("a1")
        assertTrue(bridge.pendingApprovals.value.isEmpty())
        assertEquals(listOf("a1"), sink.cancelledApprovals)

        val consent = FfiConsentRequest("cs1", "cid", "Client", "example.com", "default", listOf("tools:read"), "42", 100L)
        bridge.requestConsent(consent)
        assertEquals(1, bridge.pendingConsents.value.size)
        assertEquals(1, sink.consents.size)
        bridge.clearPendingConsent("cs1")
        assertTrue(bridge.pendingConsents.value.isEmpty())

        var received: FfiCoreEvent? = null
        val job = launch(start = CoroutineStart.UNDISPATCHED) { received = bridge.events.first() }
        bridge.onEvent(FfiCoreEvent.Started)
        job.join()
        assertEquals(FfiCoreEvent.Started, received)
        assertTrue(debugLog.entries.value.isNotEmpty())
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun autoCancelsApprovalNotificationOnTimeout() = runTest {
        val sink = RecordingSink()
        val bridge = PlatformBridge(FakeCrypto(), sink, scope = this)

        val approval = FfiApprovalRequest("a-timeout", "r2", "c1", "default", "modile", "submit", "ask", 2u)
        bridge.requestApproval(approval)
        assertEquals(1, bridge.pendingApprovals.value.size)

        advanceTimeBy(2_001L)
        runCurrent()
        assertTrue(bridge.pendingApprovals.value.isEmpty())
        assertEquals(listOf("a-timeout"), sink.cancelledApprovals)
    }
}
