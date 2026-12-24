pub mod frame;
pub mod jwt;
pub mod ts_gen;

use thiserror::Error;

pub use frame::{
    ClientRef, ConsentClient, Frame, FrameBody, MAX_FRAME_BYTES, PING_FRAME_TEXT, PONG_FRAME_TEXT,
    PROTOCOL_VERSION, encode_frame, parse_frame,
};
pub use jwt::{
    DEVICE_JWT_CLOCK_SKEW_SECS, DEVICE_JWT_HARD_MAX_LIFETIME_SECS, DEVICE_JWT_MAX_TTL_SECS,
    DeviceJwtClaims, EcPublicJwk, GRANT_DEFAULT_TTL_SECS, GrantClaims, ec_jwk_to_sec1,
    normalize_es256_signature, sec1_to_ec_jwk, sign_device_jwt, sign_grant_jws, sign_jws_with,
    verify_device_jwt, verify_grant_jws, verify_jws,
};
pub use ts_gen::generate_ts_types;

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("frame exceeds limit: {size} > {max} bytes")]
    FrameTooLarge { size: usize, max: usize },
    #[error("unsupported protocol version: {0:?}")]
    UnsupportedVersion(Option<u64>),
    #[error("invalid frame: {0}")]
    InvalidFrame(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid key: {0}")]
    InvalidKey(String),
    #[error("invalid JWS: {0}")]
    InvalidJws(String),
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
    #[error("signing failed: {0}")]
    SigningFailed(String),
    #[error("invalid claims: {0}")]
    InvalidClaims(String),
    #[error("token expired")]
    Expired,
}
