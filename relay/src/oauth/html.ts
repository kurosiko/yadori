function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

export interface AuthorizePageParams {
  consentId: string;
  deviceId: string;
  clientId: string;
  clientName?: string;
  redirectHost: string;
  profile: string;
  scopes: string[];
  matchCode: string;
  expiresAt: number;
}

export function renderAuthorizePage(p: AuthorizePageParams): Response {
  const displayName = p.clientName ? `${p.clientName} (${p.clientId})` : p.clientId;
  const waitUrl = `/authorize/wait?cid=${encodeURIComponent(p.consentId)}&device_id=${encodeURIComponent(p.deviceId)}`;
  const html = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>Yadori Authorization</title>
  <style>
    body { font-family: system-ui, sans-serif; max-width: 34rem; margin: 3rem auto; padding: 0 1.25rem; color: #111827; background: #f9fafb; }
    .card { background: #fff; border: 1px solid #e5e7eb; border-radius: 12px; padding: 1.5rem; box-shadow: 0 1px 3px rgba(0,0,0,.05); }
    .code { font-size: 2.75rem; font-weight: 700; letter-spacing: .2em; text-align: center; background: #eef2ff; color: #1e3a8a; border-radius: 8px; padding: .75rem; margin: 1rem 0; }
    dl { display: grid; grid-template-columns: auto 1fr; gap: .4rem .8rem; font-size: .9rem; }
    dt { color: #6b7280; }
    dd { margin: 0; word-break: break-all; }
    .status { margin-top: 1rem; font-size: .95rem; color: #374151; text-align: center; }
  </style>
</head>
<body>
  <div class="card">
    <h1>Approve on your device</h1>
    <p>Confirm this verification code matches the request shown on your Yadori device:</p>
    <div class="code" data-match-code="${escapeHtml(p.matchCode)}">${escapeHtml(p.matchCode)}</div>
    <dl>
      <dt>Client</dt><dd>${escapeHtml(displayName)}</dd>
      <dt>Redirect host</dt><dd>${escapeHtml(p.redirectHost)}</dd>
      <dt>Profile</dt><dd>${escapeHtml(p.profile)}</dd>
      <dt>Scopes</dt><dd>${escapeHtml(p.scopes.join(" "))}</dd>
    </dl>
    <p class="status" id="status">Waiting for approval on your device...</p>
  </div>
  <script>
    (async function poll() {
      const waitUrl = ${JSON.stringify(waitUrl)};
      while (true) {
        try {
          const res = await fetch(waitUrl, { credentials: "omit", headers: { Accept: "application/json" } });
          if (res.status === 200) {
            const data = await res.json();
            if (data.status === "pending") continue;
            if (data.redirect_to) { window.location.assign(data.redirect_to); return; }
            document.getElementById("status").textContent = data.error || "Authorization ended.";
            return;
          }
          document.getElementById("status").textContent = "Authorization request expired or failed.";
          return;
        } catch {
          document.getElementById("status").textContent = "Connection error while waiting for approval.";
          return;
        }
      }
    })();
  </script>
</body>
</html>`;

  return new Response(html, {
    status: 200,
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
      "X-Frame-Options": "DENY",
      "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'",
    },
  });
}
