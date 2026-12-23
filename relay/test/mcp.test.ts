import { SELF } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";

import { setWakeMockForTest } from "../src/fcm";
import { DEFAULT_WAKE_TIMEOUT_MS } from "../src/hub/device-hub";
import {
  ORIGIN,
  authorizeAndGetTokens,
  connectDeviceTunnel,
  createTestDevice,
  parseSseEvents,
  typedEnv,
} from "./helpers";

afterEach(() => {
  setWakeMockForTest(null);
  vi.restoreAllMocks();
});

async function initSession(resource: string, accessToken: string, proto = "2025-11-25"): Promise<{ sid: string; proto: string }> {
  const res = await SELF.fetch(resource, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${accessToken}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: proto } }),
  });
  expect(res.status).toBe(200);
  const body = (await res.json()) as { result: { protocolVersion: string } };
  const sid = res.headers.get("Mcp-Session-Id")!;
  expect(sid).toBeTruthy();
  return { sid, proto: body.result.protocolVersion };
}

describe("MCP session layer, wake, SSE, cancel, rate limits, and zero-payload-retention", () => {
  it("keeps default wake timeout at 15s (§7.7)", () => {
    expect(DEFAULT_WAKE_TIMEOUT_MS).toBe(15_000);
  });

  it("negotiates MCP versions, serves cached catalog, rejects bad sessions, relays progress/notify/cancel, and stores/logs ZERO payload bytes", async () => {
    const logSpy = vi.spyOn(console, "log").mockImplementation(() => {});
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});

    const sentinelArg = "SENTINEL_ARG_DO_NOT_PERSIST_9f81c2b4";
    const sentinelRes = "SENTINEL_RESULT_DO_NOT_PERSIST_7e3a5d10";

    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const auth = await authorizeAndGetTokens({ device, ws, profile: "uni" });

    // Negotiate both supported versions
    const sess1 = await initSession(auth.resource, auth.accessToken, "2025-06-18");
    expect(sess1.proto).toBe("2025-06-18");
    const sess2 = await initSession(auth.resource, auth.accessToken, "2025-11-25");
    expect(sess2.proto).toBe("2025-11-25");

    // Missing/invalid Mcp-Session-Id rejected
    const noSid = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auth.accessToken}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list" }),
    });
    expect(noSid.status).toBe(404);

    // Push catalog from device -> served from cache without sending req to device
    ws.send(
      JSON.stringify({
        v: 1,
        t: "catalog",
        profile: "uni",
        etag: "etag-1",
        tools: [{ name: "hello__greet", description: "Hi", inputSchema: { type: "object" } }],
      }),
    );
    await new Promise((r) => setTimeout(r, 20));

    const listRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess2.sid,
      },
      body: JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list" }),
    });
    expect(listRes.status).toBe(200);
    const listBody = (await listRes.json()) as { result: { tools: Array<{ name: string }> } };
    expect(listBody.result.tools.map((t) => t.name)).toEqual(["hello__greet"]);

    // Open GET SSE stream and verify notify -> list_changed delivery
    const getRes = await SELF.fetch(auth.resource, {
      method: "GET",
      headers: { Authorization: `Bearer ${auth.accessToken}`, "Mcp-Session-Id": sess2.sid },
    });
    expect(getRes.status).toBe(200);
    const getReader = getRes.body!.getReader();
    ws.send(
      JSON.stringify({
        v: 1,
        t: "notify",
        profile: "uni",
        body: { jsonrpc: "2.0", method: "notifications/tools/list_changed" },
      }),
    );
    const notifyChunk = await getReader.read();
    const notifyText = new TextDecoder().decode(notifyChunk.value);
    expect(notifyText).toContain("notifications/tools/list_changed");
    await getReader.cancel();

    // Forward tools/call with sentinel payload -> device emits progress evt + res
    ws.addEventListener("message", (ev: MessageEvent) => {
      const msg = JSON.parse(String(ev.data)) as Record<string, unknown>;
      if (msg.t === "req") {
        const rid = String(msg.id);
        expect(JSON.stringify(msg.body)).toContain(sentinelArg);
        ws.send(
          JSON.stringify({
            v: 1,
            t: "evt",
            id: rid,
            body: { jsonrpc: "2.0", method: "notifications/progress", params: { progressToken: "p1", progress: 0.5 } },
          }),
        );
        ws.send(
          JSON.stringify({
            v: 1,
            t: "res",
            id: rid,
            body: {
              jsonrpc: "2.0",
              id: 99,
              result: { content: [{ type: "text", text: sentinelRes }], isError: false },
            },
          }),
        );
      }
    });

    const callRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json, text/event-stream",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess2.sid,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 42,
        method: "tools/call",
        params: { name: "hello__greet", arguments: { name: sentinelArg }, _meta: { progressToken: "p1" } },
      }),
    });
    expect(callRes.status).toBe(200);
    expect(callRes.headers.get("X-Yadori-Request-Id")).toBeTruthy();
    const sseText = await callRes.text();
    const events = parseSseEvents(sseText) as Array<Record<string, unknown>>;
    expect(events).toHaveLength(2);
    expect(events[0]!.method).toBe("notifications/progress");
    expect(events[1]!.id).toBe(42);
    expect(JSON.stringify(events[1])).toContain(sentinelRes);

    // Exhaustive ZERO payload retention check: scan ALL console logs + ALL SQLite tables in both DOs!
    const allLogs = [...logSpy.mock.calls, ...warnSpy.mock.calls, ...errSpy.mock.calls]
      .flat()
      .map((x) => String(x))
      .join("\n");
    expect(allLogs).not.toContain(sentinelArg);
    expect(allLogs).not.toContain(sentinelRes);

    const devDump = await typedEnv.DEVICE_HUB.get(typedEnv.DEVICE_HUB.idFromName(`dev:${device.deviceId}`)).debugDumpAllStorageStringsForTest();
    const globalDump = await typedEnv.DEVICE_HUB.get(typedEnv.DEVICE_HUB.idFromName("__global__")).debugDumpAllStorageStringsForTest();
    const storageBlob = [...devDump, ...globalDump].join("\n");
    expect(storageBlob).not.toContain(sentinelArg);
    expect(storageBlob).not.toContain(sentinelRes);

    // DELETE session invalidates subsequent calls
    const delRes = await SELF.fetch(auth.resource, {
      method: "DELETE",
      headers: { Authorization: `Bearer ${auth.accessToken}`, "Mcp-Session-Id": sess1.sid },
    });
    expect(delRes.status).toBe(204);
    const afterDel = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess1.sid,
      },
      body: JSON.stringify({ jsonrpc: "2.0", id: 3, method: "ping" }),
    });
    expect(afterDel.status).toBe(404);

    ws.close(1000, "done");
  });

  it("sends cancel frame to device when client aborts SSE stream", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const auth = await authorizeAndGetTokens({ device, ws, profile: "default" });
    const sess = await initSession(auth.resource, auth.accessToken);

    const cancelPromise = new Promise<{ id: string; reason: string }>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("timed out waiting for cancel frame")), 5000);
      ws.addEventListener("message", (ev: MessageEvent) => {
        const msg = JSON.parse(String(ev.data)) as Record<string, unknown>;
        if (msg.t === "cancel") {
          clearTimeout(timer);
          resolve({ id: String(msg.id), reason: String(msg.reason) });
        }
      });
    });

    const callRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "text/event-stream",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess.sid,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 7,
        method: "tools/call",
        params: { name: "evil_loop__spin", arguments: {} },
      }),
    });
    expect(callRes.status).toBe(200);
    const reader = callRes.body!.getReader();
    await reader.cancel();

    const cancelled = await cancelPromise;
    expect(cancelled.reason).toBe("client_disconnected");
    ws.close(1000, "done");
  });

  it("wakes offline device via FCM mock and returns device_offline isError on timeout", async () => {
    const woke: string[] = [];
    setWakeMockForTest(({ deviceId, requestId }) => {
      woke.push(`${deviceId}:${requestId}`);
      return { ok: true, mocked: true };
    });

    const device = await createTestDevice("fcm_offline");
    const ws = await connectDeviceTunnel(device);
    const auth = await authorizeAndGetTokens({ device, ws, profile: "default" });
    const sess = await initSession(auth.resource, auth.accessToken);
    ws.close(1000, "going offline");
    await new Promise((r) => setTimeout(r, 80));

    const start = Date.now();
    const res = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess.sid,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 88,
        method: "tools/call",
        params: { name: "hello__greet", arguments: {} },
      }),
    });
    const elapsedMs = Date.now() - start;
    expect(res.status).toBe(200);
    expect(res.headers.get("X-Yadori-Request-Id")).toBeTruthy();
    expect(elapsedMs).toBeGreaterThanOrEqual(DEFAULT_WAKE_TIMEOUT_MS - 500);
    expect(woke.length).toBeGreaterThanOrEqual(1);
    const body = (await res.json()) as {
      result: { isError: boolean; structuredContent: { error: { code: string } } };
    };
    expect(body.result.isError).toBe(true);
    expect(body.result.structuredContent.error.code).toBe("device_offline");
  }, 25_000);

  it("enforces tool call rate limit (60/min)", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    ws.addEventListener("message", (ev: MessageEvent) => {
      const msg = JSON.parse(String(ev.data)) as Record<string, unknown>;
      if (msg.t === "req") {
        ws.send(
          JSON.stringify({
            v: 1,
            t: "res",
            id: String(msg.id),
            body: { jsonrpc: "2.0", id: 1, result: { content: [{ type: "text", text: "ok" }], isError: false } },
          }),
        );
      }
    });
    const auth = await authorizeAndGetTokens({ device, ws, profile: "default" });
    const sess = await initSession(auth.resource, auth.accessToken);
    for (let i = 0; i < 60; i += 1) {
      const r = await SELF.fetch(auth.resource, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${auth.accessToken}`,
          "Mcp-Session-Id": sess.sid,
        },
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: i,
          method: "tools/call",
          params: { name: "hello__greet", arguments: {} },
        }),
      });
      expect(r.status).toBe(200);
    }
    const limited = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${auth.accessToken}`,
        "Mcp-Session-Id": sess.sid,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 61,
        method: "tools/call",
        params: { name: "hello__greet", arguments: {} },
      }),
    });
    expect(limited.status).toBe(429);
    ws.close(1000, "done");
  });

  it("enforces consent rate limit (10/hr) and device registration IP rate limit", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const redirectUri = "http://127.0.0.1:4321/cb";
    const resReg = await SELF.fetch(`${ORIGIN}/register`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ redirect_uris: [redirectUri], token_endpoint_auth_method: "none" }),
    });
    const { client_id: clientId } = (await resReg.json()) as { client_id: string };
    const resource = `${ORIGIN}/d/${encodeURIComponent(device.deviceId)}/p/default/mcp`;

    for (let i = 0; i < 10; i += 1) {
      const r = await SELF.fetch(
        `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&code_challenge_method=S256&resource=${encodeURIComponent(resource)}`,
      );
      expect(r.status).toBe(200);
    }
    const eleventh = await SELF.fetch(
      `${ORIGIN}/authorize?response_type=code&client_id=${encodeURIComponent(clientId)}&redirect_uri=${encodeURIComponent(redirectUri)}&code_challenge=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&code_challenge_method=S256&resource=${encodeURIComponent(resource)}`,
    );
    expect(eleventh.status).toBe(429);

    // Registration rate limit on a single IP (10/min)
    const fixedIp = "198.51.100.77";
    for (let i = 0; i < 10; i += 1) {
      const r = await SELF.fetch(`${ORIGIN}/v1/devices`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "cf-connecting-ip": fixedIp },
        body: JSON.stringify({ public_key: device.publicJwk, app_version: "0.1.0" }),
      });
      expect(r.status).toBe(201);
    }
    const blocked = await SELF.fetch(`${ORIGIN}/v1/devices`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "cf-connecting-ip": fixedIp },
      body: JSON.stringify({ public_key: device.publicJwk, app_version: "0.1.0" }),
    });
    expect(blocked.status).toBe(429);

    ws.close(1000, "done");
  });
});
