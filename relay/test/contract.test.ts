import { describe, expect, it } from "vitest";
import type { JWK } from "jose";

import framesFixture from "../../crates/yadori-proto/fixtures/frames.json";
import invalidFramesFixture from "../../crates/yadori-proto/fixtures/invalid_frames.json";
import jwsFixture from "../../crates/yadori-proto/fixtures/jws.json";
import { signGrantJws, verifyDeviceJwt, verifyGrantJws } from "../src/proto/crypto";
import {
  MAX_FRAME_BYTES,
  PING_FRAME_TEXT,
  PONG_FRAME_TEXT,
  encodeFrame,
  parseFrame,
} from "../src/proto/frames";
import type { EcPublicJwk } from "../src/proto/generated";

describe("yadori-proto contract tests", () => {
  it("parses and re-encodes all valid Rust frame fixtures", () => {
    for (const fx of framesFixture) {
      const raw = JSON.stringify(fx.json);
      const parsed = parseFrame(raw);
      const reencoded = JSON.parse(encodeFrame(parsed)) as Record<string, unknown>;
      expect(reencoded.v, fx.name).toBe(1);
      expect(reencoded.t, fx.name).toBe(fx.json.t);
      if (!("ignore_extra_keys" in fx && fx.ignore_extra_keys)) {
        expect(reencoded, fx.name).toEqual(fx.json);
      }
    }
  });

  it("matches exact auto-response ping/pong frame strings", () => {
    expect(encodeFrame({ v: 1, t: "ping" })).toBe(PING_FRAME_TEXT);
    expect(encodeFrame({ v: 1, t: "pong" })).toBe(PONG_FRAME_TEXT);
  });

  it("rejects all invalid Rust frame fixtures and oversized frames", () => {
    for (const fx of invalidFramesFixture) {
      expect(() => parseFrame(fx.raw), fx.name).toThrow();
    }
    const oversize = JSON.stringify({ v: 1, t: "cancel", id: "x", reason: "a".repeat(MAX_FRAME_BYTES) });
    expect(() => parseFrame(oversize)).toThrow("frame_too_large");
  });

  it("verifies Rust-signed Grant JWS and Device JWT in TypeScript", async () => {
    const pubJwk = jwsFixture.public_jwk as EcPublicJwk;
    const grant = await verifyGrantJws(
      jwsFixture.rust_signed_grant_jws,
      pubJwk,
      jwsFixture.expected_iss,
      jwsFixture.now,
    );
    expect(grant).toEqual(jwsFixture.grant_claims);

    const deviceJwt = await verifyDeviceJwt(
      jwsFixture.rust_signed_device_jwt,
      pubJwk,
      jwsFixture.expected_aud,
      jwsFixture.expected_iss,
      jwsFixture.now,
    );
    expect(deviceJwt).toEqual(jwsFixture.device_jwt_claims);

    // Reject expired, wrong issuer, wrong audience
    await expect(
      verifyGrantJws(jwsFixture.rust_signed_grant_jws, pubJwk, jwsFixture.expected_iss, jwsFixture.grant_claims.exp),
    ).rejects.toThrow();
    await expect(
      verifyGrantJws(jwsFixture.rust_signed_grant_jws, pubJwk, "dev_wrong", jwsFixture.now),
    ).rejects.toThrow();
    await expect(
      verifyDeviceJwt(
        jwsFixture.rust_signed_device_jwt,
        pubJwk,
        "https://wrong.example.test",
        jwsFixture.expected_iss,
        jwsFixture.now,
      ),
    ).rejects.toThrow();
  });

  it("signs a Grant JWS in TypeScript verifiable against the fixture public key", async () => {
    const privJwk = jwsFixture.private_jwk as JWK;
    const pubJwk = jwsFixture.public_jwk as EcPublicJwk;
    const signed = await signGrantJws(jwsFixture.grant_claims, privJwk);
    const verified = await verifyGrantJws(signed, pubJwk, jwsFixture.expected_iss, jwsFixture.now);
    expect(verified).toEqual(jwsFixture.grant_claims);
  });
});
