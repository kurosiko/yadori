import { SELF, env } from "cloudflare:test";
import { SignJWT, exportJWK, generateKeyPair, importJWK, type JWK } from "jose";

import { base64UrlEncode, signGrantJws } from "../src/proto/crypto";
import type { EcPublicJwk, GrantClaims } from "../src/proto/generated";
import type { RelayEnv } from "../src/hub/device-hub";

export const ORIGIN = "https://relay.example.test";
export const typedEnv = env as unknown as RelayEnv;

export interface TestDevice {
  deviceId: string;
  privateJwk: JWK;
  publicJwk: EcPublicJwk;
}

export async function createTestDevice(fcmToken = "fcm_test_token"): Promise<TestDevice> {
  const { privateKey, publicKey } = await generateKeyPair("ES256", { extractable: true });
  const privateJwk = await exportJWK(privateKey);
  const pub = (await exportJWK(publicKey)) as EcPublicJwk;
  const res = await SELF.fetch(`${ORIGIN}/v1/devices`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "cf-connecting-ip": `10.0.0.${Math.floor(Math.random() * 200) + 1}` },
    body: JSON.stringify({ public_key: pub, fcm_token: fcmToken, app_version: "0.1.0-test" }),
  });
  if (res.status !== 201) {
    throw new Error(`register failed: ${res.status} ${await res.text()}`);
  }
  const data = (await res.json()) as { device_id: string };
  return { deviceId: data.device_id, privateJwk, publicJwk: pub };
}

export async function signTestDeviceJwt(
  device: TestDevice,
  overrides: Partial<{ sub: string; aud: string; iat: number; exp: number; jti: string }> = {},
): Promise<string> {
  const now = Math.floor(Date.now() / 1000);
  const key = await importJWK({ ...device.privateJwk, alg: "ES256" }, "ES256");
  return new SignJWT({ jti: overrides.jti ?? crypto.randomUUID() })
    .setProtectedHeader({ alg: "ES256", typ: "JWT" })
    .setSubject(overrides.sub ?? device.deviceId)
    .setAudience(overrides.aud ?? ORIGIN)
    .setIssuedAt(overrides.iat ?? now)
    .setExpirationTime(overrides.exp ?? now + 60)
    .sign(key);
}

export async function signTestGrant(
  device: TestDevice,
  overrides: Partial<GrantClaims> & { cid: string; prof: string },
): Promise<string> {
  const now = Math.floor(Date.now() / 1000);
  return signGrantJws(
    {
      iss: overrides.iss ?? device.deviceId,
      gid: overrides.gid ?? `g_${crypto.randomUUID().replaceAll("-", "")}`,
      cid: overrides.cid,
      prof: overrides.prof,
      scp: overrides.scp ?? ["tools:read", "tools:write"],
      iat: overrides.iat ?? now - 5,
      exp: overrides.exp ?? now + 86_400,
    },
    device.privateJwk,
  );
}

export async function connectDeviceTunnel(device: TestDevice, jwt?: string): Promise<WebSocket> {
  const token = jwt ?? (await signTestDeviceJwt(device));
  const res = await SELF.fetch(`${ORIGIN}/v1/devices/${encodeURIComponent(device.deviceId)}/tunnel`, {
    headers: {
      Upgrade: "websocket",
      Authorization: `Bearer ${token}`,
    },
  });
  if (res.status !== 101 || !res.webSocket) {
    throw new Error(`tunnel upgrade failed: ${res.status} ${await res.text()}`);
  }
  res.webSocket.accept();
  return res.webSocket;
}

export async function makePkcePair(): Promise<{ verifier: string; challenge: string }> {
  const raw = new Uint8Array(32);
  crypto.getRandomValues(raw);
  const verifier = base64UrlEncode(raw) + "abcdefghijklmno";
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier)));
  return { verifier, challenge: base64UrlEncode(digest) };
}

export async function registerDcrClient(redirectUri = "http://127.0.0.1:4321/cb"): Promise<string> {
  const res = await SELF.fetch(`${ORIGIN}/register`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      client_name: "Test Client",
      redirect_uris: [redirectUri],
      token_endpoint_auth_method: "none",
    }),
  });
  if (res.status !== 201) {
    throw new Error(`DCR failed: ${res.status} ${await res.text()}`);
  }
  const data = (await res.json()) as { client_id: string };
  return data.client_id;
}

export async function authorizeAndGetTokens(args: {
  device: TestDevice;
  ws: WebSocket;
  profile: string;
  redirectUri?: string;
  scope?: string;
  clientId?: string;
}): Promise<{ accessToken: string; refreshToken: string; clientId: string; redirectUri: string; resource: string }> {
  const redirectUri = args.redirectUri ?? "http://127.0.0.1:4321/cb";
  const clientId = args.clientId ?? (await registerDcrClient(redirectUri));
  const resource = `${ORIGIN}/d/${encodeURIComponent(args.device.deviceId)}/p/${encodeURIComponent(args.profile)}/mcp`;
  const pkce = await makePkcePair();
  const state = "state_" + crypto.randomUUID();

  const consentPromise = new Promise<{ cid: string; match_code: string }>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timed out waiting for consent_req")), 5000);
    const handler = (ev: MessageEvent) => {
      const msg = JSON.parse(String(ev.data)) as Record<string, unknown>;
      if (msg.t === "consent_req") {
        clearTimeout(timer);
        args.ws.removeEventListener("message", handler);
        resolve({ cid: String(msg.cid), match_code: String(msg.match_code) });
      }
    };
    args.ws.addEventListener("message", handler);
  });

  const authUrl = new URL(`${ORIGIN}/authorize`);
  authUrl.searchParams.set("response_type", "code");
  authUrl.searchParams.set("client_id", clientId);
  authUrl.searchParams.set("redirect_uri", redirectUri);
  authUrl.searchParams.set("code_challenge", pkce.challenge);
  authUrl.searchParams.set("code_challenge_method", "S256");
  authUrl.searchParams.set("resource", resource);
  authUrl.searchParams.set("scope", args.scope ?? "tools:read tools:write");
  authUrl.searchParams.set("state", state);

  const authRes = await SELF.fetch(authUrl.toString());
  if (authRes.status !== 200) {
    throw new Error(`/authorize failed: ${authRes.status} ${await authRes.text()}`);
  }
  const html = await authRes.text();
  const consentReq = await consentPromise;
  if (!html.includes(`data-match-code="${consentReq.match_code}"`)) {
    throw new Error("match code missing from /authorize HTML");
  }

  const grantJws = await signTestGrant(args.device, {
    cid: clientId,
    prof: args.profile,
    scp: (args.scope ?? "tools:read tools:write").split(/\s+/),
  });
  args.ws.send(JSON.stringify({ v: 1, t: "consent_res", cid: consentReq.cid, approved: true, grant: grantJws }));

  const waitRes = await SELF.fetch(
    `${ORIGIN}/authorize/wait?cid=${encodeURIComponent(consentReq.cid)}&device_id=${encodeURIComponent(args.device.deviceId)}&timeout_ms=5000`,
  );
  const waitBody = (await waitRes.json()) as { status: string; redirect_to: string };
  if (waitBody.status !== "approved") {
    throw new Error(`consent wait unexpected status: ${JSON.stringify(waitBody)}`);
  }
  const redirected = new URL(waitBody.redirect_to);
  if (redirected.searchParams.get("iss") !== ORIGIN || redirected.searchParams.get("state") !== state) {
    throw new Error(`missing iss/state in redirect: ${waitBody.redirect_to}`);
  }
  const code = redirected.searchParams.get("code")!;

  const tokenRes = await SELF.fetch(`${ORIGIN}/token`, {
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
  if (tokenRes.status !== 200) {
    throw new Error(`/token failed: ${tokenRes.status} ${await tokenRes.text()}`);
  }
  const tokens = (await tokenRes.json()) as { access_token: string; refresh_token: string };
  return { accessToken: tokens.access_token, refreshToken: tokens.refresh_token, clientId, redirectUri, resource };
}

export function parseSseEvents(text: string): unknown[] {
  const out: unknown[] = [];
  for (const block of text.split("\n\n")) {
    const dataLine = block.split("\n").find((l) => l.startsWith("data: "));
    if (dataLine) {
      out.push(JSON.parse(dataLine.slice("data: ".length)));
    }
  }
  return out;
}
