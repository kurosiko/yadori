import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";

import {
  ORIGIN,
  authorizeAndGetTokens,
  connectDeviceTunnel,
  createTestDevice,
  signTestDeviceJwt,
} from "./helpers";

describe("device auth, JWT replay, push update, and grant revocation", () => {
  it("accepts valid device JWT for push token update and tunnel, rejects invalid/expired/replayed/unregistered", async () => {
    const device = await createTestDevice("tok_1");
    const other = await createTestDevice("tok_other");

    // Unregistered device
    const ghost = await SELF.fetch(`${ORIGIN}/v1/devices/dev_nonexistent/tunnel`, {
      headers: { Upgrade: "websocket", Authorization: `Bearer ${await signTestDeviceJwt(device)}` },
    });
    expect(ghost.status).toBe(404);

    // Wrong signature (signed by other device)
    const wrongSigJwt = await signTestDeviceJwt(other, { sub: device.deviceId });
    const badSig = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/tunnel`, {
      headers: { Upgrade: "websocket", Authorization: `Bearer ${wrongSigJwt}` },
    });
    expect(badSig.status).toBe(401);

    // Expired JWT
    const now = Math.floor(Date.now() / 1000);
    const expiredJwt = await signTestDeviceJwt(device, { iat: now - 90, exp: now - 30 });
    const expired = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/tunnel`, {
      headers: { Upgrade: "websocket", Authorization: `Bearer ${expiredJwt}` },
    });
    expect(expired.status).toBe(401);

    // Wrong aud
    const wrongAudJwt = await signTestDeviceJwt(device, { aud: "https://evil.example.test" });
    const wrongAud = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/tunnel`, {
      headers: { Upgrade: "websocket", Authorization: `Bearer ${wrongAudJwt}` },
    });
    expect(wrongAud.status).toBe(401);

    // Valid push token update consumes jti; replaying same JWT on tunnel MUST fail
    const jti = "jti_replay_check_1";
    const validJwt = await signTestDeviceJwt(device, { jti });
    const pushOk = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/push`, {
      method: "PUT",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${validJwt}` },
      body: JSON.stringify({ fcm_token: "tok_2" }),
    });
    expect(pushOk.status).toBe(200);

    const replay = await SELF.fetch(`${ORIGIN}/v1/devices/${device.deviceId}/tunnel`, {
      headers: { Upgrade: "websocket", Authorization: `Bearer ${validJwt}` },
    });
    expect(replay.status).toBe(401);

    // Fresh JWT succeeds
    const ws = await connectDeviceTunnel(device);
    ws.close(1000, "done");
  });

  it("revokes grant and refresh tokens when device sends revoke frame", async () => {
    const device = await createTestDevice();
    const ws = await connectDeviceTunnel(device);
    const auth = await authorizeAndGetTokens({ device, ws, profile: "default" });

    // Extract grant_id from access token payload
    const payloadJson = JSON.parse(atob(auth.accessToken.split(".")[1]!.replaceAll("-", "+").replaceAll("_", "/"))) as {
      sub: string;
    };
    ws.send(JSON.stringify({ v: 1, t: "revoke", grant_id: payloadJson.sub }));

    // Give DO a tick to process WS message
    await new Promise((r) => setTimeout(r, 30));

    const callRes = await SELF.fetch(auth.resource, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auth.accessToken}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }),
    });
    expect(callRes.status).toBe(401);

    const refreshRes = await SELF.fetch(`${ORIGIN}/token`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "refresh_token",
        refresh_token: auth.refreshToken,
        client_id: auth.clientId,
        resource: auth.resource,
      }),
    });
    expect(refreshRes.status).toBe(400);
    ws.close(1000, "done");
  });
});
