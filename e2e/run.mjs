import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";

const RELAY_URL = process.env.RELAY_URL;
const ADMIN_URL = process.env.ADMIN_URL;
const ADMIN_TOKEN = process.env.ADMIN_TOKEN;
const ECHO_PKG = process.env.ECHO_PKG;
const LOOP_PKG = process.env.LOOP_PKG;
const FRAMES_FILE = process.env.FRAMES_FILE;
const MODE = process.env.E2E_MODE ?? "full";

assert.ok(RELAY_URL && ADMIN_URL && ADMIN_TOKEN, "RELAY_URL, ADMIN_URL, ADMIN_TOKEN required");

function b64url(buf) {
  return Buffer.from(buf).toString("base64").replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function makePkce() {
  const verifier = b64url(crypto.randomBytes(32)) + "e2e0123456789";
  const challenge = b64url(crypto.createHash("sha256").update(verifier).digest());
  return { verifier, challenge };
}

async function admin(path, method = "GET", body) {
  const res = await fetch(`${ADMIN_URL}${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${ADMIN_TOKEN}`,
      ...(body ? { "Content-Type": "application/json" } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json();
  if (!res.ok) {
    throw new Error(`admin ${method} ${path} failed (${res.status}): ${JSON.stringify(data)}`);
  }
  return data;
}

function parseSseData(text) {
  const events = [];
  for (const block of text.split("\n\n")) {
    const line = block.split("\n").find((l) => l.startsWith("data: "));
    if (line) events.push(JSON.parse(line.slice("data: ".length)));
  }
  return events;
}

async function oauthFlow(endpointUrl) {
  const u = new URL(endpointUrl);
  const prUrl = `${RELAY_URL}/.well-known/oauth-protected-resource${u.pathname}`;
  const prRes = await fetch(prUrl);
  assert.equal(prRes.status, 200, "RFC 9728 metadata");
  const pr = await prRes.json();
  assert.equal(pr.resource, endpointUrl);

  const asRes = await fetch(`${pr.authorization_servers[0]}/.well-known/oauth-authorization-server`);
  assert.equal(asRes.status, 200, "RFC 8414 metadata");
  const asMeta = await asRes.json();
  assert.equal(asMeta.client_id_metadata_document_supported, true);
  assert.equal(asMeta.authorization_response_iss_parameter_supported, true);

  const redirectUri = "http://127.0.0.1:43210/callback";
  const regRes = await fetch(asMeta.registration_endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      client_name: "Yadori E2E Client",
      redirect_uris: [redirectUri],
      token_endpoint_auth_method: "none",
    }),
  });
  assert.equal(regRes.status, 201, "DCR");
  const { client_id: clientId } = await regRes.json();

  const pkce = makePkce();
  const state = "e2e_" + crypto.randomUUID();
  const authUrl = new URL(asMeta.authorization_endpoint);
  authUrl.searchParams.set("response_type", "code");
  authUrl.searchParams.set("client_id", clientId);
  authUrl.searchParams.set("redirect_uri", redirectUri);
  authUrl.searchParams.set("code_challenge", pkce.challenge);
  authUrl.searchParams.set("code_challenge_method", "S256");
  authUrl.searchParams.set("resource", endpointUrl);
  authUrl.searchParams.set("scope", "tools:read tools:write");
  authUrl.searchParams.set("state", state);

  const authRes = await fetch(authUrl.toString());
  assert.equal(authRes.status, 200, "/authorize HTML");
  const html = await authRes.text();
  const waitMatch = /const waitUrl = ("\/authorize\/wait\?[^"]+")/.exec(html);
  assert.ok(waitMatch, "waitUrl embedded in /authorize HTML");
  const waitUrl = `${RELAY_URL}${JSON.parse(waitMatch[1])}&timeout_ms=10000`;

  const waitRes = await fetch(waitUrl);
  assert.equal(waitRes.status, 200);
  const waitBody = await waitRes.json();
  assert.equal(waitBody.status, "approved", `consent approved: ${JSON.stringify(waitBody)}`);
  const redirected = new URL(waitBody.redirect_to);
  assert.equal(redirected.searchParams.get("state"), state);
  assert.equal(redirected.searchParams.get("iss"), asMeta.issuer);
  const code = redirected.searchParams.get("code");
  assert.ok(code, "auth code received");

  const tokenRes = await fetch(asMeta.token_endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({
      grant_type: "authorization_code",
      code,
      redirect_uri: redirectUri,
      client_id: clientId,
      code_verifier: pkce.verifier,
      resource: endpointUrl,
    }),
  });
  assert.equal(tokenRes.status, 200, "/token");
  const tokens = await tokenRes.json();
  assert.ok(tokens.access_token && tokens.refresh_token);
  return tokens;
}

async function initSession(endpointUrl, accessToken) {
  const res = await fetch(endpointUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${accessToken}`,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: { protocolVersion: "2025-11-25" },
    }),
  });
  assert.equal(res.status, 200, "MCP initialize");
  const sid = res.headers.get("Mcp-Session-Id");
  assert.ok(sid, "Mcp-Session-Id");
  return sid;
}

async function callTool(endpointUrl, accessToken, sid, id, name, args, signal) {
  const res = await fetch(endpointUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json, text/event-stream",
      Authorization: `Bearer ${accessToken}`,
      "Mcp-Session-Id": sid,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id,
      method: "tools/call",
      params: { name, arguments: args },
    }),
    signal,
  });
  assert.equal(res.status, 200, `tools/call HTTP ${res.status}`);
  assert.ok(res.headers.get("X-Yadori-Request-Id"), "X-Yadori-Request-Id present");
  const ct = res.headers.get("Content-Type") ?? "";
  if (ct.includes("text/event-stream")) {
    const events = parseSseData(await res.text());
    return events[events.length - 1];
  }
  return res.json();
}

async function listTools(endpointUrl, accessToken, sid) {
  const res = await fetch(endpointUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${accessToken}`,
      "Mcp-Session-Id": sid,
    },
    body: JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list" }),
  });
  assert.equal(res.status, 200);
  const body = await res.json();
  return body.result.tools;
}

async function waitUntilConnected() {
  for (let i = 0; i < 40; i += 1) {
    const st = await admin("/admin/status");
    if (st.tunnel_state === "Connected") return st;
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error("timed out waiting for hostd tunnel Connected");
}

async function runFull() {
  const status = await waitUntilConnected();
  const endpointUrl = status.endpoint_url;
  assert.ok(endpointUrl, "hostd endpoint_url");

  // 1. OAuth discovery + DCR + consent + PKCE + tools/list + tools/call (hello__greet)
  const sentinel = "E2E_SENTINEL_ARG_REDACTED_8c41";
  const tokens = await oauthFlow(endpointUrl);
  const sid = await initSession(endpointUrl, tokens.access_token);
  const tools1 = await listTools(endpointUrl, tokens.access_token, sid);
  assert.ok(tools1.some((t) => t.name === "hello__greet"), "hello__greet in catalog");

  const greet = await callTool(endpointUrl, tokens.access_token, sid, 10, "hello__greet", { name: sentinel });
  assert.equal(greet.result.isError, false);
  assert.ok(JSON.stringify(greet.result).includes(sentinel));
  console.log("[e2e] scenario 1 PASS: OAuth + tools/list + hello__greet");

  // 2. Offline -> device_offline -> wake hook reconnect -> recovers
  await admin("/admin/tunnel/disconnect", "POST");
  await new Promise((r) => setTimeout(r, 200));
  const offlineRes = await callTool(endpointUrl, tokens.access_token, sid, 11, "hello__greet", { name: "wake" });
  assert.equal(offlineRes.result.isError, false, "wake hook reconnected and call succeeded");
  assert.ok(JSON.stringify(offlineRes.result).includes("wake"));
  console.log("[e2e] scenario 2 PASS: disconnect -> wake hook reconnect -> recovered");

  // 3. Policy ask: approve, reject, timeout
  await admin("/admin/policy", "POST", {
    scope: "global",
    plugin_id: "hello",
    tool: "greet",
    policy: "ask",
  });
  await admin("/admin/approval-mode", "POST", { mode: "auto_approve" });
  const approved = await callTool(endpointUrl, tokens.access_token, sid, 12, "hello__greet", { name: "ok" });
  assert.equal(approved.result.isError, false);

  await admin("/admin/approval-mode", "POST", { mode: "auto_deny" });
  const denied = await callTool(endpointUrl, tokens.access_token, sid, 13, "hello__greet", { name: "no" });
  assert.equal(denied.result.isError, true);
  assert.equal(denied.result.structuredContent.error.code, "approval_rejected");

  await admin("/admin/approval-mode", "POST", { mode: "timeout" });
  const timedOut = await callTool(endpointUrl, tokens.access_token, sid, 14, "hello__greet", { name: "late" });
  assert.equal(timedOut.result.isError, true);
  assert.equal(timedOut.result.structuredContent.error.code, "approval_timeout");

  await admin("/admin/policy", "POST", {
    scope: "global",
    plugin_id: "hello",
    tool: "greet",
    policy: "allow",
  });
  await admin("/admin/approval-mode", "POST", { mode: "auto_approve" });
  console.log("[e2e] scenario 3 PASS: ask approve/reject/timeout");

  // 4. Open GET SSE stream, dynamically install echo-http -> list_changed + catalog update
  const sseAbort = new AbortController();
  const sseRes = await fetch(endpointUrl, {
    method: "GET",
    headers: {
      Authorization: `Bearer ${tokens.access_token}`,
      "Mcp-Session-Id": sid,
    },
    signal: sseAbort.signal,
  });
  assert.equal(sseRes.status, 200, "GET SSE opened");
  const sseReader = sseRes.body.getReader();
  const listChangedPromise = (async () => {
    const decoder = new TextDecoder();
    let acc = "";
    while (true) {
      const { done, value } = await sseReader.read();
      if (done) break;
      acc += decoder.decode(value, { stream: true });
      if (acc.includes("notifications/tools/list_changed")) {
        return acc;
      }
    }
    throw new Error("SSE closed before list_changed");
  })();

  await admin("/admin/install", "POST", { path: ECHO_PKG, grant_all_permissions: true });
  await Promise.race([
    listChangedPromise,
    new Promise((_, rej) => setTimeout(() => rej(new Error("list_changed timed out")), 8000)),
  ]);
  sseAbort.abort();
  await new Promise((r) => setTimeout(r, 150));
  const tools2 = await listTools(endpointUrl, tokens.access_token, sid);
  assert.ok(tools2.some((t) => t.name.startsWith("echo_http__")), "echo_http tool added to catalog");
  console.log("[e2e] scenario 5 PASS: dynamic plugin install -> catalog + list_changed SSE");

  // 5. Client disconnect aborts slow/looping tool call cleanly
  await admin("/admin/install", "POST", { path: LOOP_PKG, grant_all_permissions: false });
  await admin("/admin/policy", "POST", {
    scope: "global",
    plugin_id: "evil_loop",
    tool: "spin",
    policy: "allow",
  });
  const callAbort = new AbortController();
  const loopPromise = fetch(endpointUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "text/event-stream",
      Authorization: `Bearer ${tokens.access_token}`,
      "Mcp-Session-Id": sid,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 15,
      method: "tools/call",
      params: { name: "evil_loop__spin", arguments: {} },
    }),
    signal: callAbort.signal,
  }).catch(() => null);
  await new Promise((r) => setTimeout(r, 250));
  callAbort.abort();
  await loopPromise;
  await new Promise((r) => setTimeout(r, 300));
  // Hostd remains healthy and responsive immediately after cancellation
  const afterCancel = await callTool(endpointUrl, tokens.access_token, sid, 16, "hello__greet", { name: "alive" });
  assert.equal(afterCancel.result.isError, false);
  console.log("[e2e] scenario 6 PASS: client abort cancels evil-loop cleanly");

  // 6. Revoke grant -> relay rejects (401)
  const afterGrantStatus = await admin("/admin/status");
  assert.ok(afterGrantStatus.grants.length > 0);
  await admin("/admin/revoke", "POST", { grant_id: afterGrantStatus.grants[0].id });
  await new Promise((r) => setTimeout(r, 150));
  const revokedRes = await fetch(endpointUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${tokens.access_token}`,
      "Mcp-Session-Id": sid,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 17,
      method: "tools/call",
      params: { name: "hello__greet", arguments: { name: "nope" } },
    }),
  });
  assert.equal(revokedRes.status, 401, "relay rejects revoked grant");
  console.log("[e2e] scenario 4a PASS: revoked grant rejected by relay");

  // 7. Frame recorder redacted bodies (default)
  if (FRAMES_FILE) {
    const rec = fs.readFileSync(FRAMES_FILE, "utf8");
    assert.ok(rec.includes('"sha256"'), "frame recorder hashed bodies");
    assert.ok(!rec.includes(sentinel), "frame recorder did not persist plaintext sentinel arg");
    console.log("[e2e] scenario 7 PASS: --record-frames redacts bodies by default");
  }
}

async function runDeviceOfflineTimeout() {
  const status = await waitUntilConnected();
  const endpointUrl = status.endpoint_url;
  const tokens = await oauthFlow(endpointUrl);
  const sid = await initSession(endpointUrl, tokens.access_token);
  await admin("/admin/tunnel/disconnect", "POST");
  await new Promise((r) => setTimeout(r, 200));
  const res = await callTool(endpointUrl, tokens.access_token, sid, 20, "hello__greet", { name: "off" });
  assert.equal(res.result.isError, true);
  assert.equal(res.result.structuredContent.error.code, "device_offline");
  console.log("[e2e] scenario 2b PASS: offline without wake returns device_offline isError");
}

async function runRevokedDeviceEnforcement() {
  const status = await waitUntilConnected();
  const endpointUrl = status.endpoint_url;
  const tokens = await oauthFlow(endpointUrl);
  const sid = await initSession(endpointUrl, tokens.access_token);
  const st = await admin("/admin/status");
  await admin("/admin/revoke", "POST", { grant_id: st.grants[0].id });
  await new Promise((r) => setTimeout(r, 150));

  // Relay has UNSAFE_DISABLE_RELAY_GRANT_CHECK=true so it FORWARDS the revoked token;
  // the DEVICE itself MUST reject it with grant_invalid!
  const res = await callTool(endpointUrl, tokens.access_token, sid, 30, "hello__greet", { name: "bypass" });
  assert.equal(res.result.isError, true, "device rejected revoked grant");
  assert.equal(res.result.structuredContent.error.code, "grant_invalid");
  console.log("[e2e] scenario 4b PASS: device rejects revoked grant even with relay check disabled");
}

if (MODE === "full") {
  await runFull();
} else if (MODE === "offline") {
  await runDeviceOfflineTimeout();
} else if (MODE === "revoked-bypass") {
  await runRevokedDeviceEnforcement();
} else {
  throw new Error(`unknown E2E_MODE=${MODE}`);
}
