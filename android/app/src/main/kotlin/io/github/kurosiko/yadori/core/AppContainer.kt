package io.github.kurosiko.yadori.core

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.util.Log
import com.google.firebase.messaging.FirebaseMessaging
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.data.AppPreferences
import io.github.kurosiko.yadori.data.UniFfiYadoriCoreClient
import io.github.kurosiko.yadori.data.YadoriCoreClient
import io.github.kurosiko.yadori.security.AndroidKeystoreManager
import io.github.kurosiko.yadori.service.NotificationHelper
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiCoreConfig
import uniffi.yadori_ffi.FfiExecutionMode
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiVerificationMode
import uniffi.yadori_ffi.YadoriCoreHandle
import uniffi.yadori_ffi.uniffiEnsureInitialized
import java.io.File

class AppContainer(private val context: Context) {
    internal val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val initReady = CompletableDeferred<Unit>()
    val debugLogBuffer = DebugLogBuffer()
    val preferences = AppPreferences(context)
    val notifications = NotificationHelper(context)
    val keystore = AndroidKeystoreManager()
    val tunnelCoordinator = TunnelCoordinator(
        clientProvider = { coreClient },
        debugLog = debugLogBuffer,
    )
    val platformBridge = PlatformBridge(
        crypto = keystore,
        notifications = notifications,
        scope = appScope,
        debugLog = debugLogBuffer,
    )
    val quotaTracker = FgsQuotaTracker(
        store = object : QuotaStore {
            override var dayEpoch: Long
                get() = preferences.fgsDayEpoch
                set(value) { preferences.fgsDayEpoch = value }
            override var elapsedMs: Long
                get() = preferences.fgsElapsedMs
                set(value) { preferences.fgsElapsedMs = value }
        },
    )

    val coreClient: YadoriCoreClient by lazy {
        uniffiEnsureInitialized()
        val dataDir = File(context.filesDir, "yadori-core").apply { mkdirs() }
        val mode = if (preferences.usePulley) {
            FfiExecutionMode.PULLEY
        } else {
            FfiExecutionMode.CRANELIFT
        }
        val handle = YadoriCoreHandle(
            config = FfiCoreConfig(
                dataDir = dataDir.absolutePath,
                executionMode = mode,
                verificationMode = FfiVerificationMode.REQUIRE_SIGNATURE,
                askTimeoutSecs = 45u,
                rateLimitPerMin = 30u,
                auditRetentionDays = 30u,
            ),
            platform = platformBridge,
        )
        if (BuildConfig.DEBUG && preferences.recordFrames) {
            val framesFile = File(context.filesDir, "frames.jsonl")
            runCatching { handle.setFrameRecorder(framesFile.absolutePath, recordBodies = false) }
        }
        UniFfiYadoriCoreClient(handle)
    }

    suspend fun awaitInitialized() {
        initReady.await()
    }

    fun initializeAsync() {
        appScope.launch {
            try {
                runCatching {
                    coreClient.start()
                    installBundledHelloIfNeeded()
                    registerNetworkCallback()
                    refreshFcmTokenIfAvailable()
                }.onFailure { err ->
                    debugLogBuffer.append("init", "E", "failed to initialize YadoriCore: ${err.javaClass.simpleName}")
                    Log.e(TAG, "failed to initialize YadoriCore: ${err.javaClass.simpleName}: ${err.message}")
                }
            } finally {
                initReady.complete(Unit)
            }
        }
    }

    private suspend fun installBundledHelloIfNeeded() {
        if (coreClient.listPlugins().any { it.id == "hello" }) return
        runCatching {
            val bytes = context.assets.open("plugins/hello.yadori").use { it.readBytes() }
            val info = coreClient.installPackageDirect(
                bytes,
                FfiPermissionDecisions(network = false, storage = false, notifications = false),
            )
            val profiles = coreClient.listProfiles()
            val defaultProfile = profiles.firstOrNull { it.slug == "default" }
                ?: coreClient.upsertProfile("default", "default", "Default")
            if (!defaultProfile.pluginIds.contains(info.id)) {
                coreClient.setProfilePlugins(defaultProfile.id, defaultProfile.pluginIds + info.id)
            }
            debugLogBuffer.append("init", "I", "installed bundled hello plugin v${info.version}")
            Log.i(TAG, "installed bundled hello plugin v${info.version}")
        }.onFailure { err ->
            Log.w(TAG, "failed to install bundled hello: ${err.javaClass.simpleName}")
        }
    }

    private fun registerNetworkCallback() {
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return
        runCatching {
            cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    coreClient.triggerReconnect()
                    tunnelCoordinator.onNetworkAvailable()
                }
            })
        }
    }

    private fun refreshFcmTokenIfAvailable() {
        runCatching {
            FirebaseMessaging.getInstance().token.addOnSuccessListener { token ->
                if (token.isNullOrBlank()) return@addOnSuccessListener
                preferences.fcmToken = token
                appScope.launch {
                    runCatching { coreClient.updateFcmToken(token) }
                }
            }
        }.onFailure {
            Log.i(TAG, "FCM unavailable in this build configuration")
        }
    }

    companion object {
        private const val TAG = "YadoriApp"
    }
}
