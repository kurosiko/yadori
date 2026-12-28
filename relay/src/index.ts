import { Hono } from "hono";

import { isValidApnsEnvironment, isValidApnsToken, type ApnsEnvironment } from "./apns";
import {
  DEFAULT_REGISTER_RATE_LIMIT_MAX,
  DEFAULT_REGISTER_RATE_LIMIT_WINDOW_SECS,
  DeviceHub,
  type RelayEnv,
} from "./hub/device-hub";
import {
  fetchAndValidateCimd,
  fetchCimdDocument,
  isCimdClientId,
  verifyPrivateKeyJwtAssertion,
} from "./oauth/cimd";
import { renderAuthorizePage } from "./oauth/html";
import { authorizationServerMetadata, parseResourceUrl, protectedResourceMetadata } from "./oauth/metadata";
import { isAllowedRedirectUri, normalizeScopes, redirectHost } from "./oauth/providers";
import { isValidEcPublicJwk, newUlid, verifyAccessToken } from "./proto/crypto";

const app = new Hono<{ Bindings: RelayEnv }>();

function getOrigin(c: { req: { url: string }; env: RelayEnv }): string {
  return c.env.RELAY_ORIGIN ?? new URL(c.req.url).origin;
}

function globalStub(env: RelayEnv) {
  return env.DEVICE_HUB.get(env.DEVICE_HUB.idFromName("__global__"));
}

function deviceStub(env: RelayEnv, deviceId: string) {
  return env.DEVICE_HUB.get(env.DEVICE_HUB.idFromName(`dev:${deviceId}`));
}

function parseDeviceIdFromOpaqueToken(token: string, expectedPrefix: "yc1." | "yr1."): string | null {
  if (!token.startsWith(expectedPrefix)) return null;
  const rest = token.slice(expectedPrefix.length);
  const dot = rest.indexOf(".");
  if (dot <= 0) return null;
  return rest.slice(0, dot);
}

function allowCustomHttps(env: RelayEnv): boolean {
  return env.ALLOW_CUSTOM_HTTPS_REDIRECTS === "true";
}

function bearerChallenge(origin: string, deviceId: string, profile: string, error?: string): string {
  const metadataUrl = `${origin}/.well-known/oauth-protected-resource/d/${encodeURIComponent(deviceId)}/p/${encodeURIComponent(profile)}/mcp`;
  const parts = [`Bearer resource_metadata="${metadataUrl}"`];
  if (error) {
    parts.push(`error="${error}"`);
  }
  return parts.join(", ");
}

app.get("/healthz", (c) => c.json({ ok: true }));

// --- Device registration & tunnel ---

app.post("/v1/devices", async (c) => {
  const ip = c.req.header("cf-connecting-ip") ?? c.req.header("x-forwarded-for")?.split(",")[0]?.trim() ?? "local";
  const max = Number(c.env.REGISTER_RATE_LIMIT_MAX) > 0
    ? Math.floor(Number(c.env.REGISTER_RATE_LIMIT_MAX))
    : DEFAULT_REGISTER_RATE_LIMIT_MAX;
  const allowed = await globalStub(c.env).checkGlobalRateLimit(
    `register:${ip}`,
    max,
    DEFAULT_REGISTER_RATE_LIMIT_WINDOW_SECS,
  );
  if (!allowed) {
    return c.json({ error: "rate_limited" }, 429, { "Retry-After": "60" });
  }

  let body: Record<string, unknown>;
  try {
    body = (await c.req.json()) as Record<string, unknown>;
  } catch {
    return c.json({ error: "invalid_json" }, 400);
  }
  if (!isValidEcPublicJwk(body.public_key)) {
    return c.json({ error: "invalid_public_key" }, 400);
  }
  const fcmToken = typeof body.fcm_token === "string" && body.fcm_token.length > 0 ? body.fcm_token : null;
  let apnsToken: string | null = null;
  let apnsEnvironment: ApnsEnvironment | null = null;
  if (body.apns_token !== undefined && body.apns_token !== null) {
    if (!isValidApnsToken(body.apns_token)) {
      return c.json({ error: "invalid_apns_token" }, 400);
    }
    apnsToken = body.apns_token;
    if (body.apns_environment !== undefined && body.apns_environment !== null) {
      if (!isValidApnsEnvironment(body.apns_environment)) {
        return c.json({ error: "invalid_apns_environment" }, 400);
      }
      apnsEnvironment = body.apns_environment;
    } else {
      apnsEnvironment = "production";
    }
  } else if (body.apns_environment !== undefined && body.apns_environment !== null) {
    if (!isValidApnsEnvironment(body.apns_environment)) {
      return c.json({ error: "invalid_apns_environment" }, 400);
    }
  }
  const appVersion = typeof body.app_version === "string" && body.app_version.length > 0 ? body.app_version : "0.0.0";
  const deviceId = `dev_${newUlid()}`;
  await deviceStub(c.env, deviceId).registerDevice({
    deviceId,
    publicKey: body.public_key,
    fcmToken,
    apnsToken,
    apnsEnvironment,
    appVersion,
  });
  return c.json({ device_id: deviceId }, 201);
});

app.put("/v1/devices/:id/push", async (c) => {
  const deviceId = c.req.param("id");
  let body: Record<string, unknown>;
  try {
    body = (await c.req.json()) as Record<string, unknown>;
  } catch {
    return c.json({ error: "invalid_json" }, 400);
  }
  const hasFcm = body.fcm_token !== undefined;
  const hasApns = body.apns_token !== undefined;
  if (!hasFcm && !hasApns) {
    return c.json({ error: "invalid_fcm_token" }, 400);
  }
  let fcmToken: string | undefined;
  if (hasFcm) {
    if (typeof body.fcm_token !== "string" || body.fcm_token.length === 0) {
      return c.json({ error: "invalid_fcm_token" }, 400);
    }
    fcmToken = body.fcm_token;
  }
  let apnsToken: string | undefined;
  let apnsEnvironment: ApnsEnvironment | undefined;
  if (hasApns) {
    if (!isValidApnsToken(body.apns_token)) {
      return c.json({ error: "invalid_apns_token" }, 400);
    }
    apnsToken = body.apns_token;
    if (body.apns_environment !== undefined && body.apns_environment !== null) {
      if (!isValidApnsEnvironment(body.apns_environment)) {
        return c.json({ error: "invalid_apns_environment" }, 400);
      }
      apnsEnvironment = body.apns_environment;
    } else {
      apnsEnvironment = "production";
    }
  }
  const res = await deviceStub(c.env, deviceId).updatePushToken({
    deviceId,
    authHeader: c.req.header("Authorization") ?? null,
    expectedAud: getOrigin(c),
    fcmToken,
    apnsToken,
    apnsEnvironment,
  });
  if (!res.ok) {
    return c.json({ error: res.status === 404 ? "not_found" : "unauthorized" }, res.status as 401 | 404);
  }
  return c.json({ ok: true });
});

app.get("/v1/devices/:id/tunnel", (c) => {
  const deviceId = c.req.param("id");
  return deviceStub(c.env, deviceId).fetch(c.req.raw);
});

// --- OAuth 2.1 Discovery (RFC 8414 & RFC 9728) ---

app.get("/.well-known/oauth-authorization-server", (c) => {
  return c.json(authorizationServerMetadata(getOrigin(c)));
});

app.get("/.well-known/oauth-protected-resource/d/:id/p/:profile/mcp", (c) => {
  return c.json(protectedResourceMetadata(getOrigin(c), c.req.param("id"), c.req.param("profile")));
});

// --- Dynamic Client Registration (RFC 7591) ---

app.post("/register", async (c) => {
  let body: Record<string, unknown>;
  try {
    body = (await c.req.json()) as Record<string, unknown>;
  } catch {
    return c.json({ error: "invalid_client_metadata" }, 400);
  }
  if (
    !Array.isArray(body.redirect_uris) ||
    body.redirect_uris.length === 0 ||
    !body.redirect_uris.every((u) => typeof u === "string")
  ) {
    return c.json({ error: "invalid_redirect_uri" }, 400);
  }
  const customHttps = allowCustomHttps(c.env);
  for (const uri of body.redirect_uris as string[]) {
    if (!isAllowedRedirectUri(uri, customHttps)) {
      return c.json({ error: "invalid_redirect_uri" }, 400);
    }
  }
  const authMethod =
    typeof body.token_endpoint_auth_method === "string" ? body.token_endpoint_auth_method : "none";
  if (authMethod !== "none" && authMethod !== "private_key_jwt") {
    return c.json({ error: "invalid_client_metadata" }, 400);
  }
  const clientId = `dcr_${newUlid()}`;
  const clientName = typeof body.client_name === "string" ? body.client_name.slice(0, 128) : undefined;
  await globalStub(c.env).registerDcrClient({
    client_id: clientId,
    client_name: clientName,
    redirect_uris: body.redirect_uris as string[],
    token_endpoint_auth_method: authMethod,
  });
  return c.json(
    {
      client_id: clientId,
      ...(clientName ? { client_name: clientName } : {}),
      redirect_uris: body.redirect_uris,
      token_endpoint_auth_method: authMethod,
      grant_types: ["authorization_code", "refresh_token"],
      response_types: ["code"],
    },
    201,
  );
});

// --- OAuth Authorization Endpoint ---

app.get("/authorize", async (c) => {
  const origin = getOrigin(c);
  const responseType = c.req.query("response_type");
  const clientId = c.req.query("client_id");
  const redirectUri = c.req.query("redirect_uri");
  const codeChallenge = c.req.query("code_challenge");
  const codeChallengeMethod = c.req.query("code_challenge_method");
  const resource = c.req.query("resource");
  const state = c.req.query("state") ?? null;
  const scopes = normalizeScopes(c.req.query("scope"));

  if (responseType !== "code" || !clientId || !redirectUri) {
    return c.json({ error: "invalid_request" }, 400);
  }
  if (!codeChallenge || codeChallengeMethod !== "S256") {
    return c.json({ error: "invalid_request", error_description: "PKCE S256 is required" }, 400);
  }
  if (!resource) {
    return c.json({ error: "invalid_target", error_description: "resource parameter is required" }, 400);
  }
  if (scopes.length === 0) {
    return c.json({ error: "invalid_scope" }, 400);
  }
  const parsedResource = parseResourceUrl(resource, origin);
  if (!parsedResource) {
    return c.json({ error: "invalid_target" }, 400);
  }

  let clientName: string | undefined;
  if (isCimdClientId(clientId)) {
    try {
      const doc = await fetchAndValidateCimd(clientId, redirectUri);
      clientName = doc.client_name;
    } catch (err) {
      const code = err instanceof Error ? err.message : "invalid_client";
      return c.json({ error: "invalid_client", error_description: code }, 400);
    }
  } else {
    const client = await globalStub(c.env).getDcrClient(clientId);
    if (!client) {
      return c.json({ error: "invalid_client" }, 400);
    }
    if (!client.redirect_uris.includes(redirectUri)) {
      return c.json({ error: "invalid_redirect_uri" }, 400);
    }
    clientName = client.client_name ?? undefined;
  }

  const host = redirectHost(redirectUri);
  const created = await deviceStub(c.env, parsedResource.deviceId).createConsent({
    deviceId: parsedResource.deviceId,
    clientId,
    clientName,
    redirectUri,
    redirectHost: host,
    profile: parsedResource.profile,
    scopes,
    codeChallenge,
    state,
    resource: parsedResource.canonicalUrl,
    issuer: origin,
  });
  if (!created.ok) {
    return c.json({ error: created.error }, created.status as 404 | 429);
  }

  return renderAuthorizePage({
    consentId: created.cid,
    deviceId: parsedResource.deviceId,
    clientId,
    clientName,
    redirectHost: host,
    profile: parsedResource.profile,
    scopes,
    matchCode: created.matchCode,
    expiresAt: created.expiresAt,
  });
});

app.get("/authorize/wait", async (c) => {
  const cid = c.req.query("cid");
  const deviceId = c.req.query("device_id");
  if (!cid || !deviceId) {
    return c.json({ error: "invalid_request" }, 400);
  }
  const timeoutParam = Number(c.req.query("timeout_ms"));
  const timeoutMs = Number.isFinite(timeoutParam) && timeoutParam > 0 ? Math.min(timeoutParam, 25_000) : 20_000;
  const result = await deviceStub(c.env, deviceId).waitForConsent(cid, timeoutMs);
  return c.json(result.body, result.httpStatus as 200 | 404, { "Cache-Control": "no-store" });
});

// --- OAuth Token Endpoint ---

app.post("/token", async (c) => {
  const origin = getOrigin(c);
  const contentType = c.req.header("Content-Type") ?? "";
  let params: Record<string, string> = {};
  if (contentType.includes("application/x-www-form-urlencoded")) {
    const form = await c.req.formData();
    for (const [k, v] of form.entries()) {
      params[k] = String(v);
    }
  } else if (contentType.includes("application/json")) {
    const json = (await c.req.json()) as Record<string, unknown>;
    for (const [k, v] of Object.entries(json)) {
      if (typeof v === "string") params[k] = v;
    }
  } else {
    return c.json({ error: "invalid_request" }, 400);
  }

  const grantType = params.grant_type;
  if (!grantType) {
    return c.json({ error: "invalid_request" }, 400);
  }
  let clientId: string;
  if (params.client_assertion !== undefined || params.client_assertion_type !== undefined) {
    try {
      clientId = await verifyPrivateKeyJwtAssertion({
        clientAssertion: params.client_assertion ?? "",
        clientAssertionType: params.client_assertion_type ?? "",
        explicitClientId: params.client_id ?? null,
        expectedTokenEndpoint: `${origin}/token`,
        expectedIssuer: origin,
      });
    } catch {
      return c.json({ error: "invalid_client" }, 401, { "Cache-Control": "no-store" });
    }
  } else {
    if (!params.client_id) {
      return c.json({ error: "invalid_request" }, 400);
    }
    clientId = params.client_id;
    if (isCimdClientId(clientId)) {
      let doc;
      try {
        doc = await fetchCimdDocument(clientId);
      } catch {
        return c.json({ error: "invalid_client" }, 401, { "Cache-Control": "no-store" });
      }
      if (
        doc.token_endpoint_auth_method === "private_key_jwt" &&
        !doc.token_endpoint_auth_methods_supported?.includes("none")
      ) {
        return c.json({ error: "invalid_client" }, 401, { "Cache-Control": "no-store" });
      }
    }
  }
  const { privateJwk } = await globalStub(c.env).getRelaySigningKeys();

  if (grantType === "authorization_code") {
    const code = params.code;
    const redirectUri = params.redirect_uri;
    const codeVerifier = params.code_verifier;
    if (!code || !redirectUri || !codeVerifier) {
      return c.json({ error: "invalid_request" }, 400);
    }
    const deviceId = parseDeviceIdFromOpaqueToken(code, "yc1.");
    if (!deviceId) {
      return c.json({ error: "invalid_grant" }, 400);
    }
    const res = await deviceStub(c.env, deviceId).exchangeAuthCode({
      deviceId,
      code,
      redirectUri,
      clientId,
      codeVerifier,
      resource: params.resource ?? null,
      issuer: origin,
      signingPrivateJwk: privateJwk,
    });
    if (!res.ok) {
      return c.json({ error: res.error }, res.status as 400, { "Cache-Control": "no-store" });
    }
    return c.json(res.body, 200, { "Cache-Control": "no-store" });
  }

  if (grantType === "refresh_token") {
    const refreshToken = params.refresh_token;
    if (!refreshToken) {
      return c.json({ error: "invalid_request" }, 400);
    }
    const deviceId = parseDeviceIdFromOpaqueToken(refreshToken, "yr1.");
    if (!deviceId) {
      return c.json({ error: "invalid_grant" }, 400);
    }
    const res = await deviceStub(c.env, deviceId).rotateRefreshToken({
      deviceId,
      refreshToken,
      clientId,
      resource: params.resource ?? null,
      issuer: origin,
      signingPrivateJwk: privateJwk,
    });
    if (!res.ok) {
      return c.json({ error: res.error }, res.status as 400, { "Cache-Control": "no-store" });
    }
    return c.json(res.body, 200, { "Cache-Control": "no-store" });
  }

  return c.json({ error: "unsupported_grant_type" }, 400);
});

// --- MCP Streamable HTTP Endpoint ---

app.on(["POST", "GET", "DELETE"], "/d/:id/p/:profile/mcp", async (c) => {
  const origin = getOrigin(c);
  const deviceId = c.req.param("id");
  const profile = c.req.param("profile");
  const resourceUrl = `${origin}/d/${encodeURIComponent(deviceId)}/p/${encodeURIComponent(profile)}/mcp`;

  const authHeader = c.req.header("Authorization");
  if (!authHeader || !authHeader.startsWith("Bearer ")) {
    return c.json({ error: "unauthorized" }, 401, {
      "WWW-Authenticate": bearerChallenge(origin, deviceId, profile),
    });
  }
  const token = authHeader.slice("Bearer ".length).trim();
  const { publicJwk } = await globalStub(c.env).getRelaySigningKeys();
  let claims;
  try {
    claims = await verifyAccessToken(token, publicJwk, origin, resourceUrl);
  } catch {
    return c.json({ error: "invalid_token" }, 401, {
      "WWW-Authenticate": bearerChallenge(origin, deviceId, profile, "invalid_token"),
    });
  }
  if (claims.prof !== profile) {
    return c.json({ error: "invalid_token" }, 403, {
      "WWW-Authenticate": bearerChallenge(origin, deviceId, profile, "insufficient_scope"),
    });
  }

  const stub = deviceStub(c.env, deviceId);
  const active = await stub.isGrantActive(claims.sub);
  if (!active) {
    return c.json({ error: "invalid_token" }, 401, {
      "WWW-Authenticate": bearerChallenge(origin, deviceId, profile, "invalid_token"),
    });
  }

  const forwardHeaders = new Headers(c.req.raw.headers);
  forwardHeaders.set("X-Yadori-Client-Id", claims.client_id);
  forwardHeaders.set("X-Yadori-Grant-Id", claims.sub);
  forwardHeaders.set("X-Yadori-Grant-Jws", claims.jws);
  const internalReq = new Request(
    `https://internal/internal/mcp/${encodeURIComponent(deviceId)}/${encodeURIComponent(profile)}`,
    {
      method: c.req.method,
      headers: forwardHeaders,
      body: c.req.method === "POST" ? c.req.raw.body : undefined,
      signal: c.req.raw.signal,
    },
  );
  return stub.fetch(internalReq);
});

app.notFound((c) => c.json({ error: "not_found" }, 404));

export { DeviceHub, app };
export default app;
