# Yadori Relay (Self-Hosting Guide)

Cloudflare Workers + Durable Objects (SQLite) relay for Yadori MCP hosting.

## Security guarantees

- **Zero payload retention**: Tool arguments and tool responses (`req` / `res` / `evt` bodies) are forwarded strictly in memory and never persisted to SQLite or written to logs.
- **Device-signed grants**: The relay issues OAuth 2.1 access tokens only after verifying the device's ES256 Grant JWS. Devices verify the grant signature, expiration, revocation state, and client/profile binding on every forwarded request.
- **Push wake without persistent connections**: When a device tunnel is offline, the relay sends a high-priority FCM HTTP v1 data message (`{ t: "wake", rid }`) for Android devices, or a direct APNs HTTP/2 wake push (`background` for `tools/call`, localized `alert` without sensitive payload for `consent_req`) for iOS devices, and waits up to 15 seconds (`WAKE_TIMEOUT_MS`).

## Prerequisites

- Node.js 24+
- Cloudflare account (Workers + Durable Objects SQLite)
- Firebase project with FCM HTTP v1 API enabled (service account JSON)

## Local development

```bash
cd relay
npm ci
npx wrangler dev --local --port 8787
```

In local dev, the relay generates and persists an ES256 signing key inside its `__global__` Durable Object. For local E2E testing without Firebase, set `FCM_MOCK_MODE=true` or `WAKE_WEBHOOK_URL=http://127.0.0.1:<port>/wake`.

## Deploying (`staging` / `production`)

1. Configure secrets for your target environment:

```bash
npx wrangler secret put RELAY_SIGNING_KEY_JWK --env staging
npx wrangler secret put FCM_PROJECT_ID --env staging
npx wrangler secret put FCM_CLIENT_EMAIL --env staging
npx wrangler secret put FCM_PRIVATE_KEY --env staging
```

   Generate `RELAY_SIGNING_KEY_JWK` as a P-256 EC private JWK (JSON string):

```bash
node -e '
const { subtle } = globalThis.crypto;
const kp = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
console.log(JSON.stringify(await subtle.exportKey("jwk", kp.privateKey)));
' --input-type=module
```

2. Optionally set `RELAY_ORIGIN` in `[env.production.vars]` (recommended when using a custom domain).

3. Verify config and deploy:

```bash
npm run typecheck
npm test
npx wrangler deploy --dry-run --env staging
npx wrangler deploy --env staging
```

### Cloudflare Workers Git Integration (recommended for `production`)

For `yadori-relay-prod` (`https://yadori.kurosiko.com`), connect the GitHub repository in **Cloudflare Dashboard → Workers & Pages → `yadori-relay-prod` → Settings → Builds** so pushes to `main` automatically deploy without storing `CLOUDFLARE_API_TOKEN` in GitHub Actions:

| Setting | Value |
|---|---|
| Repository | `kurosiko/yadori` |
| Production branch | `main` |
| Root directory | `relay` |
| Build command | `npm ci` |
| Deploy command | `npx --no-install wrangler deploy --env production` |
| Watch paths | `relay/*` |

## Environment variables

| Variable | Default | Description |
|---|---|---|
| `RELAY_SIGNING_KEY_JWK` | auto-generated (dev only) | ES256 private JWK used to sign OAuth access tokens |
| `RELAY_ORIGIN` | request origin | Canonical issuer URL (e.g. `https://relay.example.com`) |
| `FCM_PROJECT_ID` | unset | Firebase project ID for FCM HTTP v1 |
| `FCM_CLIENT_EMAIL` | unset | Service account email |
| `FCM_PRIVATE_KEY` | unset | Service account PKCS#8 PEM private key |
| `APNS_TEAM_ID` | unset | Apple Developer Team ID for direct APNs HTTP/2 wake (iOS) |
| `APNS_KEY_ID` | unset | APNs Auth Key (`.p8`) 10-character Key ID |
| `APNS_PRIVATE_KEY` | unset | APNs Auth Key PKCS#8 PEM private key (ES256) |
| `APNS_BUNDLE_ID` | unset | iOS bundle ID (`apns-topic`, e.g. `io.github.kurosiko.yadori`) |
| `APNS_MOCK_MODE` | `false` | Set `true` to mock APNs pushes in local/staging tests |
| `WAKE_TIMEOUT_MS` | `15000` | Max wait for device tunnel after wake push |
| `CALL_TIMEOUT_MS` | `90000` | Max wait for tool execution response |
| `REGISTER_RATE_LIMIT_MAX` | `10` | Device registrations per IP per 60 seconds |
| `CONSENT_RATE_LIMIT_MAX` | `10` | Consent requests per device per hour |
| `CALL_RATE_LIMIT_MAX` | `60` | Tool calls per `(device, client)` per 60 seconds |
| `ALLOW_CUSTOM_HTTPS_REDIRECTS` | `false` | Allow DCR redirects outside the built-in provider allowlist |
| `UNSAFE_DISABLE_RELAY_GRANT_CHECK` | `false` | **Test-only** flag to verify device-side grant revocation enforcement |
