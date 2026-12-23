import { z } from "zod";

import {
  MAX_FRAME_BYTES,
  PING_FRAME_TEXT,
  PONG_FRAME_TEXT,
  PROTOCOL_VERSION,
  type Frame,
} from "./generated";

export { MAX_FRAME_BYTES, PING_FRAME_TEXT, PONG_FRAME_TEXT, PROTOCOL_VERSION };
export type { Frame };

const clientRefSchema = z.looseObject({
  id: z.string().min(1),
  name: z.string().optional(),
});

const consentClientSchema = z.looseObject({
  id: z.string().min(1),
  name: z.string().optional(),
  redirect_host: z.string().min(1),
});

export const frameSchema = z.discriminatedUnion("t", [
  z.looseObject({
    v: z.literal(1),
    t: z.literal("req"),
    id: z.string().min(1),
    sid: z.string().min(1),
    proto: z.string().min(1),
    profile: z.string().min(1).optional(),
    client: clientRefSchema,
    grant: z.string().min(1),
    body: z.unknown(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("evt"),
    id: z.string().min(1),
    body: z.unknown(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("res"),
    id: z.string().min(1),
    body: z.unknown(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("cancel"),
    id: z.string().min(1),
    reason: z.string(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("catalog"),
    profile: z.string().min(1),
    etag: z.string(),
    tools: z.array(z.unknown()),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("notify"),
    profile: z.string().min(1),
    body: z.unknown(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("consent_req"),
    cid: z.string().min(1),
    client: consentClientSchema,
    profile: z.string().min(1),
    scopes: z.array(z.string()),
    match_code: z.string().min(1),
    expires_at: z.number().int(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("consent_res"),
    cid: z.string().min(1),
    approved: z.boolean(),
    grant: z.string().optional(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("revoke"),
    grant_id: z.string().min(1),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("ping"),
    ts: z.number().int().optional(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("pong"),
    ts: z.number().int().optional(),
  }),
  z.looseObject({
    v: z.literal(1),
    t: z.literal("bye"),
    reason: z.string(),
    retry_after_ms: z.number().int().nonnegative().optional(),
  }),
]);

const ENCODER = new TextEncoder();

export function parseFrame(raw: string): Frame {
  if (ENCODER.encode(raw).byteLength > MAX_FRAME_BYTES) {
    throw new Error("frame_too_large");
  }
  const parsedJson: unknown = JSON.parse(raw);
  if (!parsedJson || typeof parsedJson !== "object" || Array.isArray(parsedJson)) {
    throw new Error("frame_not_object");
  }
  const rec = parsedJson as Record<string, unknown>;
  if (rec.v !== PROTOCOL_VERSION) {
    throw new Error("unsupported_protocol_version");
  }
  return frameSchema.parse(rec) as Frame;
}

export function encodeFrame(frame: Frame): string {
  if (frame.v !== PROTOCOL_VERSION) {
    throw new Error("unsupported_protocol_version");
  }
  const encoded = JSON.stringify(frame);
  if (ENCODER.encode(encoded).byteLength > MAX_FRAME_BYTES) {
    throw new Error("frame_too_large");
  }
  return encoded;
}
