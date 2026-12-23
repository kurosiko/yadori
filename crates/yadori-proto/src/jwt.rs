use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::PublicKey;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ProtoError;

pub const DEVICE_JWT_MAX_TTL_SECS: i64 = 60;
pub const DEVICE_JWT_CLOCK_SKEW_SECS: i64 = 30;
pub const DEVICE_JWT_HARD_MAX_LIFETIME_SECS: i64 = 120;
pub const GRANT_DEFAULT_TTL_SECS: i64 = 90 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcPublicJwk {
    pub kty: String,
    pub crv: String,
    pub x: String,
    pub y: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceJwtClaims {
    pub sub: String,
    pub aud: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantClaims {
    pub iss: String,
    pub gid: String,
    pub cid: String,
    pub prof: String,
    pub scp: Vec<String>,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JwsHeader {
    alg: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    typ: Option<String>,
}

/// Converts a SEC1-encoded P-256 public key (compressed or uncompressed) into an EC JWK.
pub fn sec1_to_ec_jwk(sec1: &[u8]) -> Result<EcPublicJwk, ProtoError> {
    let vk = VerifyingKey::from_sec1_bytes(sec1)
        .map_err(|e| ProtoError::InvalidKey(format!("invalid P-256 SEC1 key: {e}")))?;
    let point = vk.to_sec1_point(false);
    let x = point
        .x()
        .ok_or_else(|| ProtoError::InvalidKey("missing P-256 X coordinate".into()))?;
    let y = point
        .y()
        .ok_or_else(|| ProtoError::InvalidKey("missing P-256 Y coordinate".into()))?;
    Ok(EcPublicJwk {
        kty: "EC".into(),
        crv: "P-256".into(),
        x: URL_SAFE_NO_PAD.encode(x),
        y: URL_SAFE_NO_PAD.encode(y),
    })
}

/// Converts a P-256 EC JWK into an uncompressed 65-byte SEC1 public key (`0x04 || X || Y`).
pub fn ec_jwk_to_sec1(jwk: &EcPublicJwk) -> Result<Vec<u8>, ProtoError> {
    if jwk.kty != "EC" || jwk.crv != "P-256" {
        return Err(ProtoError::InvalidKey(format!(
            "expected EC/P-256 JWK, got {}/{}",
            jwk.kty, jwk.crv
        )));
    }
    let x = URL_SAFE_NO_PAD
        .decode(jwk.x.as_bytes())
        .map_err(|e| ProtoError::InvalidKey(format!("invalid JWK x: {e}")))?;
    let y = URL_SAFE_NO_PAD
        .decode(jwk.y.as_bytes())
        .map_err(|e| ProtoError::InvalidKey(format!("invalid JWK y: {e}")))?;
    if x.len() != 32 || y.len() != 32 {
        return Err(ProtoError::InvalidKey(
            "P-256 JWK coordinates must each be 32 bytes".into(),
        ));
    }
    let mut sec1 = Vec::with_capacity(65);
    sec1.push(0x04);
    sec1.extend_from_slice(&x);
    sec1.extend_from_slice(&y);
    PublicKey::from_sec1_bytes(&sec1).map_err(|e| {
        ProtoError::InvalidKey(format!(
            "JWK coordinates do not form a valid P-256 point: {e}"
        ))
    })?;
    Ok(sec1)
}

/// Normalizes an ES256 signature from either raw 64-byte `r || s` or ASN.1 DER into raw 64-byte `r || s`.
pub fn normalize_es256_signature(sig: &[u8]) -> Result<[u8; 64], ProtoError> {
    let parsed = if sig.len() == 64 {
        Signature::from_slice(sig)
            .map_err(|e| ProtoError::InvalidSignature(format!("invalid raw ES256 sig: {e}")))?
    } else {
        Signature::from_der(sig)
            .map_err(|e| ProtoError::InvalidSignature(format!("invalid DER ES256 sig: {e}")))?
    };
    let bytes = parsed.to_bytes();
    bytes
        .as_slice()
        .try_into()
        .map_err(|_| ProtoError::InvalidSignature("unexpected signature length".into()))
}

/// Signs claims as a compact JWS (`ES256`) using a platform-provided signing callback.
pub fn sign_jws_with<T, F>(typ: Option<&str>, claims: &T, signer: F) -> Result<String, ProtoError>
where
    T: Serialize,
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    let header = JwsHeader {
        alg: "ES256".into(),
        typ: typ.map(str::to_string),
    };
    let header_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header)?);
    let payload_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?);
    let signing_input = format!("{header_b64}.{payload_b64}");
    let raw_sig = signer(signing_input.as_bytes()).map_err(ProtoError::SigningFailed)?;
    let normalized = normalize_es256_signature(&raw_sig)?;
    let sig_b64 = URL_SAFE_NO_PAD.encode(normalized);
    Ok(format!("{signing_input}.{sig_b64}"))
}

/// Verifies a compact JWS signed with `ES256` against a SEC1 P-256 public key and decodes claims.
pub fn verify_jws<T: DeserializeOwned>(jws: &str, pubkey_sec1: &[u8]) -> Result<T, ProtoError> {
    let mut parts = jws.split('.');
    let header_b64 = parts
        .next()
        .ok_or_else(|| ProtoError::InvalidJws("missing JWS header".into()))?;
    let payload_b64 = parts
        .next()
        .ok_or_else(|| ProtoError::InvalidJws("missing JWS payload".into()))?;
    let sig_b64 = parts
        .next()
        .ok_or_else(|| ProtoError::InvalidJws("missing JWS signature".into()))?;
    if parts.next().is_some() {
        return Err(ProtoError::InvalidJws(
            "unexpected extra JWS segment".into(),
        ));
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_b64.as_bytes())
        .map_err(|e| ProtoError::InvalidJws(format!("invalid header base64url: {e}")))?;
    let header: JwsHeader = serde_json::from_slice(&header_bytes)
        .map_err(|e| ProtoError::InvalidJws(format!("invalid header JSON: {e}")))?;
    if header.alg != "ES256" {
        return Err(ProtoError::InvalidJws(format!(
            "unsupported JWS alg '{}', expected ES256",
            header.alg
        )));
    }

    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64.as_bytes())
        .map_err(|e| ProtoError::InvalidJws(format!("invalid signature base64url: {e}")))?;
    if sig_bytes.len() != 64 {
        return Err(ProtoError::InvalidSignature(
            "ES256 JWS signature must be 64 bytes raw r||s".into(),
        ));
    }
    let sig = Signature::from_slice(&sig_bytes)
        .map_err(|e| ProtoError::InvalidSignature(format!("invalid ES256 signature: {e}")))?;
    let vk = VerifyingKey::from_sec1_bytes(pubkey_sec1)
        .map_err(|e| ProtoError::InvalidKey(format!("invalid P-256 SEC1 key: {e}")))?;

    let signing_input = format!("{header_b64}.{payload_b64}");
    vk.verify(signing_input.as_bytes(), &sig)
        .map_err(|_| ProtoError::InvalidSignature("ES256 verification failed".into()))?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64.as_bytes())
        .map_err(|e| ProtoError::InvalidJws(format!("invalid payload base64url: {e}")))?;
    let claims: T = serde_json::from_slice(&payload_bytes)
        .map_err(|e| ProtoError::InvalidJws(format!("invalid claims JSON: {e}")))?;
    Ok(claims)
}

pub fn sign_device_jwt<F>(claims: &DeviceJwtClaims, signer: F) -> Result<String, ProtoError>
where
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    sign_jws_with(Some("JWT"), claims, signer)
}

pub fn verify_device_jwt(
    jws: &str,
    pubkey_sec1: &[u8],
    expected_aud: &str,
    now: i64,
) -> Result<DeviceJwtClaims, ProtoError> {
    let claims: DeviceJwtClaims = verify_jws(jws, pubkey_sec1)?;
    if claims.sub.is_empty() || claims.jti.is_empty() {
        return Err(ProtoError::InvalidClaims(
            "device JWT requires non-empty sub and jti".into(),
        ));
    }
    if claims.aud != expected_aud {
        return Err(ProtoError::InvalidClaims(format!(
            "device JWT aud mismatch: expected '{expected_aud}', got '{}'",
            claims.aud
        )));
    }
    if claims.iat > now + DEVICE_JWT_CLOCK_SKEW_SECS {
        return Err(ProtoError::InvalidClaims(
            "device JWT iat is too far in the future".into(),
        ));
    }
    if claims.exp <= now {
        return Err(ProtoError::Expired);
    }
    let lifetime = claims.exp - claims.iat;
    if lifetime <= 0 || lifetime > DEVICE_JWT_HARD_MAX_LIFETIME_SECS {
        return Err(ProtoError::InvalidClaims(format!(
            "device JWT lifetime {lifetime}s out of allowed range (1..={DEVICE_JWT_HARD_MAX_LIFETIME_SECS})"
        )));
    }
    Ok(claims)
}

pub fn sign_grant_jws<F>(claims: &GrantClaims, signer: F) -> Result<String, ProtoError>
where
    F: FnOnce(&[u8]) -> Result<Vec<u8>, String>,
{
    sign_jws_with(Some("yadori-grant+jwt"), claims, signer)
}

pub fn verify_grant_jws(
    jws: &str,
    pubkey_sec1: &[u8],
    expected_iss: &str,
    now: i64,
) -> Result<GrantClaims, ProtoError> {
    let claims: GrantClaims = verify_jws(jws, pubkey_sec1)?;
    if claims.iss != expected_iss {
        return Err(ProtoError::InvalidClaims(format!(
            "grant iss mismatch: expected '{expected_iss}', got '{}'",
            claims.iss
        )));
    }
    if claims.gid.is_empty() || claims.cid.is_empty() || claims.prof.is_empty() {
        return Err(ProtoError::InvalidClaims(
            "grant requires non-empty gid, cid, and prof".into(),
        ));
    }
    if claims.exp <= now {
        return Err(ProtoError::Expired);
    }
    if claims.exp <= claims.iat {
        return Err(ProtoError::InvalidClaims(
            "grant exp must be greater than iat".into(),
        ));
    }
    Ok(claims)
}
