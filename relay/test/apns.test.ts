import { SELF } from "cloudflare:test";
import { exportJWK, exportPKCS8, generateKeyPair, jwtVerify } from "jose";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  clearApnsTokenCacheForTest,
  isValidApnsEnvironment,
  isValidApnsToken,
  sendApnsWakePush,
  setApnsMockForTest,
  type ApnsWakeArgs,
} from "../src/apns";
import { setWakeMockForTest } from "../src/fcm";
import type { EcPublicJwk } from "../src/proto/generated";
import {
  ORIGIN,
  authorizeAndGetTokens,
  connectDeviceTunnel,
  makePkcePair,
  registerDcrClient,
  signTestDeviceJwt,
  typedEnv,
  type TestDevice,
} from "./helpers";
import type { JWK } from "jose";

const SAMPLE_APNS_TOKEN = "a1b2c3d4".repeat(8); // 64 hex chars
const UPDATED_APNS_TOKEN = "deadbeef".repeat(8); // 64 hex chars

async function createApnsDevice(
  apnsToken: string = SAMPLE_APNS_TOKEN,
  apnsEnvironment: "production" | "sandbox" = "sandbox",
): Promise<TestDevice> {
  const { privateKey, publicKey } = await generateKeyPair("ES256", { extractable: true });
  const privateJwk = (await exportJWK(privateKey)) as JWK;
  const pub = (await exportJWK(publicKey)) as EcPublicJwk;
  const res = await SELF.fetch(`${ORIGIN}/v1/devices`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "cf-connecting-ip": `10.1.0.${Math.floor(Math.random() * 200) + 1}`,
    },
    body: JSON.stringify({
      public_key: pub,
      apns_token: apnsToken,
      apns_environment: apnsEnvironment,
      app_version: "0.1.0-ios-test",
    }),
  });
  if (res.status !== 201) {
    throw new Error(`APNs register failed: ${res.status} ${await res.text()}`);
  }
  const data = (await res.json()) as { device_id: string };
  return { deviceId: data.device_id, privateJwk, publicJwk: pub };
}

describe("APNs direct wake push", () => {
  afterEach(() => {
    setApnsMockForTest(null);
    setWakeMockForTest(null);
    clearApnsTokenCacheForTest();
    vi.restoreAllMocks();
  });

  it("validates hex device tokens and environments", () => {
    expect(isValidApnsToken(SAMPLE_APNS_TOKEN)).toBe(true);
    expect(isValidApnsToken("f".repeat(200))).toBe(true);
    expect(isValidApnsToken("short")).toBe(false);
    expect(isValidApnsToken("z".repeat(64))).toBe(false);
    expect(isValidApnsToken("a".repeat(202))).toBe(false);
    expect(isValidApnsToken(null)).toBe(false);

    expect(isValidApnsEnvironment("production")).toBe(true);
    expect(isValidApnsEnvironment("sandbox")).toBe(true);
    expect(isValidApnsEnvironment("staging")).toBe(false);
    expect(isValidApnsEnvironment(undefined)).toBe(false);
  });

  it("supports mock mode and fails cleanly when config or token is missing or invalid", async () => {
    expect(
      await sendApnsWakePush(
        { APNS_MOCK_MODE: "true" },
        {
          deviceId: "dev_1",
          apnsToken: null,
          environment: "production",
          requestId: "rid_mock",
          kind: "wake",
        },
      ),
    ).toEqual({ ok: true, mocked: true });

    expect(
      await sendApnsWakePush(
        {
          APNS_TEAM_ID: "TEAM123",
          APNS_KEY_ID: "KEY123",
          APNS_PRIVATE_KEY: "unused",
          APNS_BUNDLE_ID: "io.github.kurosiko.yadori",
        },
        {
          deviceId: "dev_1",
          apnsToken: "not-hex-token",
          environment: "sandbox",
          requestId: "rid_bad",
          kind: "wake",
        },
      ),
    ).toEqual({ ok: false });

    expect(
      await sendApnsWakePush(
        { APNS_TEAM_ID: "TEAM123" },
        {
          deviceId: "dev_1",
          apnsToken: SAMPLE_APNS_TOKEN,
          environment: "production",
          requestId: "rid_missing",
          kind: "wake",
        },
      ),
    ).toEqual({ ok: false });
  });

  it("signs ES256 provider JWT, caches for 50m, and sends production/sandbox wake and consent pushes", async () => {
    const { privateKey, publicKey } = await generateKeyPair("ES256", { extractable: true });
    const privatePem = await exportPKCS8(privateKey);
    const baseMs = 1_766_500_000_000;
    const baseEnv = {
      APNS_TEAM_ID: "TEAMID1234",
      APNS_KEY_ID: "KEYID56789",
      APNS_PRIVATE_KEY: privatePem.replaceAll("\n", "\\n"),
      APNS_BUNDLE_ID: "io.github.kurosiko.yadori",
    };

    const fetchSpy = vi
      .spyOn(globalThis, "fetch")
      .mockImplementation(async () => new Response("", { status: 200 }));

    // 1. Background wake on production endpoint
    const wakeRes = await sendApnsWakePush(baseEnv, {
      deviceId: "dev_prod",
      apnsToken: SAMPLE_APNS_TOKEN,
      environment: "production",
      requestId: "rid_wake_1",
      kind: "wake",
      nowMs: baseMs,
    });
    expect(wakeRes).toEqual({ ok: true, status: 200 });

    const [wakeUrl, wakeInit] = fetchSpy.mock.calls[0]!;
    expect(wakeUrl).toBe(`https://api.push.apple.com/3/device/${SAMPLE_APNS_TOKEN}`);
    const wakeHeaders = wakeInit?.headers as Record<string, string>;
    expect(wakeHeaders["apns-topic"]).toBe("io.github.kurosiko.yadori");
    expect(wakeHeaders["apns-push-type"]).toBe("background");
    expect(wakeHeaders["apns-priority"]).toBe("5");
    expect(wakeHeaders["apns-expiration"]).toBe(String(Math.floor(baseMs / 1000) + 15));
    const wakeJwt = wakeHeaders.authorization!.replace(/^bearer\s+/i, "");
    const verified = await jwtVerify(wakeJwt, publicKey, { algorithms: ["ES256"] });
    expect(verified.protectedHeader.kid).toBe("KEYID56789");
    expect(verified.payload.iss).toBe("TEAMID1234");
    expect(verified.payload.iat).toBe(Math.floor(baseMs / 1000));
    expect(JSON.parse(String(wakeInit?.body))).toEqual({
      aps: { "content-available": 1 },
      t: "wake",
      rid: "rid_wake_1",
    });

    // 2. Consent alert on sandbox endpoint within cache window reuses JWT
    const consentRes = await sendApnsWakePush(baseEnv, {
      deviceId: "dev_sbx",
      apnsToken: UPDATED_APNS_TOKEN,
      environment: "sandbox",
      requestId: "c_consent_1",
      kind: "consent",
      nowMs: baseMs + 10 * 60_000,
    });
    expect(consentRes).toEqual({ ok: true, status: 200 });

    const [consentUrl, consentInit] = fetchSpy.mock.calls[1]!;
    expect(consentUrl).toBe(`https://api.sandbox.push.apple.com/3/device/${UPDATED_APNS_TOKEN}`);
    const consentHeaders = consentInit?.headers as Record<string, string>;
    expect(consentHeaders["apns-push-type"]).toBe("alert");
    expect(consentHeaders["apns-priority"]).toBe("10");
    expect(consentHeaders["apns-expiration"]).toBe(String(Math.floor((baseMs + 10 * 60_000) / 1000) + 300));
    const consentJwt = consentHeaders.authorization!.replace(/^bearer\s+/i, "");
    expect(consentJwt).toBe(wakeJwt);

    const consentBody = JSON.parse(String(consentInit?.body)) as Record<string, unknown>;
    expect(consentBody).toEqual({
      aps: {
        alert: {
          "title-loc-key": "notif_apns_consent_title",
          "loc-key": "notif_apns_consent_body",
        },
        sound: "default",
        "content-available": 1,
      },
      t: "wake",
      kind: "consent",
      rid: "c_consent_1",
    });

    // 3. After 50 minutes, provider JWT is regenerated
    await sendApnsWakePush(baseEnv, {
      deviceId: "dev_prod",
      apnsToken: SAMPLE_APNS_TOKEN,
      environment: "production",
      requestId: "rid_wake_2",
      kind: "wake",
      nowMs: baseMs + 51 * 60_000,
    });
    const refreshedHeaders = fetchSpy.mock.calls[2]![1]?.headers as Record<string, string>;
    const refreshedJwt = refreshedHeaders.authorization!.replace(/^bearer\s+/i, "");
    expect(refreshedJwt).not.toBe(wakeJwt);
  });

  it("registers and updates APNs token via device JWT while enforcing validation and JTI replay checks", async () => {
    const { publicKey } = await generateKeyPair("ES256", { extractable: true });
    const pub = (await exportJWK(publicKey)) as EcPublicJwk;

    const badToken = await SELF.fetch(`${ORIGIN}/v1/devices`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "cf-connecting-ip": "10.2.0.1" },
      body: JSON.stringify({ public_key: pub, apns_token: "invalid-token", app_version: "0.1.0" }),
    });
    expect(badToken.status).toBe(400);
    expect(await badToken.json()).toEqual({ error: "invalid_apns_token" });

    const badEnv = await SELF.fetch(`${ORIGIN}/v1/devices`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "cf-connecting-ip": "10.2.0.2" },
      body: JSON.stringify({
        public_key: pub,
        apns_token: SAMPLE_APNS_TOKEN,
        apns_environment: "invalid",
        app_version: "0.1.0",
      }),
    });
    expect(badEnv.status).toBe(400);
    expect(await badEnv.json()).toEqual({ error: "invalid_apns_environment" });

    const device = await createApnsDevice(SAMPLE_APNS_TOKEN, "sandbox");
    const jti = "apns_jti_replay_1";
    const jwt = await signTestDeviceJwt(device, { jti });

    const updateOk = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/push`, {
      method: "PUT",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${jwt}` },
      body: JSON.stringify({ apns_token: UPDATED_APNS_TOKEN, apns_environment: "production" }),
    });
    expect(updateOk.status).toBe(200);

    // Replaying the same device JWT must fail
    const replay = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/push`, {
      method: "PUT",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${jwt}` },
      body: JSON.stringify({ apns_token: SAMPLE_APNS_TOKEN, apns_environment: "sandbox" }),
    });
    expect(replay.status).toBe(401);

    // Missing both fcm_token and apns_token keeps invalid_fcm_token contract
    const empty = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/push`, {
      method: "PUT",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${await signTestDeviceJwt(device)}` },
      body: JSON.stringify({}),
    });
    expect(empty.status).toBe(400);
    expect(await empty.json()).toEqual({ error: "invalid_fcm_token" });
  });

  it("triggers APNs consent alert and wake background pushes without retaining payloads", async () => {
    const events: ApnsWakeArgs[] = [];
    setApnsMockForTest((args) => {
      events.push(args);
      return { ok: true, mocked: true };
    });

    const device = await createApnsDevice(SAMPLE_APNS_TOKEN, "sandbox");

    // 1. Offline /authorize triggers APNs kind="consent"
    const redirectUri = "http://127.0.0.1:4321/cb";
    const clientId = await registerDcrClient(redirectUri);
    const resource = `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/default/mcp`;
    const pkce = await makePkcePair();
    const authUrl = new URL(`${ORIGIN}/authorize`);
    authUrl.searchParams.set("response_type", "code");
    authUrl.searchParams.set("client_id", clientId);
    authUrl.searchParams.set("redirect_uri", redirectUri);
    authUrl.searchParams.set("code_challenge", pkce.challenge);
    authUrl.searchParams.set("code_challenge_method", "S256");
    authUrl.searchParams.set("resource", resource);
    authUrl.searchParams.set("scope", "tools:read");
    authUrl.searchParams.set("state", "st_apns");
    const authRes = await SELF.fetch(authUrl.toString());
    expect(authRes.status).toBe(200);
    expect(events).toHaveLength(1);
    expect(events[0]).toMatchObject({
      deviceId: device.deviceId,
      apnsToken: SAMPLE_APNS_TOKEN,
      environment: "sandbox",
      kind: "consent",
    });

    // 2. Fresh APNs device: connect tunnel, issue token, disconnect, then tools/call triggers APNs kind="wake"
    const wakeDevice = await createApnsDevice(SAMPLE_APNS_TOKEN, "sandbox");
    const ws = await connectDeviceTunnel(wakeDevice);
    const auth = await authorizeAndGetTokens({ device: wakeDevice, ws, profile: "default", clientId, redirectUri });
    const initRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auth.accessToken}` },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: { protocolVersion: "2025-11-25" },
      }),
    });
    const sid = initRes.headers.get("Mcp-Session-Id")!;
    ws.close(1000, "offline");
    await new Promise((r) => setTimeout(r, 30));

    const prevWake = typedEnv.WAKE_TIMEOUT_MS;
    typedEnv.WAKE_TIMEOUT_MS = "150";
    const sentinel = "TOP_SECRET_IOS_PAYLOAD_SENTINEL_987654";
    const logSpy = vi.spyOn(console, "log");
    try {
      const callRes = await SELF.fetch(auth.resource, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${auth.accessToken}`,
          "Mcp-Session-Id": sid,
        },
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: 2,
          method: "tools/call",
          params: { name: "hello__greet", arguments: { name: sentinel } },
        }),
      });
      expect(callRes.status).toBe(200);
      const body = (await callRes.json()) as { result: { isError: boolean } };
      expect(body.result.isError).toBe(true);
    } finally {
      typedEnv.WAKE_TIMEOUT_MS = prevWake;
    }

    expect(events).toHaveLength(2);
    expect(events[1]).toMatchObject({
      deviceId: wakeDevice.deviceId,
      apnsToken: SAMPLE_APNS_TOKEN,
      environment: "sandbox",
      kind: "wake",
    });

    const logged = logSpy.mock.calls.map((c) => JSON.stringify(c)).join("\n");
    expect(logged).not.toContain(sentinel);
    expect(logged).not.toContain(SAMPLE_APNS_TOKEN);

    const dump = await typedEnv.DEVICE_HUB.get(typedEnv.DEVICE_HUB.idFromName(`dev:${wakeDevice.deviceId}`)).debugDumpAllStorageStringsForTest();
    expect(dump.join("\n")).not.toContain(sentinel);
  });
});
