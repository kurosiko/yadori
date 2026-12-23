package io.github.kurosiko.yadori.security

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import java.math.BigInteger
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

interface KeystoreCrypto {
    fun devicePublicKeySec1(): ByteArray
    fun sign(data: ByteArray): ByteArray
    fun seal(plaintext: ByteArray): ByteArray
    fun open(sealed: ByteArray): ByteArray
}

/**
 * Encodes a P-256 EC public point as uncompressed 65-byte SEC1 (`0x04 || X(32) || Y(32)`),
 * trimming any sign byte and left-padding short coordinates with zeroes.
 */
fun encodeEcPublicKeySec1(x: BigInteger, y: BigInteger): ByteArray {
    require(x.signum() >= 0 && y.signum() >= 0) { "EC coordinates must be non-negative" }
    val out = ByteArray(65)
    out[0] = 0x04
    copyFixedUnsigned32(x, out, 1)
    copyFixedUnsigned32(y, out, 33)
    return out
}

private fun copyFixedUnsigned32(value: BigInteger, dest: ByteArray, destOffset: Int) {
    val raw = value.toByteArray()
    val srcOffset = if (raw.size > 32 && raw[0].toInt() == 0) 1 else 0
    val srcLen = raw.size - srcOffset
    require(srcLen <= 32) { "EC coordinate exceeds 32 bytes" }
    val pad = 32 - srcLen
    System.arraycopy(raw, srcOffset, dest, destOffset + pad, srcLen)
}

/**
 * Android Keystore backed device signing key (`yadori_device_key`, P-256 ES256)
 * and secret-sealing key (`yadori_seal_key`, AES-256-GCM), preferring StrongBox when available.
 */
class AndroidKeystoreManager : KeystoreCrypto {
    private val keyStore: KeyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

    init {
        ensureDeviceKey()
        ensureSealKey()
    }

    private fun ensureDeviceKey() {
        if (keyStore.containsAlias(DEVICE_KEY_ALIAS)) return
        try {
            generateDeviceKey(useStrongBox = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P)
        } catch (_: StrongBoxUnavailableException) {
            generateDeviceKey(useStrongBox = false)
        } catch (_: Exception) {
            generateDeviceKey(useStrongBox = false)
        }
    }

    private fun generateDeviceKey(useStrongBox: Boolean) {
        val kpg = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, ANDROID_KEYSTORE)
        val builder = KeyGenParameterSpec.Builder(
            DEVICE_KEY_ALIAS,
            KeyProperties.PURPOSE_SIGN or KeyProperties.PURPOSE_VERIFY,
        )
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            .setDigests(KeyProperties.DIGEST_SHA256)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && useStrongBox) {
            builder.setIsStrongBoxBacked(true)
        }
        kpg.initialize(builder.build())
        kpg.generateKeyPair()
    }

    private fun ensureSealKey() {
        if (keyStore.containsAlias(SEAL_KEY_ALIAS)) return
        try {
            generateSealKey(useStrongBox = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P)
        } catch (_: StrongBoxUnavailableException) {
            generateSealKey(useStrongBox = false)
        } catch (_: Exception) {
            generateSealKey(useStrongBox = false)
        }
    }

    private fun generateSealKey(useStrongBox: Boolean) {
        val kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val builder = KeyGenParameterSpec.Builder(
            SEAL_KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && useStrongBox) {
            builder.setIsStrongBoxBacked(true)
        }
        kg.init(builder.build())
        kg.generateKey()
    }

    override fun devicePublicKeySec1(): ByteArray {
        val cert = keyStore.getCertificate(DEVICE_KEY_ALIAS)
            ?: error("Missing device key certificate")
        val pub = cert.publicKey as ECPublicKey
        return encodeEcPublicKeySec1(pub.w.affineX, pub.w.affineY)
    }

    override fun sign(data: ByteArray): ByteArray {
        val entry = keyStore.getEntry(DEVICE_KEY_ALIAS, null) as KeyStore.PrivateKeyEntry
        val sig = Signature.getInstance("SHA256withECDSA")
        sig.initSign(entry.privateKey)
        sig.update(data)
        // yadori-proto normalizes both ASN.1 DER and raw r||s ES256 signatures.
        return sig.sign()
    }

    override fun seal(plaintext: ByteArray): ByteArray {
        val key = keyStore.getKey(SEAL_KEY_ALIAS, null) as SecretKey
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val iv = cipher.iv
        require(iv.size == 12) { "Expected 12-byte GCM IV, got ${iv.size}" }
        return iv + cipher.doFinal(plaintext)
    }

    override fun open(sealed: ByteArray): ByteArray {
        require(sealed.size > 12) { "Sealed blob too short" }
        val key = keyStore.getKey(SEAL_KEY_ALIAS, null) as SecretKey
        val iv = sealed.copyOfRange(0, 12)
        val body = sealed.copyOfRange(12, sealed.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
        return cipher.doFinal(body)
    }

    companion object {
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val DEVICE_KEY_ALIAS = "yadori_device_key"
        const val SEAL_KEY_ALIAS = "yadori_seal_key"
    }
}
