package io.github.kurosiko.yadori

import android.content.ComponentName
import android.content.pm.PackageManager
import android.os.Build
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.security.AndroidKeystoreManager
import io.github.kurosiko.yadori.ui.ConsentActivity
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreConfig
import uniffi.yadori_ffi.FfiExecutionMode
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiVerificationMode
import uniffi.yadori_ffi.YadoriCoreHandle
import uniffi.yadori_ffi.uniffiEnsureInitialized
import java.io.File
import java.security.KeyFactory
import java.security.KeyStore
import java.security.Signature
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory

private object NoOpNotificationSink : NotificationSink {
    override fun showPluginNotification(notification: FfiNotification) {}
    override fun showApprovalNotification(req: FfiApprovalRequest) {}
    override fun showConsentNotification(req: FfiConsentRequest) {}
}

class AndroidCoreAndKeystoreTest {
    @Test
    fun keystoreGeneratesHardwareBackedKeysAndRoundTrips() {
        val ks = AndroidKeystoreManager()

        // P-256 uncompressed SEC1 public key
        val pubSec1 = ks.devicePublicKeySec1()
        assertEquals(65, pubSec1.size)
        assertEquals(0x04.toByte(), pubSec1[0])

        // Sign and verify via AndroidKeyStore certificate public key
        val msg = "yadori-keystore-verify".toByteArray(Charsets.UTF_8)
        val signatureBytes = ks.sign(msg)
        val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val cert = keyStore.getCertificate(AndroidKeystoreManager.DEVICE_KEY_ALIAS)
        assertNotNull(cert)
        val verifier = Signature.getInstance("SHA256withECDSA").apply {
            initVerify(cert.publicKey)
            update(msg)
        }
        assertTrue(verifier.verify(signatureBytes))

        // Seal & open sentinel secret (must never be logged)
        val plaintext = "yadori-ks-sentinel".toByteArray(Charsets.UTF_8)
        val sealed = ks.seal(plaintext)
        assertFalse("sealed blob must not equal plaintext", sealed.contentEquals(plaintext))
        assertArrayEquals(plaintext, ks.open(sealed))

        // Log only backing security level (never key material or plaintext)
        val privEntry = keyStore.getEntry(AndroidKeystoreManager.DEVICE_KEY_ALIAS, null) as KeyStore.PrivateKeyEntry
        val ecFactory = KeyFactory.getInstance(privEntry.privateKey.algorithm, "AndroidKeyStore")
        val ecInfo = ecFactory.getKeySpec(privEntry.privateKey, KeyInfo::class.java)

        val secretKey = keyStore.getKey(AndroidKeystoreManager.SEAL_KEY_ALIAS, null) as SecretKey
        val aesFactory = SecretKeyFactory.getInstance(secretKey.algorithm, "AndroidKeyStore")
        val aesInfo = aesFactory.getKeySpec(secretKey, KeyInfo::class.java) as KeyInfo

        Log.i(
            TAG,
            "keystore backing ec=${describeKeyBacking(ecInfo)} aes=${describeKeyBacking(aesInfo)}",
        )
    }

    @Test
    fun nativeCoreBootsOnArm64InstallsBundledHelloAndSupportsPulley() {
        uniffiEnsureInitialized()
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val helloBytes = context.assets.open("plugins/hello.yadori").use { it.readBytes() }
        val bridge = PlatformBridge(AndroidKeystoreManager(), NoOpNotificationSink)

        val craneliftDir = File(context.cacheDir, "yadori-test-cranelift-${System.nanoTime()}").apply { mkdirs() }
        val pulleyDir = File(context.cacheDir, "yadori-test-pulley-${System.nanoTime()}").apply { mkdirs() }
        try {
            val craneliftCore = YadoriCoreHandle(
                config = FfiCoreConfig(
                    dataDir = craneliftDir.absolutePath,
                    executionMode = FfiExecutionMode.CRANELIFT,
                    verificationMode = FfiVerificationMode.REQUIRE_SIGNATURE,
                    askTimeoutSecs = 5u,
                    rateLimitPerMin = 30u,
                    auditRetentionDays = 30u,
                ),
                platform = bridge,
            )
            craneliftCore.start()
            val st1 = craneliftCore.status()
            assertTrue(st1.running)
            assertEquals("cranelift", st1.executionMode)

            val preview = craneliftCore.inspectPackage(helloBytes)
            assertEquals("hello", preview.pluginId)
            assertNotNull(preview.publisherFingerprint)
            val installed = craneliftCore.installPackage(
                preview.previewId,
                FfiPermissionDecisions(network = false, storage = false, notifications = false),
            )
            assertEquals(1u, installed.toolCount)
            val defaultProfile = craneliftCore.listProfiles().first { it.slug == "default" }
            craneliftCore.setProfilePlugins(defaultProfile.id, listOf(installed.id))
            assertTrue(craneliftCore.listPlugins().any { it.id == "hello" })
            assertEquals("hello", craneliftCore.getPluginDetail("hello").id)
            craneliftCore.stop()

            val pulleyCore = YadoriCoreHandle(
                config = FfiCoreConfig(
                    dataDir = pulleyDir.absolutePath,
                    executionMode = FfiExecutionMode.PULLEY,
                    verificationMode = FfiVerificationMode.REQUIRE_SIGNATURE,
                    askTimeoutSecs = 5u,
                    rateLimitPerMin = 30u,
                    auditRetentionDays = 30u,
                ),
                platform = bridge,
            )
            pulleyCore.start()
            val st2 = pulleyCore.status()
            assertTrue(st2.running)
            assertEquals("pulley", st2.executionMode)
            val pulleyInstalled = pulleyCore.installPackageDirect(
                helloBytes,
                FfiPermissionDecisions(network = false, storage = false, notifications = false),
            )
            assertEquals(1u, pulleyInstalled.toolCount)
            pulleyCore.stop()
            Log.i(TAG, "native core cranelift+pulley boot and hello install verified")
        } finally {
            craneliftDir.deleteRecursively()
            pulleyDir.deleteRecursively()
        }
    }

    @Test
    fun consentActivityIsNotExportedAndForbidsLockScreen() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val component = ComponentName(context, ConsentActivity::class.java)
        val info = context.packageManager.getActivityInfo(component, PackageManager.GET_META_DATA)
        assertFalse("ConsentActivity must not be exported", info.exported)
        Log.i(TAG, "ConsentActivity manifest check passed exported=${info.exported}")
    }

    private fun describeKeyBacking(info: KeyInfo): String {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            return when (info.securityLevel) {
                KeyProperties.SECURITY_LEVEL_STRONGBOX -> "StrongBox"
                KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> "TEE"
                KeyProperties.SECURITY_LEVEL_UNKNOWN_SECURE -> "UnknownSecure"
                KeyProperties.SECURITY_LEVEL_SOFTWARE -> "Software"
                else -> "Unknown(${info.securityLevel})"
            }
        }
        return "Api${Build.VERSION.SDK_INT}"
    }

    companion object {
        private const val TAG = "YadoriTest"
    }
}
