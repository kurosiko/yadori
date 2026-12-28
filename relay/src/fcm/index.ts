import { SignJWT, importPKCS8 } from "jose";

import {
  sendApnsWakePush,
  type ApnsConfig,
  type ApnsEnvironment,
  type ApnsWakeKind,
} from "../apns";

export interface FcmConfig {
  FCM_PROJECT_ID?: string;
  FCM_CLIENT_EMAIL?: string;
  FCM_PRIVATE_KEY?: string;
  FCM_ACCESS_TOKEN?: string;
  FCM_MOCK_MODE?: string;
  WAKE_WEBHOOK_URL?: string;
}

export interface WakeResult {
  ok: boolean;
  mocked?: boolean;
  status?: number;
}

export type WakeMockFn = (args: {
  deviceId: string;
  fcmToken: string | null;
  requestId: string;
}) => Promise<WakeResult> | WakeResult;

let cachedAccessToken: { token: string; expiresAtMs: number } | null = null;
let mockWakeFn: WakeMockFn | null = null;

export function setWakeMockForTest(fn: WakeMockFn | null): void {
  mockWakeFn = fn;
}

export function clearFcmTokenCacheForTest(): void {
  cachedAccessToken = null;
}

async function getGoogleAccessToken(
  clientEmail: string,
  privateKeyPem: string,
  nowMs = Date.now(),
): Promise<string> {
  if (cachedAccessToken && cachedAccessToken.expiresAtMs > nowMs) {
    return cachedAccessToken.token;
  }
  const normalizedPem = privateKeyPem.replaceAll("\\n", "\n");
  const key = await importPKCS8(normalizedPem, "RS256");
  const nowSecs = Math.floor(nowMs / 1000);
  const assertion = await new SignJWT({
    scope: "https://www.googleapis.com/auth/firebase.messaging",
  })
    .setProtectedHeader({ alg: "RS256", typ: "JWT" })
    .setIssuer(clientEmail)
    .setSubject(clientEmail)
    .setAudience("https://oauth2.googleapis.com/token")
    .setIssuedAt(nowSecs)
    .setExpirationTime(nowSecs + 3600)
    .sign(key);

  const res = await fetch("https://oauth2.googleapis.com/token", {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({
      grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer",
      assertion,
    }),
  });
  if (!res.ok) {
    throw new Error(`fcm_oauth_failed_${res.status}`);
  }
  const data = (await res.json()) as { access_token?: string };
  if (!data.access_token) {
    throw new Error("fcm_oauth_missing_token");
  }
  // Cache for 50 minutes per §7.7.
  cachedAccessToken = {
    token: data.access_token,
    expiresAtMs: nowMs + 50 * 60_000,
  };
  return data.access_token;
}

export async function sendWakePush(
  env: FcmConfig,
  deviceId: string,
  fcmToken: string | null,
  requestId: string,
): Promise<WakeResult> {
  if (mockWakeFn) {
    return mockWakeFn({ deviceId, fcmToken, requestId });
  }
  if (env.WAKE_WEBHOOK_URL) {
    try {
      const res = await fetch(env.WAKE_WEBHOOK_URL, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ t: "wake", rid: requestId, device_id: deviceId }),
      });
      return { ok: res.ok, mocked: true, status: res.status };
    } catch {
      return { ok: false, mocked: true };
    }
  }
  if (env.FCM_MOCK_MODE === "true") {
    return { ok: true, mocked: true };
  }
  if (!fcmToken || !env.FCM_PROJECT_ID) {
    return { ok: false };
  }
  try {
    const accessToken =
      env.FCM_CLIENT_EMAIL && env.FCM_PRIVATE_KEY
        ? await getGoogleAccessToken(env.FCM_CLIENT_EMAIL, env.FCM_PRIVATE_KEY)
        : env.FCM_ACCESS_TOKEN;
    if (!accessToken) {
      return { ok: false };
    }
    const res = await fetch(
      `https://fcm.googleapis.com/v1/projects/${encodeURIComponent(env.FCM_PROJECT_ID)}/messages:send`,
      {
        method: "POST",
        headers: {
          Authorization: `Bearer ${accessToken}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          message: {
            token: fcmToken,
            data: { t: "wake", rid: requestId },
            android: { priority: "high", ttl: "15s" },
          },
        }),
      },
    );
    return { ok: res.ok, status: res.status };
  } catch {
    return { ok: false };
  }
}

export async function sendWakeToDevice(
  env: FcmConfig & ApnsConfig,
  args: {
    deviceId: string;
    fcmToken: string | null;
    apnsToken: string | null;
    apnsEnvironment: ApnsEnvironment | null;
    requestId: string;
    kind: ApnsWakeKind;
  },
): Promise<WakeResult> {
  if (mockWakeFn) {
    return mockWakeFn({
      deviceId: args.deviceId,
      fcmToken: args.fcmToken,
      requestId: args.requestId,
    });
  }
  if (env.WAKE_WEBHOOK_URL) {
    return sendWakePush(env, args.deviceId, args.fcmToken, args.requestId);
  }
  if (args.apnsToken) {
    return sendApnsWakePush(env, {
      deviceId: args.deviceId,
      apnsToken: args.apnsToken,
      environment: args.apnsEnvironment ?? "production",
      requestId: args.requestId,
      kind: args.kind,
    });
  }
  return sendWakePush(env, args.deviceId, args.fcmToken, args.requestId);
}
