use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rmcp::model::{ErrorCode as RmcpErrorCode, ProtocolVersion};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// MCP protocol versions supported by Yadori (§7.5).
pub const SUPPORTED_PROTOCOL_VERSIONS: &[ProtocolVersion] =
    &[ProtocolVersion::V_2025_11_25, ProtocolVersion::V_2025_06_18];
pub const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";

/// JSON-RPC 2.0 error codes (sourced from `rmcp::model::ErrorCode`).
pub const JSONRPC_PARSE_ERROR: i64 = RmcpErrorCode::PARSE_ERROR.0 as i64;
pub const JSONRPC_INVALID_REQUEST: i64 = RmcpErrorCode::INVALID_REQUEST.0 as i64;
pub const JSONRPC_METHOD_NOT_FOUND: i64 = RmcpErrorCode::METHOD_NOT_FOUND.0 as i64;
pub const JSONRPC_INVALID_PARAMS: i64 = RmcpErrorCode::INVALID_PARAMS.0 as i64;
pub const JSONRPC_INTERNAL_ERROR: i64 = RmcpErrorCode::INTERNAL_ERROR.0 as i64;

/// Application error codes from Appendix A of the implementation plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppErrorCode {
    DeviceOffline,
    PolicyDenied,
    ApprovalTimeout,
    ApprovalRejected,
    GrantInvalid,
    PluginDisabled,
    PluginNotConfigured,
    Timeout,
    MemoryLimit,
    OutputTooLarge,
    EgressDenied,
    Busy,
    RateLimited,
    Internal,
}

impl AppErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeviceOffline => "device_offline",
            Self::PolicyDenied => "policy_denied",
            Self::ApprovalTimeout => "approval_timeout",
            Self::ApprovalRejected => "approval_rejected",
            Self::GrantInvalid => "grant_invalid",
            Self::PluginDisabled => "plugin_disabled",
            Self::PluginNotConfigured => "plugin_not_configured",
            Self::Timeout => "timeout",
            Self::MemoryLimit => "memory_limit",
            Self::OutputTooLarge => "output_too_large",
            Self::EgressDenied => "egress_denied",
            Self::Busy => "busy",
            Self::RateLimited => "rate_limited",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicTool {
    /// External MCP tool name: `{plugin_id}__{tool_name}` (<= 64 chars).
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub input_schema: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub annotations: PublicToolAnnotations,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub tools: Vec<PublicTool>,
    pub etag: String,
}

impl Catalog {
    pub fn from_tools(mut tools: Vec<PublicTool>) -> Self {
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        let canonical = serde_json::to_vec(&tools).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(&canonical);
        let etag = hex::encode(hasher.finalize());
        Self { tools, etag }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    Json(String),
    Image { mime: String, data: Vec<u8> },
    ResourceLink { uri: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallOutcome {
    pub content: Vec<ToolContent>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

impl ToolCallOutcome {
    pub fn to_mcp_json(&self) -> Value {
        let content: Vec<Value> = self
            .content
            .iter()
            .map(|c| match c {
                ToolContent::Text(text) => json!({ "type": "text", "text": text }),
                ToolContent::Json(text) => json!({ "type": "text", "text": text }),
                ToolContent::Image { mime, data } => json!({
                    "type": "image",
                    "mimeType": mime,
                    "data": BASE64.encode(data),
                }),
                ToolContent::ResourceLink { uri, name } => json!({
                    "type": "resource_link",
                    "uri": uri,
                    "name": name,
                }),
            })
            .collect();
        let mut obj = json!({
            "content": content,
            "isError": self.is_error,
        });
        if let Some(ref structured) = self.structured {
            obj["structuredContent"] = structured.clone();
        }
        obj
    }
}

/// Builds an MCP `CallToolResult` with `isError: true` and `structuredContent.error.code`.
pub fn tool_error_result(code: AppErrorCode, message: impl Into<String>) -> Value {
    let msg = message.into();
    json!({
        "content": [{ "type": "text", "text": msg }],
        "structuredContent": {
            "error": {
                "code": code.as_str(),
                "message": msg,
            }
        },
        "isError": true,
    })
}

pub fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

pub fn jsonrpc_error(
    id: Value,
    code: i64,
    message: impl Into<String>,
    data: Option<Value>,
) -> Value {
    let mut err = json!({
        "code": code,
        "message": message.into(),
    });
    if let Some(d) = data {
        err["data"] = d;
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": err,
    })
}

pub fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    if let Some(req) = requested {
        for supported in SUPPORTED_PROTOCOL_VERSIONS {
            if req == supported.as_str() {
                if *supported == ProtocolVersion::V_2025_11_25 {
                    return "2025-11-25";
                }
                if *supported == ProtocolVersion::V_2025_06_18 {
                    return "2025-06-18";
                }
            }
        }
    }
    LATEST_PROTOCOL_VERSION
}
