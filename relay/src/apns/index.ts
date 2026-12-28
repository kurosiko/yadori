import { SignJWT, importPKCS8 } from "jose";

export interface ApnsConfig {
  APNS_TEAM_ID?: string;
  APNS_KEY_ID?: string;
  APNS_PRIVATE_KEY?: string;
  APNS_BUNDLE_ID?: string;
  APNS_MOCK_MODE?: string;
}

export type ApnsEnvironment = "production" | "sandbox";
export type ApnsWakeKind = "wake" | "consent";

export interface ApnsWakeResult {
  ok: boolean;
  mocked?: boolean;
  status?: number;
}

export interface ApnsWakeArgs {
  deviceId: string;
  apnsToken: string | null;
  environment: ApnsEnvironment;
  requestId: string;
  kind: ApnsWakeKind;
  nowMs?: number;
}

export type ApnsMockFn = (args: ApnsWakeArgs) => Promise<ApnsWakeResult> | ApnsWakeResult;

const cachedProviderTokens = new Map<string, { token: string; expiresAtMs: number }>();
let mockApnsFn: ApnsMockFn | null = null;

export function setApnsMockForTest(fn: ApnsMockFn | null): void {
  mockApnsFn = fn;
}

export function clearApnsTokenCacheForTest(): void {
  cachedProviderTokens.clear();
}

export function isValidApnsToken(token: unknown): token is string {
  return typeof token === "string" && /^[0-9a-fA-F]{64,200}$/.test(token);
}

export function isValidApnsEnvironment(env: unknown): env is ApnsEnvironment {
  return env === "production" || env === "sandbox";
}

async function getApnsProviderJwt(
  teamId: string,
  keyId: string,
  privateKeyPem: string,
  nowMs = Date.now(),
): Promise<string> {
  const cacheKey = `${teamId}:${keyId}`;
  const cached = cachedProviderTokens.get(cacheKey);
  if (cached && cached.expiresAtMs > nowMs) {
    return cached.token;
  }
  const normalizedPem = privateKeyPem.replaceAll("\\n", "\n");
  const key = await importPKCS8(normalizedPem, "ES256");
  const nowSecs = Math.floor(nowMs / 1000);
  const jwt = await new SignJWT({})
    .setProtectedHeader({ alg: "ES256", kid: keyId })
    .setIssuer(teamId)
    .setIssuedAt(nowSecs)
    .sign(key);

  // Apple accepts provider tokens for up to 60 minutes; cache for 50 minutes.
  cachedProviderTokens.set(cacheKey, {
    token: jwt,
    expiresAtMs: nowMs + 50 * 60_000,
  });
  return jwt;
}

/**
 * Sends a zero-sensitive-data APNs HTTP/2 wake push directly from the relay.
 * Never logs device tokens, provider keys, or request payloads.
 */
export async function sendApnsWakePush(
  env: ApnsConfig,
  args: ApnsWakeArgs,
): Promise<ApnsWakeResult> {
  if (mockApnsFn) {
    return mockApnsFn(args);
  }
  if (env.APNS_MOCK_MODE === "true") {
    return { ok: true, mocked: true };
  }
  if (
    !isValidApnsToken(args.apnsToken) ||
    !env.APNS_TEAM_ID ||
    !env.APNS_KEY_ID ||
    !env.APNS_PRIVATE_KEY ||
    !env.APNS_BUNDLE_ID
  ) {
    return { ok: false };
  }

  try {
    const nowMs = args.nowMs ?? Date.now();
    const nowSecs = Math.floor(nowMs / 1000);
    const jwt = await getApnsProviderJwt(
      env.APNS_TEAM_ID,
      env.APNS_KEY_ID,
      env.APNS_PRIVATE_KEY,
      nowMs,
    );
    const host =
      args.environment === "sandbox"
        ? "https://api.sandbox.push.apple.com"
        : "https://api.push.apple.com";
    const isConsent = args.kind === "consent";
    const payload = isConsent
      ? {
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
          rid: args.requestId,
        }
      : {
          aps: {
            "content-available": 1,
          },
          t: "wake",
          rid: args.requestId,
        };

    const res = await fetch(`${host}/3/device/${encodeURIComponent(args.apnsToken)}`, {
      method: "POST",
      headers: {
        authorization: `bearer ${jwt}`,
        "apns-topic": env.APNS_BUNDLE_ID,
        "apns-push-type": isConsent ? "alert" : "background",
        "apns-priority": isConsent ? "10" : "5",
        "apns-expiration": String(nowSecs + (isConsent ? 300 : 15)),
        "content-type": "application/json",
      },
      body: JSON.stringify(payload),
    });
    return { ok: res.ok, status: res.status };
  } catch {
    return { ok: false };
  }
}
