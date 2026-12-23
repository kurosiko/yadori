use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ProtoError;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const PING_FRAME_TEXT: &str = r#"{"v":1,"t":"ping"}"#;
pub const PONG_FRAME_TEXT: &str = r#"{"v":1,"t":"pong"}"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientRef {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentClient {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub redirect_host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FrameBody {
    Req {
        id: String,
        sid: String,
        proto: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        client: ClientRef,
        grant: String,
        body: Value,
    },
    Evt {
        id: String,
        body: Value,
    },
    Res {
        id: String,
        body: Value,
    },
    Cancel {
        id: String,
        reason: String,
    },
    Catalog {
        profile: String,
        etag: String,
        tools: Vec<Value>,
    },
    Notify {
        profile: String,
        body: Value,
    },
    ConsentReq {
        cid: String,
        client: ConsentClient,
        profile: String,
        scopes: Vec<String>,
        match_code: String,
        expires_at: i64,
    },
    ConsentRes {
        cid: String,
        approved: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        grant: Option<String>,
    },
    Revoke {
        grant_id: String,
    },
    Ping {
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Pong {
        #[serde(skip_serializing_if = "Option::is_none")]
        ts: Option<i64>,
    },
    Bye {
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        retry_after_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub v: u32,
    #[serde(flatten)]
    pub body: FrameBody,
}

impl Frame {
    pub fn new(body: FrameBody) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            body,
        }
    }

    pub fn ping(ts: Option<i64>) -> Self {
        Self::new(FrameBody::Ping { ts })
    }

    pub fn pong(ts: Option<i64>) -> Self {
        Self::new(FrameBody::Pong { ts })
    }

    pub fn frame_type(&self) -> &'static str {
        match &self.body {
            FrameBody::Req { .. } => "req",
            FrameBody::Evt { .. } => "evt",
            FrameBody::Res { .. } => "res",
            FrameBody::Cancel { .. } => "cancel",
            FrameBody::Catalog { .. } => "catalog",
            FrameBody::Notify { .. } => "notify",
            FrameBody::ConsentReq { .. } => "consent_req",
            FrameBody::ConsentRes { .. } => "consent_res",
            FrameBody::Revoke { .. } => "revoke",
            FrameBody::Ping { .. } => "ping",
            FrameBody::Pong { .. } => "pong",
            FrameBody::Bye { .. } => "bye",
        }
    }

    pub fn request_id(&self) -> Option<&str> {
        match &self.body {
            FrameBody::Req { id, .. }
            | FrameBody::Evt { id, .. }
            | FrameBody::Res { id, .. }
            | FrameBody::Cancel { id, .. } => Some(id.as_str()),
            FrameBody::ConsentReq { cid, .. } | FrameBody::ConsentRes { cid, .. } => {
                Some(cid.as_str())
            }
            _ => None,
        }
    }
}

/// Parses a protocol v1 JSON frame, enforcing the 1 MiB limit and `v == 1`.
/// Unknown fields are ignored for forward compatibility.
pub fn parse_frame(raw: &str) -> Result<Frame, ProtoError> {
    if raw.len() > MAX_FRAME_BYTES {
        return Err(ProtoError::FrameTooLarge {
            size: raw.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let value: Value = serde_json::from_str(raw)?;
    let obj = value
        .as_object()
        .ok_or_else(|| ProtoError::InvalidFrame("frame must be a JSON object".into()))?;
    let v = obj
        .get("v")
        .and_then(Value::as_u64)
        .ok_or(ProtoError::UnsupportedVersion(None))?;
    if v != u64::from(PROTOCOL_VERSION) {
        return Err(ProtoError::UnsupportedVersion(Some(v)));
    }
    if !obj.get("t").is_some_and(Value::is_string) {
        return Err(ProtoError::InvalidFrame("missing string field 't'".into()));
    }
    let body: FrameBody = serde_json::from_value(value)?;
    Ok(Frame {
        v: PROTOCOL_VERSION,
        body,
    })
}

/// Encodes a protocol v1 frame with `"v": 1` emitted first and enforces the 1 MiB limit.
/// `Frame::ping(None)` and `Frame::pong(None)` serialize to exact `PING_FRAME_TEXT` / `PONG_FRAME_TEXT`.
pub fn encode_frame(frame: &Frame) -> Result<String, ProtoError> {
    if frame.v != PROTOCOL_VERSION {
        return Err(ProtoError::UnsupportedVersion(Some(u64::from(frame.v))));
    }
    let encoded = serde_json::to_string(frame)?;
    if encoded.len() > MAX_FRAME_BYTES {
        return Err(ProtoError::FrameTooLarge {
            size: encoded.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    Ok(encoded)
}
