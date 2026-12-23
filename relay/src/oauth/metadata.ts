export function authorizationServerMetadata(origin: string) {
  return {
    issuer: origin,
    authorization_endpoint: `${origin}/authorize`,
    token_endpoint: `${origin}/token`,
    registration_endpoint: `${origin}/register`,
    response_types_supported: ["code"],
    grant_types_supported: ["authorization_code", "refresh_token"],
    code_challenge_methods_supported: ["S256"],
    token_endpoint_auth_methods_supported: ["none", "private_key_jwt"],
    scopes_supported: ["tools:read", "tools:write"],
    client_id_metadata_document_supported: true,
    authorization_response_iss_parameter_supported: true,
  };
}

export function protectedResourceMetadata(origin: string, deviceId: string, profile: string) {
  const resource = `${origin}/d/${encodeURIComponent(deviceId)}/p/${encodeURIComponent(profile)}/mcp`;
  return {
    resource,
    authorization_servers: [origin],
    scopes_supported: ["tools:read", "tools:write"],
    bearer_methods_supported: ["header"],
  };
}

export function parseResourceUrl(
  resource: string,
  expectedOrigin: string,
): { deviceId: string; profile: string; canonicalUrl: string } | null {
  let url: URL;
  try {
    url = new URL(resource);
  } catch {
    return null;
  }
  if (url.origin !== expectedOrigin || url.search || url.hash) {
    return null;
  }
  const match = /^\/d\/([^/]+)\/p\/([^/]+)\/mcp$/.exec(url.pathname);
  if (!match) return null;
  const deviceId = decodeURIComponent(match[1]!);
  const profile = decodeURIComponent(match[2]!);
  if (!deviceId || !profile) return null;
  return {
    deviceId,
    profile,
    canonicalUrl: `${expectedOrigin}/d/${encodeURIComponent(deviceId)}/p/${encodeURIComponent(profile)}/mcp`,
  };
}
