package io.github.kurosiko.yadori

import android.util.Base64
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import io.github.kurosiko.yadori.core.NotificationSink
import io.github.kurosiko.yadori.core.PlatformBridge
import io.github.kurosiko.yadori.security.AndroidKeystoreManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiAuditQuery
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiConsentRequest
import uniffi.yadori_ffi.FfiCoreConfig
import uniffi.yadori_ffi.FfiExecutionMode
import uniffi.yadori_ffi.FfiNotification
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiVerificationMode
import uniffi.yadori_ffi.YadoriCoreHandle
import uniffi.yadori_ffi.uniffiEnsureInitialized
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

private object RelayTestNoOpSink : NotificationSink {
    override fun showPluginNotification(notification: FfiNotification) {}
    override fun showApprovalNotification(req: FfiApprovalRequest) {}
    override fun showConsentNotification(req: FfiConsentRequest) {}
}

/**
 * Full real-device <-> local relay E2E test covering:
 * - OAuth DCR + PKCE S256 + device-signed Grant JWS (Android Keystore)
 * - Consent deny (`access_denied`, D-M3-CONSENT-1) & approve
 * - MCP initialize / tools/list / tools/call + connected latency p50/p95 (§1.3)
 * - Live `ask` allow-once, deny, and auto-cancel timeout (D-M4-ASK-LIVE-1)
 * - Grant revocation
 * - Audit log privacy (`argsPreview == null`)
 *
 * Skips cleanly unless `-e yadori.relayUrl http://127.0.0.1:8787` is passed.
 */
class AndroidRelayE2eTest {
    private data class HttpResp(val code: Int, val body: String, val headers: Map<String, List<String>>)

    @Test
    fun realDeviceRelayConsentAskLatencyAndRevocationFlow() {
        val relayUrl = InstrumentationRegistry.getArguments().getString("yadori.relayUrl")?.trimEnd('/')
        Assume.assumeFalse("Skipping AndroidRelayE2eTest without yadori.relayUrl arg", relayUrl.isNullOrBlank())
        val baseUrl = relayUrl!!

        uniffiEnsureInitialized()
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dataDir = File(context.cacheDir, "yadori-relay-e2e-${System.nanoTime()}").apply { mkdirs() }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        val bridge = PlatformBridge(AndroidKeystoreManager(), RelayTestNoOpSink, scope = scope)
        val core = YadoriCoreHandle(
            config = FfiCoreConfig(
                dataDir = dataDir.absolutePath,
                executionMode = FfiExecutionMode.CRANELIFT,
                verificationMode = FfiVerificationMode.REQUIRE_SIGNATURE,
                askTimeoutSecs = 2u,
                rateLimitPerMin = 120u,
                auditRetentionDays = 30u,
            ),
            platform = bridge,
        )
        val executor = Executors.newSingleThreadExecutor()

        try {
            core.start()
            val helloBytes = context.assets.open("plugins/hello.yadori").use { it.readBytes() }
            val installed = core.installPackageDirect(
                helloBytes,
                FfiPermissionDecisions(network = false, storage = false, notifications = false),
            )
            val defaultProfile = core.listProfiles().first { it.slug == "default" }
            core.setProfilePlugins(defaultProfile.id, listOf(installed.id))

            val deviceId = core.connectTunnel(baseUrl, FfiConnectReason.USER)
            assertTrue(waitUntil(10_000L) { core.status().tunnelState == "connected" })
            Log.i(TAG, "tunnel connected deviceId_present=${deviceId.isNotBlank()}")

            // Register DCR client
            val redirectUri = "http://127.0.0.1:19999/cb"
            val dcrResp = httpRequest(
                method = "POST",
                url = "$baseUrl/register",
                contentType = "application/json",
                body = JSONObject()
                    .put("client_name", "Yadori Device E2E")
                    .put("redirect_uris", JSONArray().put(redirectUri))
                    .put("token_endpoint_auth_method", "none")
                    .toString(),
            )
            assertEquals("DCR failed: ${dcrResp.body}", 201, dcrResp.code)
            val clientId = JSONObject(dcrResp.body).getString("client_id")
            val resource = "$baseUrl/d/${enc(deviceId)}/p/default/mcp"

            // 1. Consent DENY (D-M3-CONSENT-1)
            val verifier1 = randomPkceVerifier()
            val challenge1 = pkceS256(verifier1)
            val authDenyUrl = "$baseUrl/authorize?response_type=code" +
                "&client_id=${enc(clientId)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&code_challenge=${enc(challenge1)}" +
                "&code_challenge_method=S256" +
                "&resource=${enc(resource)}" +
                "&scope=${enc("tools:read tools:write")}" +
                "&state=st-deny"
            val authDenyResp = httpRequest("GET", authDenyUrl)
            assertEquals("authorize deny HTTP failed", 200, authDenyResp.code)
            val seenConsents = mutableSetOf<String>()
            val denyReq = waitForConsent(bridge, seenConsents)
            seenConsents.add(denyReq.id)
            assertTrue("match code must be 2 digits: ${denyReq.matchCode}", denyReq.matchCode.matches(Regex("\\d{2}")))
            core.resolveConsent(denyReq.id, false)
            bridge.clearPendingConsent(denyReq.id)

            val waitDeny = httpRequest("GET", "$baseUrl/authorize/wait?cid=${enc(denyReq.id)}&device_id=${enc(deviceId)}&timeout_ms=5000")
            assertEquals(200, waitDeny.code)
            val waitDenyJson = JSONObject(waitDeny.body)
            assertEquals("denied", waitDenyJson.getString("status"))
            assertTrue(waitDenyJson.getString("redirect_to").contains("error=access_denied"))

            // 2. Consent APPROVE -> PKCE token exchange
            val verifier2 = randomPkceVerifier()
            val challenge2 = pkceS256(verifier2)
            val authOkUrl = "$baseUrl/authorize?response_type=code" +
                "&client_id=${enc(clientId)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&code_challenge=${enc(challenge2)}" +
                "&code_challenge_method=S256" +
                "&resource=${enc(resource)}" +
                "&scope=${enc("tools:read tools:write")}" +
                "&state=st-ok"
            val authOkResp = httpRequest("GET", authOkUrl)
            assertEquals("authorize approve HTTP failed", 200, authOkResp.code)
            val okReq = waitForConsent(bridge, seenConsents)
            seenConsents.add(okReq.id)
            core.resolveConsent(okReq.id, true)
            bridge.clearPendingConsent(okReq.id)

            val waitOk = httpRequest("GET", "$baseUrl/authorize/wait?cid=${enc(okReq.id)}&device_id=${enc(deviceId)}&timeout_ms=5000")
            assertEquals(200, waitOk.code)
            val waitOkJson = JSONObject(waitOk.body)
            assertEquals("approved", waitOkJson.getString("status"))
            val redirectTo = waitOkJson.getString("redirect_to")
            val authCode = extractQueryParam(redirectTo, "code")
            assertNotNull("auth code missing in $redirectTo", authCode)

            val tokenForm = "grant_type=authorization_code" +
                "&client_id=${enc(clientId)}" +
                "&code=${enc(authCode!!)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&code_verifier=${enc(verifier2)}" +
                "&resource=${enc(resource)}"
            val tokenResp = httpRequest(
                method = "POST",
                url = "$baseUrl/token",
                contentType = "application/x-www-form-urlencoded",
                body = tokenForm,
            )
            assertEquals("token exchange failed: ${tokenResp.body}", 200, tokenResp.code)
            val accessToken = JSONObject(tokenResp.body).getString("access_token")

            // 3. MCP initialize -> notifications/initialized -> tools/list
            val authHeaders = mapOf("Authorization" to "Bearer $accessToken")
            val initResp = httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = authHeaders,
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", 1)
                    .put("method", "initialize")
                    .put(
                        "params",
                        JSONObject()
                            .put("protocolVersion", "2025-11-25")
                            .put("capabilities", JSONObject())
                            .put("clientInfo", JSONObject().put("name", "yadori-e2e").put("version", "0.1.0")),
                    )
                    .toString(),
            )
            assertEquals("initialize failed: ${initResp.body}", 200, initResp.code)
            val sessionId = initResp.headers.entries
                .firstOrNull { it.key.equals("Mcp-Session-Id", ignoreCase = true) }
                ?.value
                ?.firstOrNull()
            assertNotNull("missing Mcp-Session-Id", sessionId)
            val mcpHeaders = authHeaders + mapOf("Mcp-Session-Id" to sessionId!!)

            val initedResp = httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = mcpHeaders,
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("method", "notifications/initialized")
                    .toString(),
            )
            assertTrue("unexpected initialized status ${initedResp.code}", initedResp.code in listOf(200, 202, 204))

            val listResp = httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = mcpHeaders,
                body = JSONObject().put("jsonrpc", "2.0").put("id", 2).put("method", "tools/list").toString(),
            )
            assertEquals(200, listResp.code)
            assertTrue("expected hello__greet in ${listResp.body}", listResp.body.contains("hello__greet"))

            // 4. Real tools/call with sentinel argument + 10-call connected latency measurement
            val sentinelResp = callTool(resource, mcpHeaders, 3, "SENTINEL_ARG_9F2A")
            assertEquals(200, sentinelResp.code)
            assertTrue("unexpected sentinel response: ${sentinelResp.body}", sentinelResp.body.contains("hello, SENTINEL_ARG_9F2A!"))

            val latenciesMs = mutableListOf<Long>()
            for (i in 1..10) {
                val t0 = System.nanoTime()
                val r = callTool(resource, mcpHeaders, 10 + i, "Bench$i")
                val elapsedMs = (System.nanoTime() - t0) / 1_000_000L
                assertEquals(200, r.code)
                assertTrue(r.body.contains("hello, Bench$i!"))
                latenciesMs.add(elapsedMs)
            }
            val sorted = latenciesMs.sorted()
            val p50 = sorted[sorted.size / 2]
            val p95 = sorted[((sorted.size - 1) * 95) / 100]
            Log.i(TAG, "connected tools/call latency n=10 p50=${p50}ms p95=${p95}ms samples=$sorted")

            // 5. Live `ask` approval flow (D-M4-ASK-LIVE-1)
            core.setToolPolicy(FfiPolicyScope.Global, "hello", "greet", FfiPolicyRule.Ask)
            val seenApprovals = mutableSetOf<String>()

            // 5a. Allow once
            val allowFuture = executor.submit<HttpResp> { callTool(resource, mcpHeaders, 30, "AskAllow") }
            val aprAllow = waitForApproval(bridge, seenApprovals)
            seenApprovals.add(aprAllow.id)
            core.resolveApproval(aprAllow.id, FfiApprovalDecision.ALLOW_ONCE)
            bridge.clearPendingApproval(aprAllow.id)
            val allowResp = allowFuture.get(10, TimeUnit.SECONDS)
            assertEquals(200, allowResp.code)
            assertTrue("expected AskAllow ok: ${allowResp.body}", allowResp.body.contains("hello, AskAllow!"))

            // 5b. Deny
            val denyFuture = executor.submit<HttpResp> { callTool(resource, mcpHeaders, 31, "AskDeny") }
            val aprDeny = waitForApproval(bridge, seenApprovals)
            seenApprovals.add(aprDeny.id)
            core.resolveApproval(aprDeny.id, FfiApprovalDecision.DENY)
            bridge.clearPendingApproval(aprDeny.id)
            val denyResp = denyFuture.get(10, TimeUnit.SECONDS)
            assertEquals(200, denyResp.code)
            val denyResult = JSONObject(denyResp.body).getJSONObject("result")
            assertTrue(denyResult.getBoolean("isError"))
            assertEquals("approval_rejected", denyResult.getJSONObject("structuredContent").getJSONObject("error").getString("code"))

            // 5c. Timeout (leave unresolved for 2s)
            val timeoutFuture = executor.submit<HttpResp> { callTool(resource, mcpHeaders, 32, "AskTimeout") }
            val aprTimeout = waitForApproval(bridge, seenApprovals)
            seenApprovals.add(aprTimeout.id)
            val timeoutResp = timeoutFuture.get(10, TimeUnit.SECONDS)
            assertEquals(200, timeoutResp.code)
            val timeoutResult = JSONObject(timeoutResp.body).getJSONObject("result")
            assertTrue(timeoutResult.getBoolean("isError"))
            assertEquals("approval_timeout", timeoutResult.getJSONObject("structuredContent").getJSONObject("error").getString("code"))
            assertTrue(
                "PlatformBridge did not auto-clear timed-out approval",
                waitUntil(3_000L) { bridge.pendingApprovals.value.none { it.id == aprTimeout.id } },
            )

            // 6. Grant revocation
            val activeGrant = core.listGrants().first { it.revokedAt == null }
            core.revokeGrant(activeGrant.id)
            Thread.sleep(300L)
            val afterRevoke = callTool(resource, mcpHeaders, 40, "AfterRevoke")
            assertTrue(
                "expected 401 or grant_invalid after revoke, got code=${afterRevoke.code} body=${afterRevoke.body}",
                afterRevoke.code == 401 || afterRevoke.body.contains("grant_invalid"),
            )

            // 7. Audit privacy check (no plaintext args saved)
            val audits = core.queryAudit(
                FfiAuditQuery(null, null, null, null, null, null, 100u),
            )
            assertTrue("expected audit entries", audits.isNotEmpty())
            assertTrue("argsPreview must remain null by default", audits.all { it.argsPreview == null })
            assertTrue(
                "sentinel leaked into audit",
                audits.none { (it.reason ?: "").contains("SENTINEL_ARG_9F2A") || (it.egressJson ?: "").contains("SENTINEL_ARG_9F2A") },
            )
            Log.i(TAG, "AndroidRelayE2eTest PASSED audit_count=${audits.size}")
        } finally {
            executor.shutdownNow()
            runCatching { core.disconnectTunnel() }
            runCatching { core.stop() }
            scope.cancel()
            dataDir.deleteRecursively()
        }
    }

    /**
     * Opt-in real-device regression test verifying that `secrets.get` (AndroidKeystoreManager.open
     * over UniFFI/JNI) and `wasi:http` (bionic DNS + reqwest/rustls) are offloaded off Wasmtime's
     * mmap async fiber stack and do not crash the process with SIGSEGV.
     */
    @Test
    fun realDeviceModileSecretsAndHttpsOffloadCheck() {
        val args = InstrumentationRegistry.getArguments()
        val relayUrl = args.getString("yadori.relayUrl")?.trimEnd('/')
        val modilePkgPath = args.getString("yadori.modilePkgPath")
        Assume.assumeFalse(
            "Skipping realDeviceModileSecretsAndHttpsOffloadCheck without yadori.relayUrl and yadori.modilePkgPath",
            relayUrl.isNullOrBlank() || modilePkgPath.isNullOrBlank(),
        )
        val baseUrl = relayUrl!!
        val pkgBytes = File(modilePkgPath!!).readBytes()

        uniffiEnsureInitialized()
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dataDir = File(context.cacheDir, "yadori-modile-offload-${System.nanoTime()}").apply { mkdirs() }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        val bridge = PlatformBridge(AndroidKeystoreManager(), RelayTestNoOpSink, scope = scope)
        val core = YadoriCoreHandle(
            config = FfiCoreConfig(
                dataDir = dataDir.absolutePath,
                executionMode = FfiExecutionMode.CRANELIFT,
                verificationMode = FfiVerificationMode.REQUIRE_SIGNATURE,
                askTimeoutSecs = 5u,
                rateLimitPerMin = 120u,
                auditRetentionDays = 30u,
            ),
            platform = bridge,
        )

        try {
            core.start()
            val installed = core.installPackageDirect(
                pkgBytes,
                FfiPermissionDecisions(network = true, storage = true, notifications = false),
            )
            assertEquals("modile", installed.id)
            val defaultProfile = core.listProfiles().first { it.slug == "default" }
            core.setProfilePlugins(defaultProfile.id, listOf(installed.id))

            core.setPluginConfig("modile", JSONObject().put("base_url", baseUrl).toString())
            core.setPluginSecret("modile", "moodle_username", "dummy-user")
            core.setPluginSecret("modile", "moodle_password", "dummy-pass")

            val deviceId = core.connectTunnel(baseUrl, FfiConnectReason.USER)
            assertTrue(waitUntil(10_000L) { core.status().tunnelState == "connected" })

            val redirectUri = "http://127.0.0.1:19999/cb"
            val dcrResp = httpRequest(
                method = "POST",
                url = "$baseUrl/register",
                contentType = "application/json",
                body = JSONObject()
                    .put("client_name", "Yadori Modile Offload Test")
                    .put("redirect_uris", JSONArray().put(redirectUri))
                    .put("token_endpoint_auth_method", "none")
                    .toString(),
            )
            assertEquals("DCR failed: ${dcrResp.body}", 201, dcrResp.code)
            val clientId = JSONObject(dcrResp.body).getString("client_id")
            val resource = "$baseUrl/d/${enc(deviceId)}/p/default/mcp"

            val verifier = randomPkceVerifier()
            val challenge = pkceS256(verifier)
            val authUrl = "$baseUrl/authorize?response_type=code" +
                "&client_id=${enc(clientId)}" +
                "&redirect_uri=${enc(redirectUri)}" +
                "&code_challenge=${enc(challenge)}" +
                "&code_challenge_method=S256" +
                "&resource=${enc(resource)}" +
                "&scope=${enc("tools:read tools:write")}" +
                "&state=st-modile"
            val authResp = httpRequest("GET", authUrl)
            assertEquals("authorize failed", 200, authResp.code)
            val consentReq = waitForConsent(bridge, emptySet())
            core.resolveConsent(consentReq.id, true)
            bridge.clearPendingConsent(consentReq.id)

            val waitOk = httpRequest("GET", "$baseUrl/authorize/wait?cid=${enc(consentReq.id)}&device_id=${enc(deviceId)}&timeout_ms=5000")
            assertEquals(200, waitOk.code)
            val redirectTo = JSONObject(waitOk.body).getString("redirect_to")
            val authCode = extractQueryParam(redirectTo, "code")
            assertNotNull("auth code missing in $redirectTo", authCode)

            val tokenResp = httpRequest(
                method = "POST",
                url = "$baseUrl/token",
                contentType = "application/x-www-form-urlencoded",
                body = "grant_type=authorization_code" +
                    "&client_id=${enc(clientId)}" +
                    "&code=${enc(authCode!!)}" +
                    "&redirect_uri=${enc(redirectUri)}" +
                    "&code_verifier=${enc(verifier)}" +
                    "&resource=${enc(resource)}",
            )
            assertEquals("token exchange failed: ${tokenResp.body}", 200, tokenResp.code)
            val accessToken = JSONObject(tokenResp.body).getString("access_token")
            val authHeaders = mapOf("Authorization" to "Bearer $accessToken")

            val initResp = httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = authHeaders,
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", 1)
                    .put("method", "initialize")
                    .put(
                        "params",
                        JSONObject()
                            .put("protocolVersion", "2025-11-25")
                            .put("capabilities", JSONObject())
                            .put("clientInfo", JSONObject().put("name", "yadori-modile-offload").put("version", "0.1.0")),
                    )
                    .toString(),
            )
            assertEquals("initialize failed: ${initResp.body}", 200, initResp.code)
            val sessionId = initResp.headers.entries
                .firstOrNull { it.key.equals("Mcp-Session-Id", ignoreCase = true) }
                ?.value
                ?.firstOrNull()
            assertNotNull("missing Mcp-Session-Id", sessionId)
            val mcpHeaders = authHeaders + mapOf("Mcp-Session-Id" to sessionId!!)

            httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = mcpHeaders,
                body = JSONObject().put("jsonrpc", "2.0").put("method", "notifications/initialized").toString(),
            )

            val callResp = httpRequest(
                method = "POST",
                url = resource,
                contentType = "application/json",
                headers = mcpHeaders,
                body = JSONObject()
                    .put("jsonrpc", "2.0")
                    .put("id", 2)
                    .put("method", "tools/call")
                    .put(
                        "params",
                        JSONObject()
                            .put("name", "modile__get_site_info")
                            .put("arguments", JSONObject()),
                    )
                    .toString(),
            )
            assertEquals("modile__get_site_info HTTP failed: ${callResp.body}", 200, callResp.code)
            val result = JSONObject(callResp.body).getJSONObject("result")
            assertTrue("expected isError=true from staging 404, got ${callResp.body}", result.getBoolean("isError"))
            assertTrue(
                "expected HTTP 404 from staging /login/token.php, got ${callResp.body}",
                callResp.body.contains("HTTP 404"),
            )

            val audits = core.queryAudit(
                FfiAuditQuery("modile", null, null, null, null, null, 20u),
            )
            val entry = audits.firstOrNull { it.pluginId == "modile" && it.tool == "get_site_info" }
            assertNotNull("expected modile.get_site_info audit entry", entry)
            assertEquals(null, entry!!.argsPreview)
            assertFalse("expected non-empty egressJson", entry.egressJson.isNullOrBlank())
            Log.i(TAG, "realDeviceModileSecretsAndHttpsOffloadCheck PASSED")
        } finally {
            runCatching { core.disconnectTunnel() }
            runCatching { core.stop() }
            scope.cancel()
            dataDir.deleteRecursively()
        }
    }

    private fun callTool(resource: String, headers: Map<String, String>, id: Int, name: String): HttpResp =
        httpRequest(
            method = "POST",
            url = resource,
            contentType = "application/json",
            headers = headers,
            body = JSONObject()
                .put("jsonrpc", "2.0")
                .put("id", id)
                .put("method", "tools/call")
                .put(
                    "params",
                    JSONObject()
                        .put("name", "hello__greet")
                        .put("arguments", JSONObject().put("name", name)),
                )
                .toString(),
        )

    private fun waitForConsent(bridge: PlatformBridge, seen: Set<String>): FfiConsentRequest {
        var found: FfiConsentRequest? = null
        val ok = waitUntil(10_000L) {
            found = bridge.pendingConsents.value.firstOrNull { it.id !in seen }
            found != null
        }
        assertTrue("timed out waiting for consent request", ok)
        return found!!
    }

    private fun waitForApproval(bridge: PlatformBridge, seen: Set<String>): FfiApprovalRequest {
        var found: FfiApprovalRequest? = null
        val ok = waitUntil(10_000L) {
            found = bridge.pendingApprovals.value.firstOrNull { it.id !in seen }
            found != null
        }
        assertTrue("timed out waiting for approval request", ok)
        return found!!
    }

    private fun waitUntil(timeoutMs: Long, predicate: () -> Boolean): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return true
            Thread.sleep(50L)
        }
        return predicate()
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
