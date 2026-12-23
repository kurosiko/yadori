import {
  CompactSign,
  SignJWT,
  compactVerify,
  decodeProtectedHeader,
  exportJWK,
  generateKeyPair,
  importJWK,
  jwtVerify,
  type JWK,
} from "jose";

import {
  DEVICE_JWT_CLOCK_SKEW_SECS,
  DEVICE_JWT_HARD_MAX_LIFETIME_SECS,
  type DeviceJwtClaims,
  type EcPublicJwk,
  type GrantClaims,
} from "./generated";

const ENCODER = new TextEncoder();
const DECODER = new TextDecoder();
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

export interface AccessTokenClaims {
  sub: string; // grant_id
  aud: string; // resource URL (/d/{id}/p/{profile}/mcp)
  iss: string; // relay origin
  client_id: string;
  scope: string;
  prof: string;
  jws: string; // device-signed grant JWS forwarded on req
  iat: number;
  exp: number;
}

export function base64UrlEncode(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 1) {
    binary += String.fromCharCode(bytes[i]!);
  }
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

export function base64UrlDecode(str: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(str)) {
    throw new Error("invalid base64url characters");
  }
  const padded = str.replaceAll("-", "+").replaceAll("_", "/").padEnd(Math.ceil(str.length / 4) * 4, "=");
  const binary = atob(padded);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export async function sha256Hex(input: string | Uint8Array): Promise<string> {
  const bytes = typeof input === "string" ? ENCODER.encode(input) : input;
  const buf = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(buf, (b) => b.toString(16).padStart(2, "0")).join("");
}

export async function verifyPkceS256(verifier: string, challenge: string): Promise<boolean> {
  if (verifier.length < 43 || verifier.length > 128) return false;
  if (!/^[A-Za-z0-9\-._~]+$/.test(verifier)) return false;
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", ENCODER.encode(verifier)));
  return timingSafeEqualStr(base64UrlEncode(digest), challenge);
}

export function timingSafeEqualStr(a: string, b: string): boolean {
  const ab = ENCODER.encode(a);
  const bb = ENCODER.encode(b);
  if (ab.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ab.length; i += 1) {
    diff |= ab[i]! ^ bb[i]!;
  }
  return diff === 0;
}

export function randomToken(bytes = 32): string {
  const buf = new Uint8Array(bytes);
  crypto.getRandomValues(buf);
  return base64UrlEncode(buf);
}

export function randomMatchCode(): string {
  const buf = new Uint8Array(1);
  crypto.getRandomValues(buf);
  // Rejection-free mapping to 00..99 is fine for a 2-digit visual confirmation code.
  return String(buf[0]! % 100).padStart(2, "0");
}

export function newUlid(nowMs = Date.now()): string {
  let time = BigInt(nowMs);
  const timeChars = new Array<string>(10);
  for (let i = 9; i >= 0; i -= 1) {
    timeChars[i] = CROCKFORD[Number(time & 31n)]!;
    time >>= 5n;
  }
  const rand = new Uint8Array(16);
  crypto.getRandomValues(rand);
  const randChars = new Array<string>(16);
  for (let i = 0; i < 16; i += 1) {
    randChars[i] = CROCKFORD[rand[i]! & 31]!;
  }
  return timeChars.join("") + randChars.join("");
}

export function isValidEcPublicJwk(value: unknown): value is EcPublicJwk {
  if (!value || typeof value !== "object") return false;
  const obj = value as Record<string, unknown>;
  if (obj.kty !== "EC" || obj.crv !== "P-256") return false;
  if (typeof obj.x !== "string" || typeof obj.y !== "string") return false;
  try {
    return base64UrlDecode(obj.x).length === 32 && base64UrlDecode(obj.y).length === 32;
  } catch {
    return false;
  }
}

export async function importDevicePublicKey(jwk: EcPublicJwk) {
  if (!isValidEcPublicJwk(jwk)) {
    throw new Error("invalid P-256 EC public JWK");
  }
  // jose verifies ES256 signatures and validates curve membership during WebCrypto import.
  return importJWK({ kty: "EC", crv: "P-256", x: jwk.x, y: jwk.y, alg: "ES256" }, "ES256");
}

export async function verifyDeviceJwt(
  token: string,
  publicJwk: EcPublicJwk,
  expectedAud: string,
  expectedSub: string,
  nowSecs = Math.floor(Date.now() / 1000),
): Promise<DeviceJwtClaims> {
  const header = decodeProtectedHeader(token);
  if (header.alg !== "ES256") {
    throw new Error("unsupported device JWT algorithm");
  }
  const key = await importDevicePublicKey(publicJwk);
  const { payload } = await jwtVerify(token, key, {
    algorithms: ["ES256"],
    audience: expectedAud,
    subject: expectedSub,
    currentDate: new Date(nowSecs * 1000),
    clockTolerance: 0,
  });
  if (
    typeof payload.sub !== "string" ||
    typeof payload.aud !== "string" ||
    typeof payload.jti !== "string" ||
    payload.jti.length === 0 ||
    typeof payload.iat !== "number" ||
    typeof payload.exp !== "number"
  ) {
    throw new Error("missing required device JWT claims");
  }
  if (payload.iat > nowSecs + DEVICE_JWT_CLOCK_SKEW_SECS) {
    throw new Error("device JWT iat too far in future");
  }
  if (payload.exp <= nowSecs) {
    throw new Error("device JWT expired");
  }
  const lifetime = payload.exp - payload.iat;
  if (lifetime <= 0 || lifetime > DEVICE_JWT_HARD_MAX_LIFETIME_SECS) {
    throw new Error("device JWT lifetime out of allowed range");
  }
  return {
    sub: payload.sub,
    aud: payload.aud,
    iat: payload.iat,
    exp: payload.exp,
    jti: payload.jti,
  };
}

export async function verifyGrantJws(
  jws: string,
  publicJwk: EcPublicJwk,
  expectedIss: string,
  nowSecs = Math.floor(Date.now() / 1000),
): Promise<GrantClaims> {
  const header = decodeProtectedHeader(jws);
  if (header.alg !== "ES256") {
    throw new Error("unsupported grant JWS algorithm");
  }
  const key = await importDevicePublicKey(publicJwk);
  const { payload } = await compactVerify(jws, key, { algorithms: ["ES256"] });
  const parsed = JSON.parse(DECODER.decode(payload)) as Record<string, unknown>;
  if (
    typeof parsed.iss !== "string" ||
    typeof parsed.gid !== "string" ||
    parsed.gid.length === 0 ||
    typeof parsed.cid !== "string" ||
    parsed.cid.length === 0 ||
    typeof parsed.prof !== "string" ||
    parsed.prof.length === 0 ||
    !Array.isArray(parsed.scp) ||
    !parsed.scp.every((s) => typeof s === "string") ||
    typeof parsed.iat !== "number" ||
    typeof parsed.exp !== "number"
  ) {
    throw new Error("invalid grant claims");
  }
  if (parsed.iss !== expectedIss) {
    throw new Error("grant iss mismatch");
  }
  if (parsed.exp <= nowSecs) {
    throw new Error("grant expired");
  }
  if (parsed.exp <= parsed.iat) {
    throw new Error("grant exp must exceed iat");
  }
  return {
    iss: parsed.iss,
    gid: parsed.gid,
    cid: parsed.cid,
    prof: parsed.prof,
    scp: parsed.scp as string[],
    iat: parsed.iat,
    exp: parsed.exp,
  };
}

export async function signGrantJws(claims: GrantClaims, privateJwk: JWK): Promise<string> {
  const key = await importJWK({ ...privateJwk, alg: "ES256" }, "ES256");
  return new CompactSign(ENCODER.encode(JSON.stringify(claims)))
    .setProtectedHeader({ alg: "ES256", typ: "yadori-grant+jwt" })
    .sign(key);
}

export async function generateRelaySigningKeyPair(): Promise<{ privateJwk: JWK; publicJwk: EcPublicJwk }> {
  const { privateKey, publicKey } = await generateKeyPair("ES256", { extractable: true });
  const privateJwk = await exportJWK(privateKey);
  const pub = await exportJWK(publicKey);
  if (!isValidEcPublicJwk(pub)) {
    throw new Error("generated key is not a P-256 EC public JWK");
  }
  return { privateJwk, publicJwk: pub };
}

export async function signAccessToken(
  claims: Omit<AccessTokenClaims, "iat" | "exp">,
  privateJwk: JWK,
  ttlSecs = 3600,
  nowSecs = Math.floor(Date.now() / 1000),
): Promise<string> {
  const key = await importJWK({ ...privateJwk, alg: "ES256" }, "ES256");
  return new SignJWT({
    client_id: claims.client_id,
    scope: claims.scope,
    prof: claims.prof,
    jws: claims.jws,
  })
    .setProtectedHeader({ alg: "ES256", typ: "JWT" })
    .setIssuer(claims.iss)
    .setSubject(claims.sub)
    .setAudience(claims.aud)
    .setIssuedAt(nowSecs)
    .setExpirationTime(nowSecs + ttlSecs)
    .sign(key);
}

export async function verifyAccessToken(
  token: string,
  publicJwk: EcPublicJwk,
  expectedIss: string,
  expectedAud: string,
  nowSecs = Math.floor(Date.now() / 1000),
): Promise<AccessTokenClaims> {
  const header = decodeProtectedHeader(token);
  if (header.alg !== "ES256") {
    throw new Error("unsupported access token algorithm");
  }
  const key = await importDevicePublicKey(publicJwk);
  const { payload } = await jwtVerify(token, key, {
    algorithms: ["ES256"],
    issuer: expectedIss,
    audience: expectedAud,
    currentDate: new Date(nowSecs * 1000),
    clockTolerance: 0,
  });
  if (
    typeof payload.sub !== "string" ||
    typeof payload.client_id !== "string" ||
    typeof payload.scope !== "string" ||
    typeof payload.prof !== "string" ||
    typeof payload.jws !== "string" ||
    typeof payload.iat !== "number" ||
    typeof payload.exp !== "number"
  ) {
    throw new Error("invalid access token claims");
  }
  return {
    sub: payload.sub,
    aud: expectedAud,
    iss: expectedIss,
    client_id: payload.client_id,
    scope: payload.scope,
    prof: payload.prof,
    jws: payload.jws,
    iat: payload.iat,
    exp: payload.exp,
  };
}
