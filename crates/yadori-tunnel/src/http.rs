use serde::{Deserialize, Serialize};
use ulid::Ulid;
use url::Url;
use yadori_proto::{
    DEVICE_JWT_MAX_TTL_SECS, DeviceJwtClaims, EcPublicJwk, sec1_to_ec_jwk, sign_device_jwt,
};

use crate::TunnelError;

#[derive(Debug, Serialize)]
struct RegisterDeviceRequest<'a> {
    public_key: EcPublicJwk,
    #[serde(skip_serializing_if = "Option::is_none")]
    fcm_token: Option<&'a str>,
    app_version: &'a str,
}

#[derive(Debug, Deserialize)]
struct RegisterDeviceResponse {
    device_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApnsEnvironment {
    Production,
    Sandbox,
}

impl ApnsEnvironment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Sandbox => "sandbox",
        }
    }
}

#[derive(Debug, Serialize)]
struct UpdatePushRequest<'a> {
    fcm_token: &'a str,
}

#[derive(Debug, Serialize)]
struct UpdateApnsPushRequest<'a> {
    apns_token: &'a str,
    apns_environment: ApnsEnvironment,
}

/// Normalizes a relay URL to its canonical origin string (e.g. `https://relay.example.com`).
pub fn relay_origin(relay_url: &str) -> Result<String, TunnelError> {
    let url = Url::parse(relay_url).map_err(|e| TunnelError::InvalidUrl(e.to_string()))?;
    match url.scheme() {
        "http" | "https" => Ok(url.origin().ascii_serialization()),
        other => Err(TunnelError::InvalidUrl(format!(
            "unsupported relay scheme '{other}', expected http or https"
        ))),
    }
}

/// Builds the WebSocket tunnel endpoint URL (`wss://...` for `https://`, `ws://...` for `http://`).
pub fn tunnel_ws_url(relay_url: &str, device_id: &str) -> Result<String, TunnelError> {
    let mut url = Url::parse(relay_url).map_err(|e| TunnelError::InvalidUrl(e.to_string()))?;
    let ws_scheme = match url.scheme() {
        "https" => "wss",
        "http" => "ws",
        other => {
            return Err(TunnelError::InvalidUrl(format!(
                "unsupported relay scheme '{other}', expected http or https"
            )));
        }
    };
    url.set_scheme(ws_scheme)
        .map_err(|_| TunnelError::InvalidUrl("failed to switch scheme to ws/wss".into()))?;
    url.set_query(None);
    url.set_fragment(None);
    {
        let mut segs = url
            .path_segments_mut()
            .map_err(|_| TunnelError::InvalidUrl("relay URL cannot be a base".into()))?;
        segs.pop_if_empty();
        segs.push("v1");
        segs.push("devices");
        segs.push(device_id);
        segs.push("tunnel");
    }
    Ok(url.to_string())
}

/// Builds an ES256-signed short-lived device JWT (`exp = now + 60s`).
pub fn build_device_jwt<F>(
    device_id: &str,
    relay_url: &str,
    now_secs: i64,
    signer: F,
) -> Result<String, TunnelError>
where
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    let aud = relay_origin(relay_url)?;
    let claims = DeviceJwtClaims {
        sub: device_id.to_string(),
        aud,
        iat: now_secs,
        exp: now_secs.saturating_add(DEVICE_JWT_MAX_TTL_SECS),
        jti: Ulid::generate().to_string(),
    };
    Ok(sign_device_jwt(&claims, signer)?)
}

fn build_http_client() -> Result<reqwest::Client, TunnelError> {
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| TunnelError::Http(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .build()
        .map_err(|e| TunnelError::Http(e.to_string()))
}

/// Registers a device with the relay via `POST /v1/devices` and returns its `device_id`.
pub async fn register_device(
    relay_url: &str,
    public_key_sec1: &[u8],
    fcm_token: Option<&str>,
    app_version: &str,
) -> Result<String, TunnelError> {
    let origin = relay_origin(relay_url)?;
    let endpoint = format!("{origin}/v1/devices");
    let public_key = sec1_to_ec_jwk(public_key_sec1)?;
    let client = build_http_client()?;
    let res = client
        .post(&endpoint)
        .json(&RegisterDeviceRequest {
            public_key,
            fcm_token,
            app_version,
        })
        .send()
        .await
        .map_err(|e| TunnelError::Http(e.to_string()))?;
    if !res.status().is_success() {
        return Err(TunnelError::Http(format!(
            "register_device failed with status {}",
            res.status()
        )));
    }
    let body: RegisterDeviceResponse = res
        .json()
        .await
        .map_err(|e| TunnelError::Http(e.to_string()))?;
    Ok(body.device_id)
}

/// Updates the device's FCM token via `PUT /v1/devices/{id}/push` authenticated with a device JWT.
pub async fn update_push_token<F>(
    relay_url: &str,
    device_id: &str,
    fcm_token: &str,
    now_secs: i64,
    signer: F,
) -> Result<(), TunnelError>
where
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    let origin = relay_origin(relay_url)?;
    let jwt = build_device_jwt(device_id, relay_url, now_secs, signer)?;
    let endpoint = format!("{origin}/v1/devices/{device_id}/push");
    let client = build_http_client()?;
    let res = client
        .put(&endpoint)
        .bearer_auth(jwt)
        .json(&UpdatePushRequest { fcm_token })
        .send()
        .await
        .map_err(|e| TunnelError::Http(e.to_string()))?;
    if !res.status().is_success() {
        return Err(TunnelError::Http(format!(
            "update_push_token failed with status {}",
            res.status()
        )));
    }
    Ok(())
}

/// Updates the device's APNs token and environment via `PUT /v1/devices/{id}/push`
/// authenticated with a device JWT.
pub async fn update_apns_push_token<F>(
    relay_url: &str,
    device_id: &str,
    apns_token: &str,
    environment: ApnsEnvironment,
    now_secs: i64,
    signer: F,
) -> Result<(), TunnelError>
where
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    let origin = relay_origin(relay_url)?;
    let jwt = build_device_jwt(device_id, relay_url, now_secs, signer)?;
    let endpoint = format!("{origin}/v1/devices/{device_id}/push");
    let client = build_http_client()?;
    let res = client
        .put(&endpoint)
        .bearer_auth(jwt)
        .json(&UpdateApnsPushRequest {
            apns_token,
            apns_environment: environment,
        })
        .send()
        .await
        .map_err(|e| TunnelError::Http(e.to_string()))?;
    if !res.status().is_success() {
        return Err(TunnelError::Http(format!(
            "update_apns_push_token failed with status {}",
            res.status()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apns_environment_and_request_serialize_lowercase() {
        assert_eq!(ApnsEnvironment::Production.as_str(), "production");
        assert_eq!(ApnsEnvironment::Sandbox.as_str(), "sandbox");
        let json = serde_json::to_value(UpdateApnsPushRequest {
            apns_token: "abcd1234",
            apns_environment: ApnsEnvironment::Sandbox,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "apns_token": "abcd1234",
                "apns_environment": "sandbox"
            })
        );
        let prod_json = serde_json::to_value(UpdateApnsPushRequest {
            apns_token: "abcd1234",
            apns_environment: ApnsEnvironment::Production,
        })
        .unwrap();
        assert_eq!(prod_json["apns_environment"], "production");
    }
}
