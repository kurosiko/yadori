import { createLocalJWKSet, decodeJwt, jwtVerify, type JSONWebKeySet } from "jose";

import { isAllowedRedirectUri, isLoopbackHost } from "./providers";

export const CIMD_MAX_BYTES = 64 * 1024;
export const CIMD_TIMEOUT_MS = 5_000;
export const CIMD_CACHE_TTL_MS = 5 * 60_000;
export const CLIENT_ASSERTION_TYPE_JWT_BEARER = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
const ALLOWED_CLIENT_ASSERTION_ALGS = ["RS256", "ES256", "PS256", "EdDSA"] as const;

export interface CimdDocument {
  client_id: string;
  client_name?: string;
  redirect_uris: string[];
  token_endpoint_auth_method?: string;
  token_endpoint_auth_methods_supported?: string[];
  token_endpoint_auth_signing_alg?: string;
  jwks_uri?: string;
}

interface CacheEntry<T> {
  value: T;
  expiresAt: number;
}

const cache = new Map<string, CacheEntry<CimdDocument>>();
const jwksCache = new Map<string, CacheEntry<JSONWebKeySet>>();
let fetchImpl: typeof fetch = (input, init) => fetch(input, init);

export function setCimdFetchForTest(fn: typeof fetch | null): void {
  fetchImpl = fn ?? ((input, init) => fetch(input, init));
}

export function clearCimdCacheForTest(): void {
  cache.clear();
  jwksCache.clear();
}

export function isCimdClientId(clientId: string): boolean {
  try {
    const url = new URL(clientId);
    return url.protocol === "https:" && url.pathname.length > 1;
  } catch {
    return false;
  }
}

function isPrivateOrLiteralHost(hostname: string): boolean {
  const host = hostname.toLowerCase();
  if (isLoopbackHost(host)) return true;
  if (host.endsWith(".local") || host.endsWith(".internal") || host.endsWith(".localhost")) {
    return true;
  }
  // IPv6 literal
  if (host.startsWith("[") || host.includes(":")) return true;
  // IPv4 literal
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return true;
  return false;
}

function validatePublicHttpsUrl(rawUrl: string, prefix: "cimd" | "jwks"): URL {
  let url: URL;
  try {
    url = new URL(rawUrl);
  } catch {
    throw new Error(`${prefix}_invalid_url`);
  }
  if (url.protocol !== "https:") {
    throw new Error(`${prefix}_https_required`);
  }
  if (url.username || url.password || url.hash) {
    throw new Error(`${prefix}_forbidden_url_component`);
  }
  if (url.pathname === "/" || url.pathname.length <= 1) {
    throw new Error(`${prefix}_root_path_forbidden`);
  }
  if (isPrivateOrLiteralHost(url.hostname)) {
    throw new Error(`${prefix}_private_host_forbidden`);
  }
  return url;
}

export function validateCimdUrl(clientId: string): URL {
  return validatePublicHttpsUrl(clientId, "cimd");
}

async function readBodyWithLimit(res: Response, maxBytes: number, prefix: "cimd" | "jwks"): Promise<string> {
  const contentLength = res.headers.get("content-length");
  if (contentLength && Number(contentLength) > maxBytes) {
    throw new Error(`${prefix}_document_too_large`);
  }
  if (!res.body) {
    return "";
  }
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value) {
        total += value.byteLength;
        if (total > maxBytes) {
          await reader.cancel();
          throw new Error(`${prefix}_document_too_large`);
        }
        chunks.push(value);
      }
    }
  } finally {
    reader.releaseLock();
  }
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return new TextDecoder().decode(merged);
}

async function fetchPublicHttpsJson(url: string, prefix: "cimd" | "jwks"): Promise<Record<string, unknown>> {
  validatePublicHttpsUrl(url, prefix);
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), CIMD_TIMEOUT_MS);
  try {
    // Cloudflare Workers' fetch rejects `redirect: "error"`; use "manual" and explicitly reject 3xx.
    const res = await fetchImpl(url, {
      method: "GET",
      redirect: "manual",
      headers: {
        Accept: "application/json",
        "User-Agent": "yadori-relay/0.1",
      },
      signal: controller.signal,
    });
    if (res.status >= 300 && res.status < 400) {
      throw new Error(`${prefix}_redirect_forbidden`);
    }
    if (!res.ok) {
      throw new Error(`${prefix}_fetch_failed_${res.status}`);
    }
    const text = await readBodyWithLimit(res, CIMD_MAX_BYTES, prefix);
    const parsed = JSON.parse(text) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error(`${prefix}_invalid_json`);
    }
    return parsed as Record<string, unknown>;
  } catch (err) {
    if (err instanceof Error && err.name === "AbortError") {
      throw new Error(`${prefix}_timeout`);
    }
    if (err instanceof Error && err.message.startsWith(`${prefix}_`)) {
      throw err;
    }
    throw new Error(`${prefix}_fetch_error`);
  } finally {
    clearTimeout(timer);
  }
}

export async function fetchCimdDocument(clientId: string, nowMs = Date.now()): Promise<CimdDocument> {
  validateCimdUrl(clientId);
  const cached = cache.get(clientId);
  if (cached && cached.expiresAt > nowMs) {
    return cached.value;
  }
  const parsed = await fetchPublicHttpsJson(clientId, "cimd");
  if (typeof parsed.client_id !== "string" || parsed.client_id !== clientId) {
    throw new Error("cimd_client_id_mismatch");
  }
  if (
    !Array.isArray(parsed.redirect_uris) ||
    parsed.redirect_uris.length === 0 ||
    !parsed.redirect_uris.every((u) => typeof u === "string")
  ) {
    throw new Error("cimd_invalid_redirect_uris");
  }
  const doc: CimdDocument = {
    client_id: parsed.client_id,
    client_name: typeof parsed.client_name === "string" ? parsed.client_name : undefined,
    redirect_uris: parsed.redirect_uris as string[],
    token_endpoint_auth_method:
      typeof parsed.token_endpoint_auth_method === "string"
        ? parsed.token_endpoint_auth_method
        : undefined,
    token_endpoint_auth_methods_supported:
      Array.isArray(parsed.token_endpoint_auth_methods_supported) &&
      parsed.token_endpoint_auth_methods_supported.every((m) => typeof m === "string")
        ? (parsed.token_endpoint_auth_methods_supported as string[])
        : undefined,
    token_endpoint_auth_signing_alg:
      typeof parsed.token_endpoint_auth_signing_alg === "string"
        ? parsed.token_endpoint_auth_signing_alg
        : undefined,
    jwks_uri: typeof parsed.jwks_uri === "string" ? parsed.jwks_uri : undefined,
  };
  cache.set(clientId, { value: doc, expiresAt: nowMs + CIMD_CACHE_TTL_MS });
  return doc;
}

export async function fetchAndValidateCimd(
  clientId: string,
  redirectUri: string,
  nowMs = Date.now(),
): Promise<CimdDocument> {
  const doc = await fetchCimdDocument(clientId, nowMs);
  if (!doc.redirect_uris.includes(redirectUri)) {
    throw new Error("cimd_redirect_uri_mismatch");
  }
  if (!isAllowedRedirectUri(redirectUri, true)) {
    throw new Error("cimd_redirect_uri_forbidden");
  }
  return doc;
}

async function fetchCimdJwks(jwksUri: string, nowMs = Date.now()): Promise<JSONWebKeySet> {
  validatePublicHttpsUrl(jwksUri, "jwks");
  const cached = jwksCache.get(jwksUri);
  if (cached && cached.expiresAt > nowMs) {
    return cached.value;
  }
  const parsed = await fetchPublicHttpsJson(jwksUri, "jwks");
  if (!Array.isArray(parsed.keys) || parsed.keys.length === 0) {
    throw new Error("jwks_invalid");
  }
  const jwks = parsed as unknown as JSONWebKeySet;
  jwksCache.set(jwksUri, { value: jwks, expiresAt: nowMs + CIMD_CACHE_TTL_MS });
  return jwks;
}

export async function verifyPrivateKeyJwtAssertion(input: {
  clientAssertion: string;
  clientAssertionType: string;
  explicitClientId?: string | null;
  expectedTokenEndpoint: string;
  expectedIssuer: string;
  nowMs?: number;
}): Promise<string> {
  if (
    input.clientAssertionType !== CLIENT_ASSERTION_TYPE_JWT_BEARER ||
    !input.clientAssertion
  ) {
    throw new Error("invalid_client_assertion");
  }
  const claims = decodeJwt(input.clientAssertion);
  const iss = typeof claims.iss === "string" ? claims.iss : "";
  const sub = typeof claims.sub === "string" ? claims.sub : "";
  if (!iss || sub !== iss) {
    throw new Error("invalid_client_assertion_claims");
  }
  if (
    input.explicitClientId !== undefined &&
    input.explicitClientId !== null &&
    input.explicitClientId !== iss
  ) {
    throw new Error("client_id_mismatch");
  }
  if (!isCimdClientId(iss)) {
    throw new Error("unsupported_client_id");
  }
  const nowMs = input.nowMs ?? Date.now();
  const doc = await fetchCimdDocument(iss, nowMs);
  if (!doc.jwks_uri) {
    throw new Error("cimd_missing_jwks_uri");
  }
  const allowedAlgs: readonly string[] = ALLOWED_CLIENT_ASSERTION_ALGS;
  let algorithms: string[] = [...ALLOWED_CLIENT_ASSERTION_ALGS];
  if (doc.token_endpoint_auth_signing_alg !== undefined) {
    if (!allowedAlgs.includes(doc.token_endpoint_auth_signing_alg)) {
      throw new Error("unsupported_signing_alg");
    }
    algorithms = [doc.token_endpoint_auth_signing_alg];
  }
  const jwks = await fetchCimdJwks(doc.jwks_uri, nowMs);
  await jwtVerify(input.clientAssertion, createLocalJWKSet(jwks), {
    issuer: iss,
    subject: iss,
    audience: [input.expectedTokenEndpoint, input.expectedIssuer],
    algorithms,
  });
  return iss;
}
