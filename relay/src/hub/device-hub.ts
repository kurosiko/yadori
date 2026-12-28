import { DurableObject } from "cloudflare:workers";
import type { JWK } from "jose";

import type { ApnsConfig, ApnsEnvironment } from "../apns";
import { sendWakeToDevice, type FcmConfig } from "../fcm";
import {
  JSONRPC_INVALID_PARAMS,
  JSONRPC_INVALID_REQUEST,
  JSONRPC_METHOD_NOT_FOUND,
  deviceOfflineToolResult,
  formatSseEvent,
  jsonRpcError,
  jsonRpcResult,
  negotiateMcpVersion,
} from "../mcp/protocol";
import {
  generateRelaySigningKeyPair,
  isValidEcPublicJwk,
  newUlid,
  randomMatchCode,
  randomToken,
  sha256Hex,
  signAccessToken,
  verifyDeviceJwt,
  verifyGrantJws,
  verifyPkceS256,
} from "../proto/crypto";
import {
  PING_FRAME_TEXT,
  PONG_FRAME_TEXT,
  encodeFrame,
  parseFrame,
  type Frame,
} from "../proto/frames";
import type { EcPublicJwk } from "../proto/generated";

export const DEFAULT_WAKE_TIMEOUT_MS = 15_000;
export const DEFAULT_CALL_TIMEOUT_MS = 90_000;
export const CONSENT_TTL_SECS = 300;
export const AUTH_CODE_TTL_SECS = 300;
export const ACCESS_TOKEN_TTL_SECS = 3600;
export const REFRESH_TOKEN_TTL_SECS = 30 * 86_400;
export const CONSENT_RATE_LIMIT_MAX = 10;
export const CONSENT_RATE_LIMIT_WINDOW_SECS = 3600;
export const DEFAULT_REGISTER_RATE_LIMIT_MAX = 10;
export const DEFAULT_REGISTER_RATE_LIMIT_WINDOW_SECS = 60;
export const DEFAULT_CALL_RATE_LIMIT_MAX = 60;
export const DEFAULT_CALL_RATE_LIMIT_WINDOW_SECS = 60;

export interface ConsentWaitResult {
  httpStatus: 200 | 404;
  body: {
    status?: "pending" | "approved" | "denied" | "expired";
    redirect_to?: string;
    error?: string;
  };
}

export interface TokenPayload {
  access_token: string;
  token_type: "Bearer";
  expires_in: number;
  refresh_token: string;
  scope: string;
}

export type TokenExchangeResult =
  | { ok: true; body: TokenPayload }
  | { ok: false; status: 400; error: string };

export interface RelayEnv extends FcmConfig, ApnsConfig {
  DEVICE_HUB: DurableObjectNamespace<DeviceHub>;
  RELAY_SIGNING_KEY_JWK?: string;
  RELAY_ORIGIN?: string;
  WAKE_TIMEOUT_MS?: string;
  CALL_TIMEOUT_MS?: string;
  REGISTER_RATE_LIMIT_MAX?: string;
  CALL_RATE_LIMIT_MAX?: string;
  CONSENT_RATE_LIMIT_MAX?: string;
  UNSAFE_DISABLE_RELAY_GRANT_CHECK?: string;
  ALLOW_CUSTOM_HTTPS_REDIRECTS?: string;
}

interface PendingRequest {
  onEvent: (evtBody: unknown) => void;
  onResult: (resBody: unknown) => void;
  timer: ReturnType<typeof setTimeout>;
}

interface SseSink {
  send: (data: string) => void;
  close: () => void;
}

interface LogFields {
  event: string;
  route?: string;
  status?: number;
  request_id?: string;
  device_hash?: string;
  duration_ms?: number;
  code?: string;
}

/**
 * Structured audit logger. Intentionally accepts only metadata fields so request
 * and response bodies, arguments, outputs, tokens, and secrets can never be logged.
 */
function logEvent(fields: LogFields): void {
  console.log(JSON.stringify({ ts: new Date().toISOString(), ...fields }));
}

function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (!raw) return fallback;
  const n = Number(raw);
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : fallback;
}

const ENCODER = new TextEncoder();

export class DeviceHub extends DurableObject<RelayEnv> {
  private readonly pending = new Map<string, PendingRequest>();
  private readonly sseStreams = new Map<string, Set<SseSink>>();
  private readonly consentWaiters = new Map<string, Set<() => void>>();
  private readonly wakeWaiters = new Set<(online: boolean) => void>();

  constructor(ctx: DurableObjectState, env: RelayEnv) {
    super(ctx, env);
    ctx.blockConcurrencyWhile(async () => {
      ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair(PING_FRAME_TEXT, PONG_FRAME_TEXT));
      this.initSchema();
    });
  }

  private initSchema(): void {
    const sql = this.ctx.storage.sql;
    sql.exec(`
      CREATE TABLE IF NOT EXISTS device (
        id TEXT PRIMARY KEY,
        public_key_json TEXT NOT NULL,
        fcm_token TEXT,
        app_version TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS catalogs (
        profile TEXT PRIMARY KEY,
        etag TEXT NOT NULL,
        tools_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS grants (
        grant_id TEXT PRIMARY KEY,
        client_id TEXT NOT NULL,
        profile TEXT NOT NULL,
        scopes_json TEXT NOT NULL,
        iat INTEGER NOT NULL,
        exp INTEGER NOT NULL,
        jws TEXT NOT NULL,
        revoked INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE IF NOT EXISTS refresh_tokens (
        token_hash TEXT PRIMARY KEY,
        family_id TEXT NOT NULL,
        grant_id TEXT NOT NULL,
        client_id TEXT NOT NULL,
        profile TEXT NOT NULL,
        scopes_json TEXT NOT NULL,
        exp INTEGER NOT NULL,
        used INTEGER NOT NULL DEFAULT 0,
        revoked INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE IF NOT EXISTS consents (
        cid TEXT PRIMARY KEY,
        client_id TEXT NOT NULL,
        client_name TEXT,
        redirect_uri TEXT NOT NULL,
        redirect_host TEXT NOT NULL,
        profile TEXT NOT NULL,
        scopes_json TEXT NOT NULL,
        code_challenge TEXT NOT NULL,
        state TEXT,
        resource TEXT NOT NULL,
        issuer TEXT NOT NULL,
        match_code TEXT NOT NULL,
        status TEXT NOT NULL,
        auth_code TEXT,
        grant_id TEXT,
        expires_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS auth_codes (
        code_hash TEXT PRIMARY KEY,
        grant_id TEXT NOT NULL,
        client_id TEXT NOT NULL,
        redirect_uri TEXT NOT NULL,
        profile TEXT NOT NULL,
        scopes_json TEXT NOT NULL,
        code_challenge TEXT NOT NULL,
        resource TEXT NOT NULL,
        jws TEXT NOT NULL,
        exp INTEGER NOT NULL,
        used INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE IF NOT EXISTS sessions (
        sid TEXT PRIMARY KEY,
        profile TEXT NOT NULL,
        proto TEXT NOT NULL,
        client_id TEXT NOT NULL,
        grant_id TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS used_jtis (
        jti TEXT PRIMARY KEY,
        exp INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS rate_limits (
        bucket TEXT PRIMARY KEY,
        count INTEGER NOT NULL,
        reset_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS dcr_clients (
        client_id TEXT PRIMARY KEY,
        client_name TEXT,
        redirect_uris_json TEXT NOT NULL,
        token_endpoint_auth_method TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS relay_keys (
        id TEXT PRIMARY KEY,
        private_jwk_json TEXT NOT NULL,
        public_jwk_json TEXT NOT NULL
      );
    `);
    const deviceCols = new Set(
      sql
        .exec<{ name: string }>("PRAGMA table_info(device)")
        .toArray()
        .map((r) => r.name),
    );
    if (!deviceCols.has("apns_token")) {
      sql.exec("ALTER TABLE device ADD COLUMN apns_token TEXT");
    }
    if (!deviceCols.has("apns_environment")) {
      sql.exec("ALTER TABLE device ADD COLUMN apns_environment TEXT");
    }
  }

  private nowSecs(): number {
    return Math.floor(Date.now() / 1000);
  }

  private checkAndIncrementRateLimit(bucket: string, max: number, windowSecs: number): boolean {
    const now = this.nowSecs();
    const row = this.ctx.storage.sql
      .exec<{ count: number; reset_at: number }>(
        "SELECT count, reset_at FROM rate_limits WHERE bucket = ?1",
        bucket,
      )
      .toArray()[0];
    if (!row || row.reset_at <= now) {
      this.ctx.storage.sql.exec(
        "INSERT INTO rate_limits (bucket, count, reset_at) VALUES (?1, 1, ?2) ON CONFLICT(bucket) DO UPDATE SET count = 1, reset_at = excluded.reset_at",
        bucket,
        now + windowSecs,
      );
      return true;
    }
    if (row.count >= max) {
      return false;
    }
    this.ctx.storage.sql.exec(
      "UPDATE rate_limits SET count = count + 1 WHERE bucket = ?1",
      bucket,
    );
    return true;
  }

  // --- Global DO RPC methods ---

  async getRelaySigningKeys(): Promise<{ privateJwk: JWK; publicJwk: EcPublicJwk }> {
    if (this.env.RELAY_SIGNING_KEY_JWK) {
      const privateJwk = JSON.parse(this.env.RELAY_SIGNING_KEY_JWK) as JWK;
      const publicJwk: EcPublicJwk = {
        kty: "EC",
        crv: "P-256",
        x: String(privateJwk.x),
        y: String(privateJwk.y),
      };
      if (!isValidEcPublicJwk(publicJwk)) {
        throw new Error("RELAY_SIGNING_KEY_JWK is invalid");
      }
      return { privateJwk, publicJwk };
    }
    const existing = this.ctx.storage.sql
      .exec<{ private_jwk_json: string; public_jwk_json: string }>(
        "SELECT private_jwk_json, public_jwk_json FROM relay_keys WHERE id = 'primary'",
      )
      .toArray()[0];
    if (existing) {
      return {
        privateJwk: JSON.parse(existing.private_jwk_json) as JWK,
        publicJwk: JSON.parse(existing.public_jwk_json) as EcPublicJwk,
      };
    }
    const generated = await generateRelaySigningKeyPair();
    this.ctx.storage.sql.exec(
      "INSERT INTO relay_keys (id, private_jwk_json, public_jwk_json) VALUES ('primary', ?1, ?2)",
      JSON.stringify(generated.privateJwk),
      JSON.stringify(generated.publicJwk),
    );
    return generated;
  }

  async checkGlobalRateLimit(bucket: string, max: number, windowSecs: number): Promise<boolean> {
    return this.checkAndIncrementRateLimit(bucket, max, windowSecs);
  }

  async registerDcrClient(input: {
    client_id: string;
    client_name?: string;
    redirect_uris: string[];
    token_endpoint_auth_method: string;
  }): Promise<void> {
    this.ctx.storage.sql.exec(
      "INSERT INTO dcr_clients (client_id, client_name, redirect_uris_json, token_endpoint_auth_method, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
      input.client_id,
      input.client_name ?? null,
      JSON.stringify(input.redirect_uris),
      input.token_endpoint_auth_method,
      this.nowSecs(),
    );
  }

  async getDcrClient(clientId: string): Promise<{
    client_id: string;
    client_name: string | null;
    redirect_uris: string[];
    token_endpoint_auth_method: string;
  } | null> {
    const row = this.ctx.storage.sql
      .exec<{
        client_id: string;
        client_name: string | null;
        redirect_uris_json: string;
        token_endpoint_auth_method: string;
      }>("SELECT client_id, client_name, redirect_uris_json, token_endpoint_auth_method FROM dcr_clients WHERE client_id = ?1", clientId)
      .toArray()[0];
    if (!row) return null;
    return {
      client_id: row.client_id,
      client_name: row.client_name,
      redirect_uris: JSON.parse(row.redirect_uris_json) as string[],
      token_endpoint_auth_method: row.token_endpoint_auth_method,
    };
  }

  // --- Device registration & JWT verification ---

  async registerDevice(input: {
    deviceId: string;
    publicKey: EcPublicJwk;
    fcmToken: string | null;
    apnsToken?: string | null;
    apnsEnvironment?: ApnsEnvironment | null;
    appVersion: string;
  }): Promise<void> {
    const now = this.nowSecs();
    this.ctx.storage.sql.exec(
      "INSERT INTO device (id, public_key_json, fcm_token, apns_token, apns_environment, app_version, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
      input.deviceId,
      JSON.stringify(input.publicKey),
      input.fcmToken,
      input.apnsToken ?? null,
      input.apnsEnvironment ?? null,
      input.appVersion,
      now,
    );
    const deviceHash = (await sha256Hex(input.deviceId)).slice(0, 12);
    logEvent({ event: "device.registered", route: "POST /v1/devices", status: 201, device_hash: deviceHash });
  }

  private getDeviceRow(): {
    id: string;
    public_key_json: string;
    fcm_token: string | null;
    apns_token: string | null;
    apns_environment: ApnsEnvironment | null;
    app_version: string;
  } | null {
    return (
      this.ctx.storage.sql
        .exec<{
          id: string;
          public_key_json: string;
          fcm_token: string | null;
          apns_token: string | null;
          apns_environment: ApnsEnvironment | null;
          app_version: string;
        }>("SELECT id, public_key_json, fcm_token, apns_token, apns_environment, app_version FROM device LIMIT 1")
        .toArray()[0] ?? null
    );
  }

  private async verifyAndConsumeDeviceJwt(authHeader: string | null, expectedAud: string, deviceId: string): Promise<boolean> {
    if (!authHeader || !authHeader.startsWith("Bearer ")) {
      return false;
    }
    const token = authHeader.slice("Bearer ".length).trim();
    const device = this.getDeviceRow();
    if (!device || device.id !== deviceId) {
      return false;
    }
    const publicJwk = JSON.parse(device.public_key_json) as EcPublicJwk;
    const now = this.nowSecs();
    let claims;
    try {
      claims = await verifyDeviceJwt(token, publicJwk, expectedAud, deviceId, now);
    } catch {
      return false;
    }
    // Prune expired JTIs and enforce replay protection
    this.ctx.storage.sql.exec("DELETE FROM used_jtis WHERE exp <= ?1", now);
    const existing = this.ctx.storage.sql
      .exec<{ jti: string }>("SELECT jti FROM used_jtis WHERE jti = ?1", claims.jti)
      .toArray()[0];
    if (existing) {
      return false;
    }
    this.ctx.storage.sql.exec(
      "INSERT INTO used_jtis (jti, exp) VALUES (?1, ?2)",
      claims.jti,
      claims.exp,
    );
    return true;
  }

  async updatePushToken(input: {
    deviceId: string;
    authHeader: string | null;
    expectedAud: string;
    fcmToken?: string | null;
    apnsToken?: string | null;
    apnsEnvironment?: ApnsEnvironment | null;
  }): Promise<{ ok: boolean; status: number }> {
    const device = this.getDeviceRow();
    if (!device || device.id !== input.deviceId) {
      return { ok: false, status: 404 };
    }
    const authed = await this.verifyAndConsumeDeviceJwt(input.authHeader, input.expectedAud, input.deviceId);
    if (!authed) {
      return { ok: false, status: 401 };
    }
    const now = this.nowSecs();
    if (input.fcmToken !== undefined && input.fcmToken !== null) {
      this.ctx.storage.sql.exec(
        "UPDATE device SET fcm_token = ?1, updated_at = ?2 WHERE id = ?3",
        input.fcmToken,
        now,
        input.deviceId,
      );
    }
    if (input.apnsToken !== undefined && input.apnsToken !== null) {
      this.ctx.storage.sql.exec(
        "UPDATE device SET apns_token = ?1, apns_environment = ?2, updated_at = ?3 WHERE id = ?4",
        input.apnsToken,
        input.apnsEnvironment ?? "production",
        now,
        input.deviceId,
      );
    }
    const deviceHash = (await sha256Hex(input.deviceId)).slice(0, 12);
    logEvent({ event: "device.push_updated", route: "PUT /v1/devices/:id/push", status: 200, device_hash: deviceHash });
    return { ok: true, status: 200 };
  }

  async hasDevice(): Promise<boolean> {
    return this.getDeviceRow() !== null;
  }

  // --- OAuth consent & token operations ---

  async createConsent(input: {
    deviceId: string;
    clientId: string;
    clientName?: string;
    redirectUri: string;
    redirectHost: string;
    profile: string;
    scopes: string[];
    codeChallenge: string;
    state: string | null;
    resource: string;
    issuer: string;
  }): Promise<
    | { ok: true; cid: string; matchCode: string; expiresAt: number }
    | { ok: false; status: number; error: string }
  > {
    const device = this.getDeviceRow();
    if (!device || device.id !== input.deviceId) {
      return { ok: false, status: 404, error: "device_not_found" };
    }
    const consentMax = parsePositiveInt(this.env.CONSENT_RATE_LIMIT_MAX, CONSENT_RATE_LIMIT_MAX);
    if (!this.checkAndIncrementRateLimit("consent", consentMax, CONSENT_RATE_LIMIT_WINDOW_SECS)) {
      return { ok: false, status: 429, error: "rate_limited" };
    }
    const cid = `c_${newUlid()}`;
    const matchCode = randomMatchCode();
    const expiresAt = this.nowSecs() + CONSENT_TTL_SECS;
    this.ctx.storage.sql.exec(
      `INSERT INTO consents (cid, client_id, client_name, redirect_uri, redirect_host, profile, scopes_json, code_challenge, state, resource, issuer, match_code, status, auth_code, grant_id, expires_at)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'pending', NULL, NULL, ?13)`,
      cid,
      input.clientId,
      input.clientName ?? null,
      input.redirectUri,
      input.redirectHost,
      input.profile,
      JSON.stringify(input.scopes),
      input.codeChallenge,
      input.state,
      input.resource,
      input.issuer,
      matchCode,
      expiresAt,
    );

    const frame: Frame = {
      v: 1,
      t: "consent_req",
      cid,
      client: {
        id: input.clientId,
        ...(input.clientName ? { name: input.clientName } : {}),
        redirect_host: input.redirectHost,
      },
      profile: input.profile,
      scopes: input.scopes,
      match_code: matchCode,
      expires_at: expiresAt,
    };

    const ws = this.activeDeviceSocket();
    if (ws) {
      ws.send(encodeFrame(frame));
    } else {
      await sendWakeToDevice(this.env, {
        deviceId: device.id,
        fcmToken: device.fcm_token,
        apnsToken: device.apns_token,
        apnsEnvironment: device.apns_environment,
        requestId: cid,
        kind: "consent",
      });
    }
    const deviceHash = (await sha256Hex(device.id)).slice(0, 12);
    logEvent({ event: "oauth.consent_created", route: "GET /authorize", status: 200, request_id: cid, device_hash: deviceHash });
    return { ok: true, cid, matchCode, expiresAt };
  }

  private buildConsentRedirect(row: {
    status: string;
    redirect_uri: string;
    state: string | null;
    issuer: string;
    auth_code: string | null;
  }): { status: "approved" | "denied" | "expired"; redirect_to: string } {
    const url = new URL(row.redirect_uri);
    if (row.state !== null) {
      url.searchParams.set("state", row.state);
    }
    url.searchParams.set("iss", row.issuer);
    if (row.status === "approved" && row.auth_code) {
      url.searchParams.set("code", row.auth_code);
      return { status: "approved", redirect_to: url.toString() };
    }
    url.searchParams.set("error", row.status === "denied" ? "access_denied" : "temporarily_unavailable");
    return { status: row.status === "denied" ? "denied" : "expired", redirect_to: url.toString() };
  }

  async waitForConsent(cid: string, timeoutMs = 20_000): Promise<ConsentWaitResult> {
    const load = () =>
      this.ctx.storage.sql
        .exec<{
          status: string;
          redirect_uri: string;
          state: string | null;
          issuer: string;
          auth_code: string | null;
          expires_at: number;
        }>("SELECT status, redirect_uri, state, issuer, auth_code, expires_at FROM consents WHERE cid = ?1", cid)
        .toArray()[0];

    const initial = load();
    if (!initial) {
      return { httpStatus: 404, body: { error: "consent_not_found" } };
    }
    if (initial.status !== "pending") {
      return { httpStatus: 200, body: this.buildConsentRedirect(initial) };
    }
    if (initial.expires_at <= this.nowSecs()) {
      return { httpStatus: 200, body: this.buildConsentRedirect({ ...initial, status: "expired" }) };
    }

    const waitMs = Math.min(timeoutMs, Math.max(100, (initial.expires_at - this.nowSecs()) * 1000));
    await new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        const set = this.consentWaiters.get(cid);
        if (set) {
          set.delete(done);
          if (set.size === 0) this.consentWaiters.delete(cid);
        }
        resolve();
      };
      const timer = setTimeout(done, waitMs);
      let set = this.consentWaiters.get(cid);
      if (!set) {
        set = new Set();
        this.consentWaiters.set(cid, set);
      }
      set.add(done);
    });

    const updated = load();
    if (!updated) {
      return { httpStatus: 404, body: { error: "consent_not_found" } };
    }
    if (updated.status !== "pending") {
      return { httpStatus: 200, body: this.buildConsentRedirect(updated) };
    }
    if (updated.expires_at <= this.nowSecs()) {
      return { httpStatus: 200, body: this.buildConsentRedirect({ ...updated, status: "expired" }) };
    }
    return { httpStatus: 200, body: { status: "pending" } };
  }

  private notifyConsentWaiters(cid: string): void {
    const set = this.consentWaiters.get(cid);
    if (!set) return;
    for (const cb of Array.from(set)) {
      cb();
    }
  }

  async exchangeAuthCode(input: {
    deviceId: string;
    code: string;
    redirectUri: string;
    clientId: string;
    codeVerifier: string;
    resource?: string | null;
    issuer: string;
    signingPrivateJwk: JWK;
  }): Promise<TokenExchangeResult> {
    const now = this.nowSecs();
    const codeHash = await sha256Hex(input.code);
    const row = this.ctx.storage.sql
      .exec<{
        code_hash: string;
        grant_id: string;
        client_id: string;
        redirect_uri: string;
        profile: string;
        scopes_json: string;
        code_challenge: string;
        resource: string;
        jws: string;
        exp: number;
        used: number;
      }>(
        "SELECT code_hash, grant_id, client_id, redirect_uri, profile, scopes_json, code_challenge, resource, jws, exp, used FROM auth_codes WHERE code_hash = ?1",
        codeHash,
      )
      .toArray()[0];

    if (!row) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    if (row.used !== 0) {
      // Authorization code reuse invalidates its grant refresh family for safety.
      this.ctx.storage.sql.exec("UPDATE refresh_tokens SET revoked = 1 WHERE grant_id = ?1", row.grant_id);
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    // Mark code consumed immediately so concurrent replays cannot succeed.
    this.ctx.storage.sql.exec("UPDATE auth_codes SET used = 1 WHERE code_hash = ?1", codeHash);

    if (row.exp <= now) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    if (row.client_id !== input.clientId || row.redirect_uri !== input.redirectUri) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    if (input.resource && input.resource !== row.resource) {
      return { ok: false, status: 400, error: "invalid_target" };
    }
    const pkceOk = await verifyPkceS256(input.codeVerifier, row.code_challenge);
    if (!pkceOk) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    const grantRow = this.ctx.storage.sql
      .exec<{ revoked: number; exp: number }>("SELECT revoked, exp FROM grants WHERE grant_id = ?1", row.grant_id)
      .toArray()[0];
    if (!grantRow || grantRow.revoked !== 0 || grantRow.exp <= now) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }

    const scopes = JSON.parse(row.scopes_json) as string[];
    const accessToken = await signAccessToken(
      {
        sub: row.grant_id,
        aud: row.resource,
        iss: input.issuer,
        client_id: row.client_id,
        scope: scopes.join(" "),
        prof: row.profile,
        jws: row.jws,
      },
      input.signingPrivateJwk,
      ACCESS_TOKEN_TTL_SECS,
      now,
    );

    const familyId = `fam_${newUlid()}`;
    const refreshToken = `yr1.${input.deviceId}.${randomToken(32)}`;
    const refreshHash = await sha256Hex(refreshToken);
    this.ctx.storage.sql.exec(
      `INSERT INTO refresh_tokens (token_hash, family_id, grant_id, client_id, profile, scopes_json, exp, used, revoked)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0)`,
      refreshHash,
      familyId,
      row.grant_id,
      row.client_id,
      row.profile,
      row.scopes_json,
      Math.min(grantRow.exp, now + REFRESH_TOKEN_TTL_SECS),
    );

    const deviceHash = (await sha256Hex(input.deviceId)).slice(0, 12);
    logEvent({ event: "oauth.token_issued", route: "POST /token", status: 200, device_hash: deviceHash });
    return {
      ok: true,
      body: {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: ACCESS_TOKEN_TTL_SECS,
        refresh_token: refreshToken,
        scope: scopes.join(" "),
      },
    };
  }

  async rotateRefreshToken(input: {
    deviceId: string;
    refreshToken: string;
    clientId: string;
    resource?: string | null;
    issuer: string;
    signingPrivateJwk: JWK;
  }): Promise<TokenExchangeResult> {
    const now = this.nowSecs();
    const tokenHash = await sha256Hex(input.refreshToken);
    const row = this.ctx.storage.sql
      .exec<{
        token_hash: string;
        family_id: string;
        grant_id: string;
        client_id: string;
        profile: string;
        scopes_json: string;
        exp: number;
        used: number;
        revoked: number;
      }>(
        "SELECT token_hash, family_id, grant_id, client_id, profile, scopes_json, exp, used, revoked FROM refresh_tokens WHERE token_hash = ?1",
        tokenHash,
      )
      .toArray()[0];

    if (!row) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    if (row.used !== 0) {
      // Refresh token reuse detected: revoke the entire family!
      this.ctx.storage.sql.exec("UPDATE refresh_tokens SET revoked = 1 WHERE family_id = ?1", row.family_id);
      const deviceHash = (await sha256Hex(input.deviceId)).slice(0, 12);
      logEvent({ event: "oauth.refresh_reuse_revoked", route: "POST /token", status: 400, device_hash: deviceHash });
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    if (row.revoked !== 0 || row.exp <= now || row.client_id !== input.clientId) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }
    const expectedResource = `${input.issuer}/d/${encodeURIComponent(input.deviceId)}/p/${encodeURIComponent(row.profile)}/mcp`;
    if (input.resource && input.resource !== expectedResource) {
      return { ok: false, status: 400, error: "invalid_target" };
    }
    const grantRow = this.ctx.storage.sql
      .exec<{ jws: string; revoked: number; exp: number }>(
        "SELECT jws, revoked, exp FROM grants WHERE grant_id = ?1",
        row.grant_id,
      )
      .toArray()[0];
    if (!grantRow || grantRow.revoked !== 0 || grantRow.exp <= now) {
      return { ok: false, status: 400, error: "invalid_grant" };
    }

    this.ctx.storage.sql.exec("UPDATE refresh_tokens SET used = 1 WHERE token_hash = ?1", tokenHash);
    const nextRefresh = `yr1.${input.deviceId}.${randomToken(32)}`;
    const nextHash = await sha256Hex(nextRefresh);
    this.ctx.storage.sql.exec(
      `INSERT INTO refresh_tokens (token_hash, family_id, grant_id, client_id, profile, scopes_json, exp, used, revoked)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0)`,
      nextHash,
      row.family_id,
      row.grant_id,
      row.client_id,
      row.profile,
      row.scopes_json,
      Math.min(grantRow.exp, now + REFRESH_TOKEN_TTL_SECS),
    );
    const scopes = JSON.parse(row.scopes_json) as string[];
    const accessToken = await signAccessToken(
      {
        sub: row.grant_id,
        aud: expectedResource,
        iss: input.issuer,
        client_id: row.client_id,
        scope: scopes.join(" "),
        prof: row.profile,
        jws: grantRow.jws,
      },
      input.signingPrivateJwk,
      ACCESS_TOKEN_TTL_SECS,
      now,
    );
    return {
      ok: true,
      body: {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: ACCESS_TOKEN_TTL_SECS,
        refresh_token: nextRefresh,
        scope: scopes.join(" "),
      },
    };
  }

  async isGrantActive(grantId: string): Promise<boolean> {
    if (this.env.UNSAFE_DISABLE_RELAY_GRANT_CHECK === "true") {
      return true;
    }
    const row = this.ctx.storage.sql
      .exec<{ revoked: number; exp: number }>("SELECT revoked, exp FROM grants WHERE grant_id = ?1", grantId)
      .toArray()[0];
    return Boolean(row && row.revoked === 0 && row.exp > this.nowSecs());
  }

  // --- WebSocket Tunnel ---

  private activeDeviceSocket(): WebSocket | null {
    const sockets = this.ctx.getWebSockets("device");
    return sockets.length > 0 ? sockets[sockets.length - 1]! : null;
  }

  private notifyWakeWaiters(online: boolean): void {
    for (const cb of Array.from(this.wakeWaiters)) {
      cb(online);
    }
    this.wakeWaiters.clear();
  }

  private failAllPendingOffline(): void {
    for (const [rid, pending] of Array.from(this.pending.entries())) {
      clearTimeout(pending.timer);
      this.pending.delete(rid);
      pending.onResult(deviceOfflineToolResult(rid));
    }
  }

  private resendPendingConsents(ws: WebSocket): void {
    const now = this.nowSecs();
    const rows = this.ctx.storage.sql
      .exec<{
        cid: string;
        client_id: string;
        client_name: string | null;
        redirect_host: string;
        profile: string;
        scopes_json: string;
        match_code: string;
        expires_at: number;
      }>(
        "SELECT cid, client_id, client_name, redirect_host, profile, scopes_json, match_code, expires_at FROM consents WHERE status = 'pending' AND expires_at > ?1",
        now,
      )
      .toArray();
    for (const row of rows) {
      const frame: Frame = {
        v: 1,
        t: "consent_req",
        cid: row.cid,
        client: {
          id: row.client_id,
          ...(row.client_name ? { name: row.client_name } : {}),
          redirect_host: row.redirect_host,
        },
        profile: row.profile,
        scopes: JSON.parse(row.scopes_json) as string[],
        match_code: row.match_code,
        expires_at: row.expires_at,
      };
      ws.send(encodeFrame(frame));
    }
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const match = /^\/v1\/devices\/([^/]+)\/tunnel$/.exec(url.pathname);
    if (match) {
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
        return new Response("Expected WebSocket upgrade", { status: 426 });
      }
      const deviceId = decodeURIComponent(match[1]!);
      const device = this.getDeviceRow();
      if (!device || device.id !== deviceId) {
        return new Response("Device not found", { status: 404 });
      }
      const expectedAud = this.env.RELAY_ORIGIN ?? url.origin;
      const authed = await this.verifyAndConsumeDeviceJwt(
        request.headers.get("Authorization"),
        expectedAud,
        deviceId,
      );
      if (!authed) {
        return new Response("Unauthorized", { status: 401 });
      }

      // Close any existing socket so only one active tunnel remains per device.
      for (const old of this.ctx.getWebSockets("device")) {
        try {
          old.close(1000, "replaced");
        } catch {
          // ignore close error on stale socket
        }
      }

      const [client, server] = Object.values(new WebSocketPair());
      this.ctx.acceptWebSocket(server, ["device"]);
      this.notifyWakeWaiters(true);
      this.resendPendingConsents(server);
      const deviceHash = (await sha256Hex(deviceId)).slice(0, 12);
      logEvent({ event: "tunnel.connected", route: "GET /v1/devices/:id/tunnel", status: 101, device_hash: deviceHash });
      return new Response(null, { status: 101, webSocket: client });
    }

    // Internal MCP HTTP handler forwarded by Worker Hono app.
    const mcpMatch = /^\/internal\/mcp\/([^/]+)\/([^/]+)$/.exec(url.pathname);
    if (mcpMatch) {
      const deviceId = decodeURIComponent(mcpMatch[1]!);
      const profile = decodeURIComponent(mcpMatch[2]!);
      return this.handleMcpRequest(request, deviceId, profile);
    }

    return new Response("Not Found", { status: 404 });
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    if (typeof message !== "string") {
      ws.close(1003, "text frames only");
      return;
    }
    let frame: Frame;
    try {
      frame = parseFrame(message);
    } catch {
      ws.close(1008, "invalid frame");
      return;
    }

    switch (frame.t) {
      case "ping": {
        ws.send(encodeFrame({ v: 1, t: "pong", ...(frame.ts !== undefined ? { ts: frame.ts } : {}) }));
        break;
      }
      case "pong":
        break;
      case "bye": {
        try {
          ws.close(1000, "bye");
        } catch {
          // ignore
        }
        this.failAllPendingOffline();
        break;
      }
      case "catalog": {
        this.ctx.storage.sql.exec(
          `INSERT INTO catalogs (profile, etag, tools_json, updated_at) VALUES (?1, ?2, ?3, ?4)
           ON CONFLICT(profile) DO UPDATE SET etag = excluded.etag, tools_json = excluded.tools_json, updated_at = excluded.updated_at`,
          frame.profile,
          frame.etag,
          JSON.stringify(frame.tools),
          this.nowSecs(),
        );
        logEvent({ event: "catalog.updated", status: 200 });
        break;
      }
      case "notify": {
        const sinks = this.sseStreams.get(frame.profile);
        if (sinks) {
          const payload = formatSseEvent(frame.body);
          for (const sink of Array.from(sinks)) {
            try {
              sink.send(payload);
            } catch {
              sinks.delete(sink);
            }
          }
        }
        break;
      }
      case "evt": {
        const p = this.pending.get(frame.id);
        if (p) {
          p.onEvent(frame.body);
        }
        break;
      }
      case "res": {
        const p = this.pending.get(frame.id);
        if (p) {
          clearTimeout(p.timer);
          this.pending.delete(frame.id);
          p.onResult(frame.body);
        }
        break;
      }
      case "consent_res": {
        await this.handleConsentRes(frame);
        break;
      }
      case "revoke": {
        this.ctx.storage.sql.exec("UPDATE grants SET revoked = 1 WHERE grant_id = ?1", frame.grant_id);
        this.ctx.storage.sql.exec("UPDATE refresh_tokens SET revoked = 1 WHERE grant_id = ?1", frame.grant_id);
        logEvent({ event: "grant.revoked", status: 200, request_id: frame.grant_id });
        break;
      }
      case "req":
      case "cancel":
      case "consent_req":
        // Relay-to-device frames are ignored if received from device.
        break;
    }
  }

  async webSocketClose(ws: WebSocket): Promise<void> {
    try {
      ws.close();
    } catch {
      // ignore
    }
    if (!this.activeDeviceSocket()) {
      this.failAllPendingOffline();
    }
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    try {
      ws.close(1011, "socket error");
    } catch {
      // ignore
    }
    if (!this.activeDeviceSocket()) {
      this.failAllPendingOffline();
    }
  }

  private async handleConsentRes(frame: Extract<Frame, { t: "consent_res" }>): Promise<void> {
    const row = this.ctx.storage.sql
      .exec<{
        cid: string;
        client_id: string;
        redirect_uri: string;
        profile: string;
        scopes_json: string;
        code_challenge: string;
        resource: string;
        status: string;
        expires_at: number;
      }>(
        "SELECT cid, client_id, redirect_uri, profile, scopes_json, code_challenge, resource, status, expires_at FROM consents WHERE cid = ?1",
        frame.cid,
      )
      .toArray()[0];
    if (!row || row.status !== "pending") return;

    const now = this.nowSecs();
    if (row.expires_at <= now) {
      this.ctx.storage.sql.exec("UPDATE consents SET status = 'expired' WHERE cid = ?1", row.cid);
      this.notifyConsentWaiters(row.cid);
      return;
    }

    if (!frame.approved || !frame.grant) {
      this.ctx.storage.sql.exec("UPDATE consents SET status = 'denied' WHERE cid = ?1", row.cid);
      this.notifyConsentWaiters(row.cid);
      return;
    }

    const device = this.getDeviceRow();
    if (!device) return;
    const publicJwk = JSON.parse(device.public_key_json) as EcPublicJwk;
    let claims;
    try {
      claims = await verifyGrantJws(frame.grant, publicJwk, device.id, now);
    } catch {
      this.ctx.storage.sql.exec("UPDATE consents SET status = 'denied' WHERE cid = ?1", row.cid);
      this.notifyConsentWaiters(row.cid);
      return;
    }
    if (claims.cid !== row.client_id || claims.prof !== row.profile) {
      this.ctx.storage.sql.exec("UPDATE consents SET status = 'denied' WHERE cid = ?1", row.cid);
      this.notifyConsentWaiters(row.cid);
      return;
    }

    const authCode = `yc1.${device.id}.${randomToken(32)}`;
    const codeHash = await sha256Hex(authCode);
    this.ctx.storage.sql.exec(
      `INSERT INTO grants (grant_id, client_id, profile, scopes_json, iat, exp, jws, revoked)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
       ON CONFLICT(grant_id) DO UPDATE SET jws = excluded.jws, exp = excluded.exp, revoked = 0`,
      claims.gid,
      claims.cid,
      claims.prof,
      JSON.stringify(claims.scp),
      claims.iat,
      claims.exp,
      frame.grant,
    );
    this.ctx.storage.sql.exec(
      `INSERT INTO auth_codes (code_hash, grant_id, client_id, redirect_uri, profile, scopes_json, code_challenge, resource, jws, exp, used)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)`,
      codeHash,
      claims.gid,
      row.client_id,
      row.redirect_uri,
      row.profile,
      JSON.stringify(claims.scp),
      row.code_challenge,
      row.resource,
      frame.grant,
      now + AUTH_CODE_TTL_SECS,
    );
    this.ctx.storage.sql.exec(
      "UPDATE consents SET status = 'approved', auth_code = ?1, grant_id = ?2 WHERE cid = ?3",
      authCode,
      claims.gid,
      row.cid,
    );
    this.notifyConsentWaiters(row.cid);
  }

  // --- MCP Session Layer ---

  private async handleMcpRequest(request: Request, deviceId: string, profile: string): Promise<Response> {
    const startMs = Date.now();
    const clientId = request.headers.get("X-Yadori-Client-Id") ?? "";
    const grantId = request.headers.get("X-Yadori-Grant-Id") ?? "";
    const grantJws = request.headers.get("X-Yadori-Grant-Jws") ?? "";
    const clientName = request.headers.get("X-Yadori-Client-Name") ?? undefined;
    const deviceHash = (await sha256Hex(deviceId)).slice(0, 12);

    if (request.method === "DELETE") {
      const sid = request.headers.get("Mcp-Session-Id");
      if (!sid) {
        return new Response(null, { status: 400 });
      }
      this.ctx.storage.sql.exec("DELETE FROM sessions WHERE sid = ?1 AND profile = ?2 AND grant_id = ?3", sid, profile, grantId);
      logEvent({ event: "mcp.session_deleted", route: "DELETE /mcp", status: 204, device_hash: deviceHash });
      return new Response(null, { status: 204 });
    }

    if (request.method === "GET") {
      const sid = request.headers.get("Mcp-Session-Id");
      if (!sid || !this.getSession(sid, profile, grantId)) {
        return new Response(JSON.stringify({ error: "invalid_session" }), {
          status: 404,
          headers: { "Content-Type": "application/json" },
        });
      }
      let sink: SseSink | null = null;
      const stream = new ReadableStream<Uint8Array>({
        start: (controller) => {
          sink = {
            send: (data: string) => controller.enqueue(ENCODER.encode(data)),
            close: () => {
              try {
                controller.close();
              } catch {
                // ignore
              }
            },
          };
          let set = this.sseStreams.get(profile);
          if (!set) {
            set = new Set();
            this.sseStreams.set(profile, set);
          }
          set.add(sink);
        },
        cancel: () => {
          if (sink) {
            this.sseStreams.get(profile)?.delete(sink);
          }
        },
      });
      return new Response(stream, {
        status: 200,
        headers: {
          "Content-Type": "text/event-stream",
          "Cache-Control": "no-cache",
          Connection: "keep-alive",
        },
      });
    }

    if (request.method !== "POST") {
      return new Response(null, { status: 405 });
    }

    let msg: Record<string, unknown>;
    try {
      const raw: unknown = await request.json();
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
        return Response.json(jsonRpcError(null, JSONRPC_INVALID_REQUEST, "invalid JSON-RPC object"), { status: 400 });
      }
      msg = raw as Record<string, unknown>;
    } catch {
      return Response.json(jsonRpcError(null, JSONRPC_INVALID_REQUEST, "invalid JSON"), { status: 400 });
    }

    const method = typeof msg.method === "string" ? msg.method : null;
    const rpcId = msg.id;
    const params = (msg.params && typeof msg.params === "object" ? msg.params : {}) as Record<string, unknown>;

    if (!method) {
      return Response.json(jsonRpcError(rpcId ?? null, JSONRPC_INVALID_REQUEST, "missing method"), { status: 400 });
    }

    if (method === "initialize") {
      const proto = negotiateMcpVersion(params.protocolVersion);
      const sid = `sess_${newUlid()}`;
      this.ctx.storage.sql.exec(
        "INSERT INTO sessions (sid, profile, proto, client_id, grant_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        sid,
        profile,
        proto,
        clientId,
        grantId,
        this.nowSecs(),
      );
      const body = jsonRpcResult(rpcId, {
        protocolVersion: proto,
        capabilities: { tools: { listChanged: true } },
        serverInfo: { name: "yadori-relay", version: "0.1.0" },
      });
      logEvent({ event: "mcp.initialize", route: "POST /mcp", status: 200, device_hash: deviceHash, duration_ms: Date.now() - startMs });
      return new Response(JSON.stringify(body), {
        status: 200,
        headers: {
          "Content-Type": "application/json",
          "Mcp-Session-Id": sid,
          "MCP-Protocol-Version": proto,
        },
      });
    }

    const sid = request.headers.get("Mcp-Session-Id");
    const session = sid ? this.getSession(sid, profile, grantId) : null;
    if (!session) {
      return Response.json(jsonRpcError(rpcId ?? null, JSONRPC_INVALID_REQUEST, "missing or invalid Mcp-Session-Id"), {
        status: 404,
      });
    }

    if (method === "notifications/initialized") {
      return new Response(null, { status: 202 });
    }

    if (method === "notifications/cancelled") {
      const targetId = params.requestId;
      if (targetId !== undefined && targetId !== null) {
        const ws = this.activeDeviceSocket();
        if (ws) {
          ws.send(encodeFrame({ v: 1, t: "cancel", id: String(targetId), reason: "client_cancelled" }));
        }
      }
      return new Response(null, { status: 202 });
    }

    if (method === "ping") {
      return Response.json(jsonRpcResult(rpcId, {}));
    }

    if (method === "tools/list") {
      const cat = this.ctx.storage.sql
        .exec<{ tools_json: string }>("SELECT tools_json FROM catalogs WHERE profile = ?1", profile)
        .toArray()[0];
      const tools = cat ? (JSON.parse(cat.tools_json) as unknown[]) : [];
      logEvent({ event: "mcp.tools_list", route: "POST /mcp", status: 200, device_hash: deviceHash, duration_ms: Date.now() - startMs });
      return Response.json(jsonRpcResult(rpcId, { tools }), {
        headers: { "MCP-Protocol-Version": session.proto },
      });
    }

    if (method === "tools/call") {
      const callMax = parsePositiveInt(this.env.CALL_RATE_LIMIT_MAX, DEFAULT_CALL_RATE_LIMIT_MAX);
      if (!this.checkAndIncrementRateLimit(`call:${clientId}`, callMax, DEFAULT_CALL_RATE_LIMIT_WINDOW_SECS)) {
        return Response.json(jsonRpcError(rpcId, JSONRPC_INVALID_PARAMS, "rate limit exceeded"), { status: 429 });
      }
      return this.forwardToolCall({
        request,
        deviceId,
        deviceHash,
        profile,
        sid: session.sid,
        proto: session.proto,
        clientId,
        clientName,
        grantJws,
        rpcId,
        msg,
        startMs,
      });
    }

    return Response.json(jsonRpcError(rpcId ?? null, JSONRPC_METHOD_NOT_FOUND, `method not found: ${method}`));
  }

  private getSession(sid: string, profile: string, grantId: string): { sid: string; proto: string } | null {
    return (
      this.ctx.storage.sql
        .exec<{ sid: string; proto: string }>(
          "SELECT sid, proto FROM sessions WHERE sid = ?1 AND profile = ?2 AND grant_id = ?3",
          sid,
          profile,
          grantId,
        )
        .toArray()[0] ?? null
    );
  }

  private async waitForDeviceSocket(timeoutMs: number): Promise<WebSocket | null> {
    const existing = this.activeDeviceSocket();
    if (existing) return existing;
    return new Promise<WebSocket | null>((resolve) => {
      let settled = false;
      const done = (online: boolean) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        this.wakeWaiters.delete(done);
        resolve(online ? this.activeDeviceSocket() : null);
      };
      const timer = setTimeout(() => done(false), timeoutMs);
      this.wakeWaiters.add(done);
    });
  }

  private async forwardToolCall(args: {
    request: Request;
    deviceId: string;
    deviceHash: string;
    profile: string;
    sid: string;
    proto: string;
    clientId: string;
    clientName?: string;
    grantJws: string;
    rpcId: unknown;
    msg: Record<string, unknown>;
    startMs: number;
  }): Promise<Response> {
    const requestId = newUlid();
    const wakeTimeoutMs = parsePositiveInt(this.env.WAKE_TIMEOUT_MS, DEFAULT_WAKE_TIMEOUT_MS);
    const callTimeoutMs = parsePositiveInt(this.env.CALL_TIMEOUT_MS, DEFAULT_CALL_TIMEOUT_MS);
    const headers = {
      "X-Yadori-Request-Id": requestId,
      "MCP-Protocol-Version": args.proto,
    };

    let ws = this.activeDeviceSocket();
    if (!ws) {
      const device = this.getDeviceRow();
      if (device) {
        await sendWakeToDevice(this.env, {
          deviceId: device.id,
          fcmToken: device.fcm_token,
          apnsToken: device.apns_token,
          apnsEnvironment: device.apns_environment,
          requestId,
          kind: "wake",
        });
      }
      ws = await this.waitForDeviceSocket(wakeTimeoutMs);
    }

    if (!ws) {
      logEvent({
        event: "mcp.tools_call_offline",
        route: "POST /mcp",
        status: 200,
        request_id: requestId,
        device_hash: args.deviceHash,
        duration_ms: Date.now() - args.startMs,
        code: "device_offline",
      });
      return Response.json(deviceOfflineToolResult(args.rpcId), { headers });
    }

    const reqFrame: Frame = {
      v: 1,
      t: "req",
      id: requestId,
      sid: args.sid,
      proto: args.proto,
      profile: args.profile,
      client: {
        id: args.clientId,
        ...(args.clientName ? { name: args.clientName } : {}),
      },
      grant: args.grantJws,
      body: args.msg,
    };

    const accept = args.request.headers.get("Accept") ?? "";
    const wantsSse = accept.includes("text/event-stream");

    const cancelInFlight = () => {
      const pending = this.pending.get(requestId);
      if (!pending) return;
      clearTimeout(pending.timer);
      this.pending.delete(requestId);
      const active = this.activeDeviceSocket();
      if (active) {
        try {
          active.send(encodeFrame({ v: 1, t: "cancel", id: requestId, reason: "client_disconnected" }));
        } catch {
          // ignore
        }
      }
      logEvent({
        event: "mcp.tools_call_cancelled",
        route: "POST /mcp",
        status: 499,
        request_id: requestId,
        device_hash: args.deviceHash,
        duration_ms: Date.now() - args.startMs,
      });
    };

    if (wantsSse) {
      const stream = new ReadableStream<Uint8Array>({
        start: (controller) => {
          const timer = setTimeout(() => {
            this.pending.delete(requestId);
            logEvent({
              event: "mcp.tools_call_timeout",
              route: "POST /mcp",
              status: 200,
              request_id: requestId,
              device_hash: args.deviceHash,
              duration_ms: Date.now() - args.startMs,
              code: "device_offline",
            });
            try {
              controller.enqueue(ENCODER.encode(formatSseEvent(deviceOfflineToolResult(args.rpcId))));
              controller.close();
            } catch {
              // client already closed
            }
          }, callTimeoutMs);

          this.pending.set(requestId, {
            timer,
            onEvent: (evtBody) => {
              try {
                controller.enqueue(ENCODER.encode(formatSseEvent(evtBody)));
              } catch {
                cancelInFlight();
              }
            },
            onResult: (resBody) => {
              logEvent({
                event: "mcp.tools_call_done",
                route: "POST /mcp",
                status: 200,
                request_id: requestId,
                device_hash: args.deviceHash,
                duration_ms: Date.now() - args.startMs,
              });
              try {
                // Ensure JSON-RPC id matches the caller's request id.
                const payload =
                  resBody && typeof resBody === "object"
                    ? { ...(resBody as Record<string, unknown>), id: args.rpcId }
                    : resBody;
                controller.enqueue(ENCODER.encode(formatSseEvent(payload)));
                controller.close();
              } catch {
                // client already closed
              }
            },
          });

          try {
            ws!.send(encodeFrame(reqFrame));
          } catch {
            clearTimeout(timer);
            this.pending.delete(requestId);
            controller.enqueue(ENCODER.encode(formatSseEvent(deviceOfflineToolResult(args.rpcId))));
            controller.close();
          }
        },
        cancel: () => {
          cancelInFlight();
        },
      });

      return new Response(stream, {
        status: 200,
        headers: {
          ...headers,
          "Content-Type": "text/event-stream",
          "Cache-Control": "no-cache",
          Connection: "keep-alive",
        },
      });
    }

    const resultBody = await new Promise<unknown>((resolve) => {
      const timer = setTimeout(() => {
        this.pending.delete(requestId);
        resolve(deviceOfflineToolResult(args.rpcId));
      }, callTimeoutMs);

      const onAbort = () => {
        cancelInFlight();
        resolve(deviceOfflineToolResult(args.rpcId));
      };
      args.request.signal.addEventListener("abort", onAbort, { once: true });

      this.pending.set(requestId, {
        timer,
        onEvent: () => {
          // Non-SSE responses cannot stream intermediate notifications.
        },
        onResult: (resBody) => {
          args.request.signal.removeEventListener("abort", onAbort);
          const payload =
            resBody && typeof resBody === "object"
              ? { ...(resBody as Record<string, unknown>), id: args.rpcId }
              : resBody;
          resolve(payload);
        },
      });

      try {
        ws!.send(encodeFrame(reqFrame));
      } catch {
        clearTimeout(timer);
        this.pending.delete(requestId);
        args.request.signal.removeEventListener("abort", onAbort);
        resolve(deviceOfflineToolResult(args.rpcId));
      }
    });

    logEvent({
      event: "mcp.tools_call_done",
      route: "POST /mcp",
      status: 200,
      request_id: requestId,
      device_hash: args.deviceHash,
      duration_ms: Date.now() - args.startMs,
    });
    return Response.json(resultBody, { headers });
  }

  /**
   * Test-only DO RPC helper (never exposed on any HTTP route) that dumps all stringified
   * SQLite values across all tables so Vitest can exhaustively prove zero payload retention.
   */
  async debugDumpAllStorageStringsForTest(): Promise<string[]> {
    const tables = this.ctx.storage.sql
      .exec<{ name: string }>("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_cf_%'")
      .toArray();
    const out: string[] = [];
    for (const { name } of tables) {
      const safeName = name.replaceAll('"', '""');
      const rows = this.ctx.storage.sql.exec(`SELECT * FROM "${safeName}"`).toArray();
      for (const row of rows) {
        out.push(JSON.stringify(row));
      }
    }
    return out;
  }
}
