import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreConfig
import uniffi.yadori_ffi.FfiCoreEvent
import uniffi.yadori_ffi.FfiException
import uniffi.yadori_ffi.FfiExecutionMode
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPlatform
import uniffi.yadori_ffi.FfiVerificationMode
import uniffi.yadori_ffi.YadoriCoreHandle
import uniffi.yadori_ffi.uniffiEnsureInitialized
import java.nio.file.Files
import java.security.KeyPairGenerator
import java.security.SecureRandom
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.spec.GCMParameterSpec

private class JvmTestPlatform : FfiPlatform {
    private val keyPair = KeyPairGenerator.getInstance("EC").apply {
        initialize(ECGenParameterSpec("secp256r1"))
    }.generateKeyPair()
    private val sealKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    private val random = SecureRandom()
    val events = mutableListOf<FfiCoreEvent>()

    override fun devicePublicKey(): ByteArray {
        val pub = keyPair.public as ECPublicKey
        val out = ByteArray(65)
        out[0] = 0x04
        val x = pub.w.affineX.toByteArray()
        val y = pub.w.affineY.toByteArray()
        System.arraycopy(x, maxOf(0, x.size - 32), out, 1 + maxOf(0, 32 - x.size), minOf(32, x.size))
        System.arraycopy(y, maxOf(0, y.size - 32), out, 33 + maxOf(0, 32 - y.size), minOf(32, y.size))
        return out
    }

    override fun sign(data: ByteArray): ByteArray {
        val sig = Signature.getInstance("SHA256withECDSA")
        sig.initSign(keyPair.private)
        sig.update(data)
        return sig.sign()
    }

    override fun seal(plaintext: ByteArray): ByteArray {
        val iv = ByteArray(12).also(random::nextBytes)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, sealKey, GCMParameterSpec(128, iv))
        return iv + cipher.doFinal(plaintext)
    }

    override fun open(sealed: ByteArray): ByteArray {
        val iv = sealed.copyOfRange(0, 12)
        val body = sealed.copyOfRange(12, sealed.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, sealKey, GCMParameterSpec(128, iv))
        return cipher.doFinal(body)
    }

    override fun notify(notification: FfiNotification) {}
    override fun requestApproval(req: FfiApprovalRequest) {}
    override fun requestConsent(req: FfiConsentRequest) {}
    override fun onEvent(ev: FfiCoreEvent) {
        synchronized(events) { events.add(ev) }
    }
}

class BridgeTest {
    @Test
    fun loadsHostLibraryAndExercisesCoreLifecycle() {
        uniffiEnsureInitialized()
        val tempDir = Files.createTempDirectory("yadori-ffi-test").toFile()
        try {
            val platform = JvmTestPlatform()
            val handle = YadoriCoreHandle(
                config = FfiCoreConfig(
                    dataDir = tempDir.absolutePath,
                    executionMode = FfiExecutionMode.CRANELIFT,
                    verificationMode = FfiVerificationMode.ALLOW_UNSIGNED_DEV,
                    askTimeoutSecs = 45u,
                    rateLimitPerMin = 30u,
                    auditRetentionDays = 30u,
                ),
                platform = platform,
            )
            handle.start()
            val status = handle.status()
            assertTrue(status.running)
            assertEquals("cranelift", status.executionMode)
            assertEquals("disconnected", status.tunnelState)

            handle.upsertProfile("work", "work", "Work")
            val profiles = handle.listProfiles()
            assertTrue(profiles.any { it.slug == "default" })
            assertTrue(profiles.any { it.slug == "work" })

            try {
                handle.inspectPackage(byteArrayOf(1, 2, 3))
                fail("expected FfiException for invalid package")
            } catch (_: FfiException) {
                // expected error propagation across FFI boundary
            }

            handle.stop()
            assertEquals(false, handle.status().running)
            assertTrue(platform.events.isNotEmpty())
        } finally {
            tempDir.deleteRecursively()
        }
    }
}
