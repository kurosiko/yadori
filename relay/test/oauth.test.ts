import { SELF } from "cloudflare:test";
import { exportJWK, generateKeyPair, SignJWT } from "jose";
import { afterEach, describe, expect, it } from "vitest";

import {
  CLIENT_ASSERTION_TYPE_JWT_BEARER,
  clearCimdCacheForTest,
  fetchAndValidateCimd,
  setCimdFetchForTest,
} from "../src/oauth/cimd";
import {
  ORIGIN,
  authorizeAndGetTokens,
  connectDeviceTunnel,
  createTestDevice,
  makePkcePair,
  registerDcrClient,
  signTestGrant,
} from "./helpers";

afterEach(() => {
  setCimdFetchForTest(null);
  clearCimdCacheForTest();
});

describe("OAuth 2.1 AS & CIMD", () => {
  it("publishes RFC 8414 and RFC 9728 metadata with CIMD and iss support", async () => {
    const asRes = await SELF.fetch(`${ORIGIN}/.well-known/oauth-authorization-server`);
    expect(asRes.status).toBe(200);
    const asMeta = (await asRes.json()) as Record<string, unknown>;
    expect(asMeta.issuer).toBe(ORIGIN);
    expect(asMeta.client_id_metadata_document_supported).toBe(true);
    expect(asMeta.authorization_response_iss_parameter_supported).toBe(true);
    expect(asMeta.code_challenge_methods_supported).toEqual(["S256"]);

    const prRes = await SELF.fetch(`${ORIGIN}/.well-known/oauth-protected-resource/d/dev_1/p/uni/mcp`);
    expect(prRes.status).toBe(200);
    const prMeta = (await prRes.json()) as Record<string, unknown>;
    expect(prMeta.resource).toBe(`${ORIGIN}/d/dev_1/p/uni/mcp`);
    expect(prMeta.authorization_servers).toEqual([ORIGIN]);
  });

  it("completes DCR, consent, PKCE token exchange, refresh rotation, and reuse revocation", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const auth = await authorizeAndGetTokens({ device, ws, profile: "work" });

    // Token works for profile 'work'
    const okRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auth.accessToken}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-11-25" } }),
    });
    expect(okRes.status).toBe(200);

    // Profile 'work' token rejected on profile 'personal'
    const wrongProfileUrl = `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/personal/mcp`;
    const badRes = await SELF.fetch(wrongProfileUrl, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auth.accessToken}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }),
    });
    expect(badRes.status).toBe(401);

    // Rotate refresh token once -> success
    const rot1 = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: auth.refreshToken,
        client_id: auth.clientId,
        resource: auth.resource,
      }),
    });
    expect(rot1.status).toBe(200);
    const rot1Body = (await rot1.json()) as { refresh_token: string; access_token: string };
    expect(rot1Body.refresh_token).not.toBe(auth.refreshToken);

    // Reusing the OLD refresh token fails AND revokes the ENTIRE family!
    const reuse = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: auth.refreshToken,
        client_id: auth.clientId,
        resource: auth.resource,
      }),
    });
    expect(reuse.status).toBe(400);
    expect((await reuse.json()) as Record<string, unknown>).toEqual({ error: "invalid_grant" });

    // Even the newer refresh token from the same family is now revoked!
    const familyRevoked = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: rot1Body.refresh_token,
        client_id: auth.clientId,
        resource: auth.resource,
      }),
    });
    expect(familyRevoked.status).toBe(400);
    ws.close(1000, "done");
  });

  it("rejects missing PKCE, wrong code_verifier, redirect_uri mismatch, code reuse, wrong resource, and denied consent", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const redirectUri = "http://127.0.0.1:4321/cb";
    const clientId = await registerDcrClient(redirectUri);
    const resource = `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/default/mcp`;
    const pkce = await makePkcePair();

    // Missing PKCE
    const noPkce = await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&resource=${encodeURIComponent(resource)}`,
    );
    expect(noPkce.status).toBe(400);

    // Mismatched redirect_uri
    const badRedir = await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent("http://127.0.0.1:9999/other")}&code_challenge=${pkce.challenge}&code_challenge_method=S256&resource=${encodeURIComponent(resource)}`,
    );
    expect(badRedir.status).toBe(400);

    // Approve one code, test wrong verifier, wrong resource, then valid exchange + reuse
    const consentPromise = new Promise<string>((resolve) => {
      const h = (ev: MessageEvent) => {
        const m = JSON.parse(String(ev.data)) as Record<string, unknown>;
        if (m.t === "consent_req") {
          ws.removeEventListener("message", h);
          resolve(String(m.cid));
        }
      };
      ws.addEventListener("message", h);
    });
    const authRes = await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=${pkce.challenge}&code_challenge_method=S256&resource=${encodeURIComponent(resource)}&state=st1`,
    );
    expect(authRes.status).toBe(200);
    const cid = await consentPromise;
    const grantJws = await signTestGrant(device, { cid: clientId, prof: "default", scp: ["tools:read"] });
    ws.send(JSON.stringify({ v: 1, t: "consent_res", cid, approved: true, grant: grantJws }));
    const waited = (await (
      await SELF.fetch(`${ORIGIN}/authorize/wait?cid=${cid}&device_id=${device.deviceId}&timeout_ms=5000`)
    ).json()) as { redirect_to: string };
    const code = new URL(waited.redirect_to).searchParams.get("code")!;

    // Wrong code_verifier consumes code and fails
    const badVerifier = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        client_id: clientId,
        code_verifier: "wrong_verifier_value_that_is_at_least_43_characters_long",
        resource,
      }),
    });
    expect(badVerifier.status).toBe(400);

    // Code reuse fails
    const reuseCode = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        client_id: clientId,
        code_verifier: pkce.verifier,
        resource,
      }),
    });
    expect(reuseCode.status).toBe(400);

    // Wrong resource parameter on fresh consent
    const consent2Promise = new Promise<string>((resolve) => {
      const h = (ev: MessageEvent) => {
        const m = JSON.parse(String(ev.data)) as Record<string, unknown>;
        if (m.t === "consent_req") {
          ws.removeEventListener("message", h);
          resolve(String(m.cid));
        }
      };
      ws.addEventListener("message", h);
    });
    await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=${pkce.challenge}&code_challenge_method=S256&resource=${encodeURIComponent(resource)}`,
    );
    const cid2 = await consent2Promise;
    ws.send(JSON.stringify({ v: 1, t: "consent_res", cid: cid2, approved: false }));
    const denied = (await (
      await SELF.fetch(`${ORIGIN}/authorize/wait?cid=${cid2}&device_id=${device.deviceId}&timeout_ms=5000`)
    ).json()) as { status: string; redirect_to: string };
    expect(denied.status).toBe("denied");
    expect(new URL(denied.redirect_to).searchParams.get("error")).toBe("access_denied");
    expect(new URL(denied.redirect_to).searchParams.get("iss")).toBe(ORIGIN);

    // Resource mismatch on /token
    const consent3Promise = new Promise<string>((resolve) => {
      const h = (ev: MessageEvent) => {
        const m = JSON.parse(String(ev.data)) as Record<string, unknown>;
        if (m.t === "consent_req") {
          ws.removeEventListener("message", h);
          resolve(String(m.cid));
        }
      };
      ws.addEventListener("message", h);
    });
    await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=${pkce.challenge}&code_challenge_method=S256&resource=${encodeURIComponent(resource)}`,
    );
    const cid3 = await consent3Promise;
    const grant3 = await signTestGrant(device, { cid: clientId, prof: "default", scp: ["tools:read"] });
    ws.send(JSON.stringify({ v: 1, t: "consent_res", cid: cid3, approved: true, grant: grant3 }));
    const waited3 = (await (
      await SELF.fetch(`${ORIGIN}/authorize/wait?cid=${cid3}&device_id=${device.deviceId}&timeout_ms=5000`)
    ).json()) as { redirect_to: string };
    const code3 = new URL(waited3.redirect_to).searchParams.get("code")!;
    const badTarget = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code: code3,
        redirect_uri: redirectUri,
        client_id: clientId,
        code_verifier: pkce.verifier,
        resource: `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/other/mcp`,
      }),
    });
    expect(badTarget.status).toBe(400);
    expect((await badTarget.json()) as Record<string, unknown>).toEqual({ error: "invalid_target" });

    ws.close(1000, "done");
  });

  it("validates CIMD documents and rejects failure, mismatch, oversize, private hosts, and disallowed redirects", async () => {
    // Private / IP / HTTP rejected before fetching
    await expect(fetchAndValidateCimd("http://example.com/client.json", "https://chatgpt.com/cb")).rejects.toThrow(
      "cimd_https_required",
    );
    await expect(fetchAndValidateCimd("https://127.0.0.1/client.json", "https://chatgpt.com/cb")).rejects.toThrow(
      "cimd_private_host_forbidden",
    );
    await expect(fetchAndValidateCimd("https://localhost/client.json", "https://chatgpt.com/cb")).rejects.toThrow(
      "cimd_private_host_forbidden",
    );

    const cid = "https://client.example.org/oauth/client.json";
    setCimdFetchForTest(() => Promise.resolve(new Response("nope", { status: 500 })));
    await expect(fetchAndValidateCimd(cid, "https://chatgpt.com/cb")).rejects.toThrow("cimd_fetch_failed_500");

    setCimdFetchForTest(() =>
      Promise.resolve(
        Response.json({
          client_id: "https://other.example.org/oauth/client.json",
          redirect_uris: ["https://chatgpt.com/cb"],
        }),
      ),
    );
    await expect(fetchAndValidateCimd(cid, "https://chatgpt.com/cb")).rejects.toThrow("cimd_client_id_mismatch");

    setCimdFetchForTest(() =>
      Promise.resolve(
        Response.json({
          client_id: cid,
          redirect_uris: ["https://chatgpt.com/allowed"],
        }),
      ),
    );
    await expect(fetchAndValidateCimd(cid, "https://chatgpt.com/different")).rejects.toThrow(
      "cimd_redirect_uri_mismatch",
    );

    clearCimdCacheForTest();
    setCimdFetchForTest(() => Promise.resolve(new Response("x".repeat(70_000), { status: 200 })));
    await expect(fetchAndValidateCimd(cid, "https://chatgpt.com/allowed")).rejects.toThrow("cimd_document_too_large");

    clearCimdCacheForTest();
    setCimdFetchForTest(() =>
      Promise.resolve(
        Response.json({
          client_id: cid,
          client_name: "Example CIMD",
          redirect_uris: ["https://chatgpt.com/connector_platform_oauth_redirect"],
        }),
      ),
    );
    const ok = await fetchAndValidateCimd(cid, "https://chatgpt.com/connector_platform_oauth_redirect");
    expect(ok.client_name).toBe("Example CIMD");
  });

  it("uses manual redirect mode for CIMD fetches and rejects 3xx responses", async () => {
    const cid = "https://client.example.org/oauth/client.json";
    let observedRedirect: string | undefined;
    setCimdFetchForTest((_input, init) => {
      observedRedirect = init?.redirect;
      return Promise.resolve(new Response(null, { status: 302, headers: { Location: "https://evil.example/cb" } }));
    });
    await expect(fetchAndValidateCimd(cid, "https://chatgpt.com/cb")).rejects.toThrow("cimd_redirect_forbidden");
    expect(observedRedirect).toBe("manual");
  });

  it("supports CIMD with private_key_jwt on /token without explicit client_id and rejects invalid assertions", async () => {
    const { publicKey, privateKey } = await generateKeyPair("RS256", { extractable: true });
    const otherKeys = await generateKeyPair("RS256", { extractable: true });
    const publicJwk = await exportJWK(publicKey);
    publicJwk.kid = "cimd-test-1";
    publicJwk.use = "sig";
    publicJwk.alg = "RS256";

    const clientId = "https://client.example.org/oauth/client.json";
    const jwksUri = "https://client.example.org/oauth/jwks.json";
    const redirectUri = "https://chatgpt.com/connector_platform_oauth_redirect";

    setCimdFetchForTest((input) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (url === clientId) {
        return Promise.resolve(
          Response.json({
            client_id: clientId,
            client_name: "ChatGPT Test",
            redirect_uris: [redirectUri],
            token_endpoint_auth_method: "private_key_jwt",
            token_endpoint_auth_signing_alg: "RS256",
            jwks_uri: jwksUri,
          }),
        );
      }
      if (url === jwksUri) {
        return Promise.resolve(Response.json({ keys: [publicJwk] }));
      }
      return Promise.resolve(new Response("not found", { status: 404 }));
    });

    const signAssertion = async (key: typeof privateKey, aud = `${ORIGIN}/token`) =>
      new SignJWT({})
        .setProtectedHeader({ alg: "RS256", kid: "cimd-test-1" })
        .setIssuer(clientId)
        .setSubject(clientId)
        .setAudience(aud)
        .setJti(crypto.randomUUID())
        .setIssuedAt()
        .setExpirationTime("5m")
        .sign(key);

    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const pkce = await makePkcePair();
    const resource = `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/work/mcp`;

    const authRes = await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=${pkce.challenge}&code_challenge_method=S256&resource=${encodeURIComponent(resource)}&scope=tools%3Aread&state=st-jwt`,
    );
    expect(authRes.status).toBe(200);
    const consentHtml = await authRes.text();
    const cid = decodeURIComponent(/cid=([^&"]+)/.exec(consentHtml)![1]!);
    const grantJws = await signTestGrant(device, {
      cid: clientId,
      prof: "work",
      scp: ["tools:read"],
    });
    ws.send(JSON.stringify({ v: 1, t: "consent_res", cid, approved: true, grant: grantJws }));
    const waitBody = (await (
      await SELF.fetch(`${ORIGIN}/authorize/wait?cid=${encodeURIComponent(cid)}&device_id=${encodeURIComponent(device.deviceId)}`)
    ).json()) as { redirect_to: string };
    const code = new URL(waitBody.redirect_to).searchParams.get("code")!;

    // Omitting client_assertion for private_key_jwt-only client -> 401 invalid_client
    const noAssertion = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        client_id: clientId,
        code_verifier: pkce.verifier,
        resource,
      }),
    });
    expect(noAssertion.status).toBe(401);
    expect((await noAssertion.json()) as Record<string, unknown>).toEqual({ error: "invalid_client" });

    // Tampered signature -> 401 invalid_client
    const badSig = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        code_verifier: pkce.verifier,
        resource,
        client_assertion_type: CLIENT_ASSERTION_TYPE_JWT_BEARER,
        client_assertion: await signAssertion(otherKeys.privateKey),
      }),
    });
    expect(badSig.status).toBe(401);
    expect((await badSig.json()) as Record<string, unknown>).toEqual({ error: "invalid_client" });

    // Wrong audience -> 401 invalid_client
    const badAud = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        code_verifier: pkce.verifier,
        resource,
        client_assertion_type: CLIENT_ASSERTION_TYPE_JWT_BEARER,
        client_assertion: await signAssertion(privateKey, "https://other.example/token"),
      }),
    });
    expect(badAud.status).toBe(401);
    expect((await badAud.json()) as Record<string, unknown>).toEqual({ error: "invalid_client" });

    // Mismatched explicit client_id -> 401 invalid_client
    const badClientId = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        client_id: "https://impostor.example.org/oauth/client.json",
        code_verifier: pkce.verifier,
        resource,
        client_assertion_type: CLIENT_ASSERTION_TYPE_JWT_BEARER,
        client_assertion: await signAssertion(privateKey),
      }),
    });
    expect(badClientId.status).toBe(401);
    expect((await badClientId.json()) as Record<string, unknown>).toEqual({ error: "invalid_client" });

    // Valid private_key_jwt WITHOUT explicit client_id -> 200 tokens
    const tokenRes = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: redirectUri,
        code_verifier: pkce.verifier,
        resource,
        client_assertion_type: CLIENT_ASSERTION_TYPE_JWT_BEARER,
        client_assertion: await signAssertion(privateKey),
      }),
    });
    expect(tokenRes.status).toBe(200);
    const tokens = (await tokenRes.json()) as { access_token: string; refresh_token: string };
    expect(tokens.access_token).toBeTruthy();
    expect(tokens.refresh_token).toBeTruthy();

    // Refresh token WITHOUT explicit client_id -> 200 rotated tokens
    const refreshRes = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: tokens.refresh_token,
        resource,
        client_assertion_type: CLIENT_ASSERTION_TYPE_JWT_BEARER,
        client_assertion: await signAssertion(privateKey),
      }),
    });
    expect(refreshRes.status).toBe(200);
    const refreshed = (await refreshRes.json()) as { access_token: string; refresh_token: string };
    expect(refreshed.refresh_token).not.toBe(tokens.refresh_token);

    ws.close(1000, "done");
  });
});
