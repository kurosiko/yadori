import { isAllowedRedirectUri, isLoopbackHost } from "./providers";

export const CIMD_MAX_BYTES = 64 * 1024;
export const CIMD_TIMEOUT_MS = 5_000;
export const CIMD_CACHE_TTL_MS = 5 * 60_000;

export interface CimdDocument {
  client_id: string;
  client_name?: string;
  redirect_uris: string[];
  token_endpoint_auth_method?: string;
}

interface CacheEntry {
  doc: CimdDocument;
  expiresAt: number;
}

const cache = new Map<string, CacheEntry>();
let fetchImpl: typeof fetch = (input, init) => fetch(input, init);

export function setCimdFetchForTest(fn: typeof fetch | null): void {
  fetchImpl = fn ?? ((input, init) => fetch(input, init));
}

export function clearCimdCacheForTest(): void {
  cache.clear();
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

export function validateCimdUrl(clientId: string): URL {
  let url: URL;
  try {
    url = new URL(clientId);
  } catch {
    throw new Error("cimd_invalid_url");
  }
  if (url.protocol !== "https:") {
    throw new Error("cimd_https_required");
  }
  if (url.username || url.password || url.hash) {
    throw new Error("cimd_forbidden_url_component");
  }
  if (url.pathname === "/" || url.pathname.length <= 1) {
    throw new Error("cimd_root_path_forbidden");
  }
  if (isPrivateOrLiteralHost(url.hostname)) {
    throw new Error("cimd_private_host_forbidden");
  }
  return url;
}

async function readBodyWithLimit(res: Response, maxBytes: number): Promise<string> {
  const contentLength = res.headers.get("content-length");
  if (contentLength && Number(contentLength) > maxBytes) {
    throw new Error("cimd_document_too_large");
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
          throw new Error("cimd_document_too_large");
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

export async function fetchAndValidateCimd(
  clientId: string,
  redirectUri: string,
  nowMs = Date.now(),
): Promise<CimdDocument> {
  validateCimdUrl(clientId);
  const cached = cache.get(clientId);
  let doc: CimdDocument;
  if (cached && cached.expiresAt > nowMs) {
    doc = cached.doc;
  } else {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), CIMD_TIMEOUT_MS);
    try {
      const res = await fetchImpl(clientId, {
        method: "GET",
        redirect: "error",
        headers: { Accept: "application/json" },
        signal: controller.signal,
      });
      if (!res.ok) {
        throw new Error(`cimd_fetch_failed_${res.status}`);
      }
      const text = await readBodyWithLimit(res, CIMD_MAX_BYTES);
      const parsed = JSON.parse(text) as Record<string, unknown>;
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
      doc = {
        client_id: parsed.client_id,
        client_name: typeof parsed.client_name === "string" ? parsed.client_name : undefined,
        redirect_uris: parsed.redirect_uris as string[],
        token_endpoint_auth_method:
          typeof parsed.token_endpoint_auth_method === "string"
            ? parsed.token_endpoint_auth_method
            : undefined,
      };
      cache.set(clientId, { doc, expiresAt: nowMs + CIMD_CACHE_TTL_MS });
    } catch (err) {
      if (err instanceof Error && err.name === "AbortError") {
        throw new Error("cimd_timeout");
      }
      if (err instanceof Error && err.message.startsWith("cimd_")) {
        throw err;
      }
      throw new Error("cimd_fetch_error");
    } finally {
      clearTimeout(timer);
    }
  }

  if (!doc.redirect_uris.includes(redirectUri)) {
    throw new Error("cimd_redirect_uri_mismatch");
  }
  if (!isAllowedRedirectUri(redirectUri, true)) {
    throw new Error("cimd_redirect_uri_forbidden");
  }
  return doc;
}
