pub mod client;
pub mod http;

use thiserror::Error;

pub use client::{
    BoxFuture, TunnelConfig, TunnelHandle, TunnelHandler, TunnelSender, TunnelState,
    backoff_delay_ms, start_tunnel,
};
pub use http::{
    ApnsEnvironment, build_device_jwt, register_device, relay_origin, tunnel_ws_url,
    update_apns_push_token, update_push_token,
};

#[derive(Debug, Error)]
pub enum TunnelError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("protocol error: {0}")]
    Proto(#[from] yadori_proto::ProtoError),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("connect error: {0}")]
    Connect(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("tunnel closed: {0}")]
    Closed(String),
}
