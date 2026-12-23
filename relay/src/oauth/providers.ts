/**
 * Known MCP OAuth client redirect URI policies and provider notes.
 *
 * Findings carried over from M0 S3 (`docs/spikes/S3.md`):
 * - ChatGPT developer mode: uses CIMD (`https://chatgpt.com/oauth/client.json`),
 *   declares `private_key_jwt`, requires `authorization_response_iss_parameter_supported: true`
 *   in AS metadata and `iss` in authorization redirect responses.
 * - Claude Web / Desktop: uses CIMD (`https://claude.ai/oauth/mcp-oauth-client-metadata`),
 *   `token_endpoint_auth_method: "none"`.
 * - Claude Code: uses CIMD with HTTPS client metadata URL and loopback callback.
 * - Gemini CLI: uses DCR with callback allowlist.
 * - MCP Inspector: uses DCR with loopback HTTP redirect URIs.
 */

const ALLOWED_HTTPS_EXACT_HOSTS = new Set([
  "chatgpt.com",
  "chat.openai.com",
  "claude.ai",
  "claude.com",
  "oauth.pstmn.io",
  "vscode.dev",
  "insiders.vscode.dev",
  "cursor.sh",
]);

const ALLOWED_HTTPS_SUFFIXES = [
  ".openai.com",
  ".chatgpt.com",
  ".anthropic.com",
  ".claude.ai",
  ".claude.com",
  ".googleusercontent.com",
  ".google.com",
];

const LOOPBACK_HOSTS = new Set(["localhost", "127.0.0.1", "[::1]"]);

export const ALLOWED_SCOPES = new Set(["tools:read", "tools:write"]);

export function isLoopbackHost(hostname: string): boolean {
  return LOOPBACK_HOSTS.has(hostname.toLowerCase());
}

export function isAllowedRedirectUri(raw: string, allowCustomHttps = false): boolean {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return false;
  }
  if (url.username || url.password || url.hash) {
    return false;
  }
  const host = url.hostname.toLowerCase();
  if (!host || host.includes("*")) {
    return false;
  }
  if (url.protocol === "http:") {
    // Plain HTTP is strictly limited to loopback callbacks (native CLI / Inspector / tests).
    return isLoopbackHost(host);
  }
  if (url.protocol !== "https:") {
    return false;
  }
  if (isLoopbackHost(host)) {
    return true;
  }
  if (ALLOWED_HTTPS_EXACT_HOSTS.has(host)) {
    return true;
  }
  if (ALLOWED_HTTPS_SUFFIXES.some((suffix) => host.endsWith(suffix))) {
    return true;
  }
  return allowCustomHttps;
}

export function redirectHost(raw: string): string {
  try {
    return new URL(raw).host;
  } catch {
    return raw;
  }
}

export function normalizeScopes(scopeStr: string | null | undefined): string[] {
  if (!scopeStr || scopeStr.trim().length === 0) {
    return ["tools:read"];
  }
  const parts = scopeStr
    .trim()
    .split(/\s+/)
    .filter((s) => ALLOWED_SCOPES.has(s));
  const unique = Array.from(new Set(parts));
  return unique.length > 0 ? unique : [];
}
