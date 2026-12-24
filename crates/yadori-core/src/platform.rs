use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use yadori_manifest::{ManifestWarning, ToolAnnotations};
use yadori_package::{TofuStatus, VerificationMode};
use yadori_policy::DEFAULT_ASK_TIMEOUT_SECS;
use yadori_runtime::ExecutionMode;
use zeroize::Zeroizing;

#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub data_dir: PathBuf,
    pub execution_mode: ExecutionMode,
    pub verification_mode: VerificationMode,
    pub ask_timeout: Duration,
    pub rate_limit_per_min: usize,
    pub audit_retention_days: u32,
    pub debug_info: bool,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from(".yadori"),
            execution_mode: ExecutionMode::Cranelift,
            verification_mode: VerificationMode::RequireSignature,
            ask_timeout: Duration::from_secs(DEFAULT_ASK_TIMEOUT_SECS),
            rate_limit_per_min: yadori_policy::DEFAULT_RATE_LIMIT_MAX,
            audit_retention_days: 30,
            debug_info: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserNotification {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub request_id: String,
    pub client_id: String,
    pub profile_id: String,
    pub plugin_id: String,
    pub tool: String,
    pub reason: String,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalDecision {
    AllowOnce,
    AllowForHour,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentRequest {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub redirect_host: String,
    pub profile_slug: String,
    pub scopes: Vec<String>,
    pub match_code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreEvent {
    Started,
    Stopped,
    PluginInstalled { id: String, version: String },
    PluginEnabledChanged { id: String, enabled: bool },
    PluginAutoDisabled { id: String, reason: String },
    GrantRevoked { id: String },
    CatalogChanged { profile: String },
    TunnelStateChanged { state: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreStatus {
    pub running: bool,
    pub execution_mode: String,
    pub plugin_count: usize,
    pub enabled_plugin_count: usize,
    pub tool_count: usize,
}

/// Platform abstraction separating Android (Keystore, notifications, UI) from hostd (files, TTY).
pub trait Platform: Send + Sync {
    fn device_public_key(&self) -> Vec<u8>;
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String>;
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String>;
    fn notify(&self, n: UserNotification) -> Result<(), String>;
    fn request_approval(&self, req: ApprovalRequest);
    fn request_consent(&self, req: ConsentRequest);
    fn on_event(&self, ev: CoreEvent);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionDecisions {
    pub network: bool,
    pub storage: bool,
    pub notifications: bool,
}

#[derive(Debug, Clone)]
pub struct InstallPreview {
    pub preview_id: String,
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub publisher_key: Option<String>,
    pub publisher_fingerprint: Option<String>,
    pub tofu_status: TofuStatus,
    pub required_network_hosts: Vec<String>,
    pub requests_storage: bool,
    pub requests_notifications: bool,
    pub secrets: Vec<String>,
    pub tools: Vec<(String, ToolAnnotations)>,
    pub warnings: Vec<String>,
    pub raw_warnings: Vec<ManifestWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub name: String,
    pub enabled: bool,
    pub publisher_key: String,
    pub wasm_sha256: String,
    pub tool_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSecretInfo {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub configured: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginToolInfo {
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
    pub default_policy: String,
    pub effective_default_policy: String,
    pub global_policy: Option<String>,
    pub global_until_ts: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDetail {
    pub id: String,
    pub version: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub publisher_key: String,
    pub wasm_sha256: String,
    pub config_schema_json: Option<String>,
    pub config_json: String,
    pub declared_network_hosts: Vec<String>,
    pub approved_network: bool,
    pub requests_storage: bool,
    pub approved_storage: bool,
    pub requests_notifications: bool,
    pub approved_notifications: bool,
    pub secrets: Vec<PluginSecretInfo>,
    pub tools: Vec<PluginToolInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub plugin_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantInfo {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub profile_id: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyScope {
    Global,
    Profile(String),
    Client(String),
}

impl PolicyScope {
    pub fn to_db_key(&self) -> String {
        match self {
            Self::Global => "global".to_string(),
            Self::Profile(id) => format!("profile:{id}"),
            Self::Client(id) => format!("client:{id}"),
        }
    }
}
