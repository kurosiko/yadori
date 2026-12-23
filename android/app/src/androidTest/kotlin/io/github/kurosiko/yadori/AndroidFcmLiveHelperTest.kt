package io.github.kurosiko.yadori

import android.Manifest
import android.content.Intent
import android.os.Build
import android.util.Base64
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import com.google.android.gms.tasks.Tasks
import com.google.firebase.messaging.FirebaseMessaging
import io.github.kurosiko.yadori.service.TunnelService
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume
import org.junit.Test
import uniffi.yadori_ffi.FfiConnectReason
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Live FCM test harness for production `io.github.kurosiko.yadori` against staging relay.
 * Both tests skip cleanly unless explicitly enabled via instrumentation arguments.
 *
 * Security invariant: never logs FCM tokens, access tokens, endpoint URLs, or secrets.
 */
class AndroidFcmLiveHelperTest {
    private data class HttpResp(val code: Int, val body: String, val headers: Map<String, List<String>>)

    private fun waitUntil(timeoutMs: Long, intervalMs: Long = 100L, predicate: () -> Boolean): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return true
            Thread.sleep(intervalMs)
        }
        return predicate()
    }

    @Test
    fun bootstrapFcmSession() {
        val args = InstrumentationRegistry.getArguments()
        Assume.assumeTrue("Skipping without yadori.fcmBootstrap=true", args.getString("yadori.fcmBootstrap") == "true")
        val relayUrl = args.getString("yadori.relayUrl")?.trimEnd('/')
        assertTrue("yadori.relayUrl required", !relayUrl.isNullOrBlank())
        val baseUrl = relayUrl!!

        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            instrumentation.uiAutomation.grantRuntimePermission(
                context.packageName,
                Manifest.permission.POST_NOTIFICATIONS,
            )
        }

        val app = context.applicationContext as YadoriApp
        val container = app.container
        runBlocking { container.awaitInitialized() }

        val fcmToken = Tasks.await(FirebaseMessaging.getInstance().token, 20, TimeUnit.SECONDS)
        assertTrue("FCM token must not be blank", !fcmToken.isNullOrBlank())

        container.preferences.relayUrl = baseUrl
        container.preferences.fcmToken = fcmToken
        container.preferences.permanentMode = false

        val connected = runBlocking {
            container.tunnelCoordinator.connectIfNeeded(baseUrl, FfiConnectReason.USER, fcmToken)
        }
        assertTrue("connectIfNeeded returned false", connected)
        assertTrue(
            "tunnel did not reach connected state within 15s",
            waitUntil(15_000L) {
                val st = container.coreClient.status()
                st.tunnelState == "connected" && !st.deviceId.isNullOrBlank()
            },
        )
        val deviceId = container.coreClient.status().deviceId!!
        val endpointUrl = "$baseUrl/d/${enc(deviceId)}/p/default/mcp"

        val executor = Executors.newSingleThreadExecutor()
        try {
            val redirectUri = "http://127.0.0.1:43219/callback"
            val regResp = httpRequest(
                "POST",
                "$baseUrl/register",
                contentType = "application/json",
                body = JSONObject()
                    .put("client_name", "Yadori FCM Live Check")
                    .put("redirect_uris", org.json.JSONArray().put(redirectUri))
                    .put("token_endpoint_auth_method", "none")
                    .toString(),
            )
            assertEquals("DCR failed", 201, regResp.code)
            val clientId = JSONObject(regResp.body).getString("client_id")

            val verifier = randomPkceVerifier()
            val challenge = pkceS256(verifier)
            val authUrl = "$baseUrl/authorize" +
                "?response_type=code" +
                "&client_id=${enc(clientId)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&code_challenge=${enc(challenge)}" +
                "&code_challenge_method=S256" +
                "&resource=${enc(endpointUrl)}" +
                "&scope=${enc("tools:read")}" +
                "&state=fcm_bootstrap"
            val authResp = httpRequest("GET", authUrl)
            assertEquals("/authorize failed", 200, authResp.code)
            val waitMatch = Regex("""const waitUrl = ("\/authorize\/wait\?[^"]+")""").find(authResp.body)
            assertNotNull("waitUrl missing", waitMatch)
            val waitPath = org.json.JSONTokener(waitMatch!!.groupValues[1]).nextValue() as String

            val waitFuture = executor.submit<HttpResp> {
                httpRequest("GET", "$baseUrl$waitPath&timeout_ms=15000")
            }
            assertTrue(
                "pending consent did not arrive",
                waitUntil(8_000L) { container.platformBridge.pendingConsents.value.isNotEmpty() },
            )
            val consent = container.platformBridge.pendingConsents.value.first()
            container.coreClient.resolveConsent(consent.id, true)
            container.platformBridge.clearPendingConsent(consent.id)

            val waitResp = waitFuture.get(20, TimeUnit.SECONDS)
            assertEquals(200, waitResp.code)
            val waitJson = JSONObject(waitResp.body)
            assertEquals("approved", waitJson.getString("status"))
            val code = extractQueryParam(waitJson.getString("redirect_to"), "code")
            assertNotNull("auth code missing", code)

            val tokBody = "grant_type=authorization_code" +
                "&code=${enc(code!!)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&client_id=${enc(clientId)}" +
                "&code_verifier=${enc(verifier)}" +
                "&resource=${enc(endpointUrl)}"
            val tokResp = httpRequest("POST", "$baseUrl/token", "application/x-www-form-urlencoded", body = tokBody)
            assertEquals("/token failed", 200, tokResp.code)
            val accessToken = JSONObject(tokResp.body).getString("access_token")

            val initResp = httpRequest(
                "POST",
                endpointUrl,
                contentType = "application/json",
                headers = mapOf("Authorization" to "Bearer $accessToken"),
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", 1)
                    .put("method", "initialize")
                    .put("params", JSONObject().put("protocolVersion", "2025-11-25"))
                    .toString(),
            )
            assertEquals("initialize failed", 200, initResp.code)
            val sid = initResp.headers.entries
                .firstOrNull { it.key.equals("Mcp-Session-Id", ignoreCase = true) }
                ?.value?.firstOrNull()
            assertNotNull("Mcp-Session-Id missing", sid)

            val callResp = httpRequest(
                "POST",
                endpointUrl,
                contentType = "application/json",
                headers = mapOf(
                    "Authorization" to "Bearer $accessToken",
                    "Accept" to "application/json, text/event-stream",
                    "Mcp-Session-Id" to sid!!,
                ),
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", 2)
                    .put("method", "tools/call")
                    .put(
                        "params",
                        JSONObject()
                            .put("name", "hello__greet")
                            .put("arguments", JSONObject().put("name", "FcmBootstrap")),
                    )
                    .toString(),
            )
            assertEquals("connected hello__greet failed", 200, callResp.code)
            assertTrue("expected greeting text", callResp.body.contains("FcmBootstrap"))

            val sessionFile = File(context.filesDir, "fcm_e2e_session.json")
            sessionFile.writeText(
                JSONObject()
                    .put("endpoint_url", endpointUrl)
                    .put("access_token", accessToken)
                    .toString(),
                Charsets.UTF_8,
            )

            context.startService(Intent(context, TunnelService::class.java).setAction(TunnelService.ACTION_DISCONNECT))
            runBlocking { container.coreClient.disconnectTunnel() }
            assertTrue(
                "tunnel did not disconnect",
                waitUntil(5_000L) { !TunnelService.isRunning && container.coreClient.status().tunnelState != "connected" },
            )
            assertFalse(TunnelService.isRunning)
            Log.i(TAG, "fcm bootstrap ready")
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun disconnectTunnelCleanly() {
        val args = InstrumentationRegistry.getArguments()
        Assume.assumeTrue("Skipping without yadori.fcmDisconnect=true", args.getString("yadori.fcmDisconnect") == "true")
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val app = context.applicationContext as YadoriApp
        val container = app.container
        runBlocking { container.awaitInitialized() }
        context.startService(Intent(context, TunnelService::class.java).setAction(TunnelService.ACTION_DISCONNECT))
        runBlocking { container.coreClient.disconnectTunnel() }
        assertTrue(
            "tunnel did not disconnect cleanly",
            waitUntil(5_000L) { !TunnelService.isRunning && container.coreClient.status().tunnelState != "connected" },
        )
        Log.i(TAG, "fcm tunnel disconnected cleanly")
    }

    private fun randomPkceVerifier(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
    }

    private fun pkceS256(verifier: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray(Charsets.US_ASCII))
        return Base64.encodeToString(digest, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
    }

    private fun extractQueryParam(urlStr: String, key: String): String? {
        val q = urlStr.substringAfter('?', "")
        if (q.isEmpty()) return null
        return q.split('&')
            .map { it.split('=', limit = 2) }
            .firstOrNull { it.size == 2 && it[0] == key }
            ?.get(1)
            ?.let { java.net.URLDecoder.decode(it, "UTF-8") }
    }

    private fun enc(value: String): String = URLEncoder.encode(value, "UTF-8")

    private fun httpRequest(
        method: String,
        url: String,
        contentType: String? = null,
        headers: Map<String, String> = emptyMap(),
        body: String? = null,
    ): HttpResp {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = method
            instanceFollowRedirects = false
            connectTimeout = 10_000
            readTimeout = 25_000
            headers.forEach { (k, v) -> setRequestProperty(k, v) }
            if (contentType != null) setRequestProperty("Content-Type", contentType)
            if (body != null) {
                doOutput = true
                outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
            }
        }
        val code = conn.responseCode
        val stream = if (code in 200..399) conn.inputStream else conn.errorStream
        val text = stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }.orEmpty()
        val respHeaders = conn.headerFields.filterKeys { it != null }.mapKeys { it.key!! }
        conn.disconnect()
        return HttpResp(code, text, respHeaders)
    }

    companion object {
        private const val TAG = "YadoriTest"
    }
}
