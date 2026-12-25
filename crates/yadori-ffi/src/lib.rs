use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use thiserror::Error;
use tokio::runtime::{Builder, Runtime};
use yadori_core::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreError, CoreEvent,
    PermissionDecisions, Platform, PolicyScope, UserNotification, YadoriCore, now_unix_secs,
};
use yadori_package::{TofuStatus, VerificationMode};
use yadori_policy::{FallbackPolicy, PolicyRule};
use yadori_runtime::ExecutionMode;
use yadori_store::AuditQuery;
use yadori_tunnel::TunnelState;
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

static PANIC_HOOK_INIT: OnceLock<()> = OnceLock::new();

fn install_panic_hook() {
    PANIC_HOOK_INIT.get_or_init(|| {
        std::panic::set_hook(Box::new(|info| {
            let msg = info.to_string();
            log_panic_message(&msg);
        }));
    });
}

#[cfg(target_os = "android")]
fn log_panic_message(msg: &str) {
    use std::ffi::CString;
    unsafe extern "C" {
        fn __android_log_write(
            prio: std::ffi::c_int,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> std::ffi::c_int;
    }
    const ANDROID_LOG_ERROR: std::ffi::c_int = 6;
    if let (Ok(tag), Ok(text)) = (CString::new("yadori"), CString::new(msg)) {
        // SAFETY: Both CStrings are null-terminated and valid for the duration of the call.
        unsafe {
            __android_log_write(ANDROID_LOG_ERROR, tag.as_ptr(), text.as_ptr());
        }
    }
}

#[cfg(not(target_os = "android"))]
fn log_panic_message(msg: &str) {
    eprintln!("[yadori-ffi panic] {msg}");
}

fn catch_ffi<T, F>(f: F) -> Result<T, FfiError>
where
    F: FnOnce() -> Result<T, FfiError>,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            Err(FfiError::Internal { msg })
        }
    }
}

#[derive(Debug, Error, uniffi::Error)]
pub enum FfiError {
    #[error("not found: {msg}")]
    NotFound { msg: String },
    #[error("invalid argument: {msg}")]
    Invalid { msg: String },
    #[error("platform error: {msg}")]
    Platform { msg: String },
    #[error("package error: {msg}")]
    Package { msg: String },
    #[error("runtime error: {msg}")]
    Runtime { msg: String },
    #[error("internal error: {msg}")]
    Internal { msg: String },
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::NotFound(msg) => Self::NotFound { msg },
            CoreError::Invalid(msg) => Self::Invalid { msg },
            CoreError::Platform(msg) => Self::Platform { msg },
            CoreError::Package(e) => Self::Package { msg: e.to_string() },
            CoreError::Manifest(e) => Self::Invalid { msg: e.to_string() },
            CoreError::Runtime(e) => Self::Runtime { msg: e.to_string() },
            CoreError::Policy(e) => Self::Invalid { msg: e.to_string() },
            CoreError::Store(e) => Self::Internal { msg: e.to_string() },
            CoreError::Io(e) => Self::Internal { msg: e.to_string() },
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiExecutionMode {
    Cranelift,
    Pulley,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiVerificationMode {
    RequireSignature,
    AllowUnsignedDev,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiConnectReason {
    User,
    PushWake,
    NetworkChanged,
    Startup,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiApprovalDecision {
    AllowOnce,
    AllowForHour,
    Deny,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiPolicyScope {
    Global,
    Profile { slug: String },
    Client { id: String },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiPolicyRule {
    Allow,
    Ask,
    Deny,
    AllowUntil {
        expires_at: i64,
        fallback_deny: bool,
    },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTofuStatus {
    FirstInstall,
    SamePublisher,
    PublisherChanged {
        previous_key: String,
        new_key: String,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCoreConfig {
    pub data_dir: String,
    pub execution_mode: FfiExecutionMode,
    pub verification_mode: FfiVerificationMode,
    pub ask_timeout_secs: u64,
    pub rate_limit_per_min: u32,
    pub audit_retention_days: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCoreStatus {
    pub running: bool,
    pub execution_mode: String,
    pub tunnel_state: String,
    pub device_id: Option<String>,
    pub relay_url: Option<String>,
    pub plugin_count: u32,
    pub enabled_plugin_count: u32,
    pub tool_count: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiNotification {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiApprovalRequest {
    pub id: String,
    pub request_id: String,
    pub client_id: String,
    pub profile_id: String,
    pub plugin_id: String,
    pub tool: String,
    pub reason: String,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiConsentRequest {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub redirect_host: String,
    pub profile_slug: String,
    pub scopes: Vec<String>,
    pub match_code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCoreEvent {
    Started,
    Stopped,
    PluginInstalled { id: String, version: String },
    PluginEnabledChanged { id: String, enabled: bool },
    PluginAutoDisabled { id: String, reason: String },
    GrantRevoked { id: String },
    CatalogChanged { profile: String },
    TunnelStateChanged { state: String },
}

#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct FfiPermissionDecisions {
    pub network: bool,
    pub storage: bool,
    pub notifications: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiToolPreview {
    pub name: String,
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiInstallPreview {
    pub preview_id: String,
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub publisher_key: Option<String>,
    pub publisher_fingerprint: Option<String>,
    pub tofu_status: FfiTofuStatus,
    pub required_network_hosts: Vec<String>,
    pub requests_storage: bool,
    pub requests_notifications: bool,
    pub secrets: Vec<String>,
    pub tools: Vec<FfiToolPreview>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPluginInfo {
    pub id: String,
    pub version: String,
    pub name: String,
    pub enabled: bool,
    pub publisher_key: String,
    pub wasm_sha256: String,
    pub tool_count: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPluginSecretInfo {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub configured: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPluginToolInfo {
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPluginDetail {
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
    pub secrets: Vec<FfiPluginSecretInfo>,
    pub tools: Vec<FfiPluginToolInfo>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProfileInfo {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub plugin_ids: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiGrantInfo {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub profile_id: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiToolPolicyInfo {
    pub scope: String,
    pub plugin_id: String,
    pub tool: String,
    pub policy: String,
    pub until_ts: Option<i64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAuditQuery {
    pub plugin_id: Option<String>,
    pub profile_id: Option<String>,
    pub client_id: Option<String>,
    pub decision: Option<String>,
    pub since_ts: Option<i64>,
    pub until_ts: Option<i64>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAuditEntry {
    pub id: i64,
    pub ts: i64,
    pub request_id: String,
    pub client_id: Option<String>,
    pub profile_id: Option<String>,
    pub plugin_id: Option<String>,
    pub tool: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub duration_ms: Option<i64>,
    pub status: Option<String>,
    pub args_preview: Option<String>,
    pub output_bytes: Option<i64>,
    pub egress_json: Option<String>,
}

#[uniffi::export(with_foreign)]
pub trait FfiPlatform: Send + Sync {
    fn device_public_key(&self) -> Vec<u8>;
    fn sign(&self, data: Vec<u8>) -> Result<Vec<u8>, FfiError>;
    fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, FfiError>;
    fn open(&self, sealed: Vec<u8>) -> Result<Vec<u8>, FfiError>;
    fn notify(&self, notification: FfiNotification) -> Result<(), FfiError>;
    fn request_approval(&self, req: FfiApprovalRequest);
    fn request_consent(&self, req: FfiConsentRequest);
    fn on_event(&self, ev: FfiCoreEvent);
}

struct PlatformAdapter(Arc<dyn FfiPlatform>);

impl Platform for PlatformAdapter {
    fn device_public_key(&self) -> Vec<u8> {
        self.0.device_public_key()
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        self.0.sign(data.to_vec()).map_err(|e| e.to_string())
    }

    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        self.0.seal(plaintext.to_vec()).map_err(|e| e.to_string())
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        self.0
            .open(sealed.to_vec())
            .map(Zeroizing::new)
            .map_err(|e| e.to_string())
    }

    fn notify(&self, n: UserNotification) -> Result<(), String> {
        self.0
            .notify(FfiNotification {
                title: n.title,
                body: n.body,
            })
            .map_err(|e| e.to_string())
    }

    fn request_approval(&self, req: ApprovalRequest) {
        self.0.request_approval(FfiApprovalRequest {
            id: req.id,
            request_id: req.request_id,
            client_id: req.client_id,
            profile_id: req.profile_id,
            plugin_id: req.plugin_id,
            tool: req.tool,
            reason: req.reason,
            timeout_secs: req.timeout_secs,
        });
    }

    fn request_consent(&self, req: ConsentRequest) {
        self.0.request_consent(FfiConsentRequest {
            id: req.id,
            client_id: req.client_id,
            client_name: req.client_name,
            redirect_host: req.redirect_host,
            profile_slug: req.profile_slug,
            scopes: req.scopes,
            match_code: req.match_code,
            expires_at: req.expires_at,
        });
    }

    fn on_event(&self, ev: CoreEvent) {
        let mapped = match ev {
            CoreEvent::Started => FfiCoreEvent::Started,
            CoreEvent::Stopped => FfiCoreEvent::Stopped,
            CoreEvent::PluginInstalled { id, version } => {
                FfiCoreEvent::PluginInstalled { id, version }
            }
            CoreEvent::PluginEnabledChanged { id, enabled } => {
                FfiCoreEvent::PluginEnabledChanged { id, enabled }
            }
            CoreEvent::PluginAutoDisabled { id, reason } => {
                FfiCoreEvent::PluginAutoDisabled { id, reason }
            }
            CoreEvent::GrantRevoked { id } => FfiCoreEvent::GrantRevoked { id },
            CoreEvent::CatalogChanged { profile } => FfiCoreEvent::CatalogChanged { profile },
            CoreEvent::TunnelStateChanged { state } => FfiCoreEvent::TunnelStateChanged { state },
        };
        self.0.on_event(mapped);
    }
}

#[derive(uniffi::Object)]
pub struct YadoriCoreHandle {
    core: Arc<YadoriCore>,
    runtime: Runtime,
}

#[uniffi::export]
impl YadoriCoreHandle {
    #[uniffi::constructor]
    pub fn new(
        config: FfiCoreConfig,
        platform: Arc<dyn FfiPlatform>,
    ) -> Result<Arc<Self>, FfiError> {
        install_panic_hook();
        catch_ffi(|| {
            let runtime = Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(2 * 1024 * 1024)
                .thread_name("yadori-core")
                .enable_all()
                .build()
                .map_err(|e| FfiError::Internal {
                    msg: format!("failed to build tokio runtime: {e}"),
                })?;
            let execution_mode = if cfg!(target_os = "ios") {
                ExecutionMode::Pulley
            } else {
                match config.execution_mode {
                    FfiExecutionMode::Cranelift => ExecutionMode::Cranelift,
                    FfiExecutionMode::Pulley => ExecutionMode::Pulley,
                }
            };
            let core_cfg = CoreConfig {
                data_dir: PathBuf::from(config.data_dir),
                execution_mode,
                verification_mode: match config.verification_mode {
                    FfiVerificationMode::RequireSignature => VerificationMode::RequireSignature,
                    FfiVerificationMode::AllowUnsignedDev => VerificationMode::AllowUnsignedDev,
                },
                ask_timeout: Duration::from_secs(config.ask_timeout_secs),
                rate_limit_per_min: config.rate_limit_per_min as usize,
                audit_retention_days: config.audit_retention_days,
                debug_info: false,
            };
            let core = YadoriCore::new(core_cfg, Arc::new(PlatformAdapter(platform)))?;
            Ok(Arc::new(Self { core, runtime }))
        })
    }

    pub fn start(&self) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.runtime.block_on(self.core.start())?))
    }

    pub fn stop(&self) {
        let _ = catch_ffi(|| {
            self.runtime.block_on(self.core.stop());
            Ok(())
        });
    }

    pub fn status(&self) -> FfiCoreStatus {
        let st = self.core.status();
        let tunnel_state = match self.core.tunnel_state() {
            TunnelState::Disconnected => "disconnected".to_string(),
            TunnelState::Connecting => "connecting".to_string(),
            TunnelState::Connected => "connected".to_string(),
            TunnelState::Reconnecting { attempt, delay_ms } => {
                format!("reconnecting(attempt={attempt},delay_ms={delay_ms})")
            }
        };
        FfiCoreStatus {
            running: st.running,
            execution_mode: st.execution_mode,
            tunnel_state,
            device_id: self.core.device_id(),
            relay_url: self.core.relay_url(),
            plugin_count: st.plugin_count as u32,
            enabled_plugin_count: st.enabled_plugin_count as u32,
            tool_count: st.tool_count as u32,
        }
    }

    pub fn on_push(&self, data: HashMap<String, String>) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.runtime.block_on(self.core.on_push(data))?))
    }

    pub fn connect_tunnel(
        &self,
        relay_url: String,
        _reason: FfiConnectReason,
    ) -> Result<String, FfiError> {
        catch_ffi(|| {
            Ok(self
                .runtime
                .block_on(self.core.connect_tunnel(&relay_url))?)
        })
    }

    pub fn disconnect_tunnel(&self) {
        let _ = catch_ffi(|| {
            self.runtime.block_on(self.core.disconnect_tunnel());
            Ok(())
        });
    }

    pub fn trigger_reconnect(&self) {
        self.core.trigger_reconnect();
    }

    pub fn update_fcm_token(&self, fcm_token: String) -> Result<(), FfiError> {
        catch_ffi(|| {
            Ok(self
                .runtime
                .block_on(self.core.update_fcm_token(&fcm_token))?)
        })
    }

    pub fn update_apns_token(&self, apns_token: String, sandbox: bool) -> Result<(), FfiError> {
        catch_ffi(|| {
            Ok(self
                .runtime
                .block_on(self.core.update_apns_token(&apns_token, sandbox))?)
        })
    }

    pub fn set_frame_recorder(&self, path: String, record_bodies: bool) -> Result<(), FfiError> {
        catch_ffi(|| {
            Ok(self
                .core
                .set_frame_recorder(PathBuf::from(path), record_bodies)?)
        })
    }

    pub fn inspect_package(&self, bytes: Vec<u8>) -> Result<FfiInstallPreview, FfiError> {
        catch_ffi(|| {
            let p = self.core.inspect_package(&bytes)?;
            let tofu_status = match p.tofu_status {
                TofuStatus::FirstInstall => FfiTofuStatus::FirstInstall,
                TofuStatus::SamePublisher => FfiTofuStatus::SamePublisher,
                TofuStatus::PublisherChanged { previous, new } => FfiTofuStatus::PublisherChanged {
                    previous_key: previous,
                    new_key: new,
                },
            };
            Ok(FfiInstallPreview {
                preview_id: p.preview_id,
                plugin_id: p.plugin_id,
                name: p.name,
                version: p.version,
                description: p.description,
                publisher_key: p.publisher_key,
                publisher_fingerprint: p.publisher_fingerprint,
                tofu_status,
                required_network_hosts: p.required_network_hosts,
                requests_storage: p.requests_storage,
                requests_notifications: p.requests_notifications,
                secrets: p.secrets,
                tools: p
                    .tools
                    .into_iter()
                    .map(|(name, a)| FfiToolPreview {
                        name,
                        read_only_hint: a.read_only_hint,
                        destructive_hint: a.destructive_hint,
                        idempotent_hint: a.idempotent_hint,
                        open_world_hint: a.open_world_hint,
                    })
                    .collect(),
                warnings: p.warnings,
            })
        })
    }

    pub fn install_package(
        &self,
        preview_id: String,
        decisions: FfiPermissionDecisions,
    ) -> Result<FfiPluginInfo, FfiError> {
        catch_ffi(|| {
            let info = self.runtime.block_on(self.core.install_package(
                &preview_id,
                PermissionDecisions {
                    network: decisions.network,
                    storage: decisions.storage,
                    notifications: decisions.notifications,
                },
            ))?;
            Ok(map_plugin_info(info))
        })
    }

    pub fn install_package_direct(
        &self,
        bytes: Vec<u8>,
        decisions: FfiPermissionDecisions,
    ) -> Result<FfiPluginInfo, FfiError> {
        catch_ffi(|| {
            let info = self.runtime.block_on(self.core.install_package_direct(
                &bytes,
                PermissionDecisions {
                    network: decisions.network,
                    storage: decisions.storage,
                    notifications: decisions.notifications,
                },
            ))?;
            Ok(map_plugin_info(info))
        })
    }

    pub fn uninstall_plugin(&self, id: String) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.uninstall_plugin(&id)?))
    }

    pub fn list_plugins(&self) -> Result<Vec<FfiPluginInfo>, FfiError> {
        catch_ffi(|| {
            Ok(self
                .core
                .list_plugins()?
                .into_iter()
                .map(map_plugin_info)
                .collect())
        })
    }

    pub fn get_plugin_detail(&self, id: String) -> Result<FfiPluginDetail, FfiError> {
        catch_ffi(|| {
            let d = self.core.get_plugin_detail(&id)?;
            Ok(FfiPluginDetail {
                id: d.id,
                version: d.version,
                name: d.name,
                description: d.description,
                enabled: d.enabled,
                publisher_key: d.publisher_key,
                wasm_sha256: d.wasm_sha256,
                config_schema_json: d.config_schema_json,
                config_json: d.config_json,
                declared_network_hosts: d.declared_network_hosts,
                approved_network: d.approved_network,
                requests_storage: d.requests_storage,
                approved_storage: d.approved_storage,
                requests_notifications: d.requests_notifications,
                approved_notifications: d.approved_notifications,
                secrets: d
                    .secrets
                    .into_iter()
                    .map(|s| FfiPluginSecretInfo {
                        key: s.key,
                        label: s.label,
                        required: s.required,
                        configured: s.configured,
                    })
                    .collect(),
                tools: d
                    .tools
                    .into_iter()
                    .map(|t| FfiPluginToolInfo {
                        name: t.name,
                        title: t.title,
                        description: t.description,
                        read_only_hint: t.read_only_hint,
                        destructive_hint: t.destructive_hint,
                        idempotent_hint: t.idempotent_hint,
                        open_world_hint: t.open_world_hint,
                        default_policy: t.default_policy,
                        effective_default_policy: t.effective_default_policy,
                        global_policy: t.global_policy,
                        global_until_ts: t.global_until_ts,
                    })
                    .collect(),
            })
        })
    }

    pub fn set_plugin_enabled(&self, id: String, enabled: bool) -> Result<(), FfiError> {
        catch_ffi(|| {
            Ok(self
                .runtime
                .block_on(self.core.set_plugin_enabled(&id, enabled))?)
        })
    }

    pub fn set_tool_policy(
        &self,
        scope: FfiPolicyScope,
        plugin_id: String,
        tool: String,
        rule: FfiPolicyRule,
    ) -> Result<(), FfiError> {
        catch_ffi(|| {
            let core_scope = match scope {
                FfiPolicyScope::Global => PolicyScope::Global,
                FfiPolicyScope::Profile { slug } => PolicyScope::Profile(slug),
                FfiPolicyScope::Client { id } => PolicyScope::Client(id),
            };
            let core_rule = match rule {
                FfiPolicyRule::Allow => PolicyRule::Allow,
                FfiPolicyRule::Ask => PolicyRule::Ask,
                FfiPolicyRule::Deny => PolicyRule::Deny,
                FfiPolicyRule::AllowUntil {
                    expires_at,
                    fallback_deny,
                } => {
                    let now = now_unix_secs();
                    let ttl = (expires_at - now).max(1);
                    let fallback = if fallback_deny {
                        FallbackPolicy::Deny
                    } else {
                        FallbackPolicy::Ask
                    };
                    PolicyRule::allow_until(now, ttl, fallback)
                        .map_err(|e| FfiError::Invalid { msg: e.to_string() })?
                }
            };
            Ok(self
                .core
                .set_tool_policy(core_scope, &plugin_id, &tool, core_rule)?)
        })
    }

    pub fn delete_tool_policy(
        &self,
        scope: FfiPolicyScope,
        plugin_id: String,
        tool: String,
    ) -> Result<(), FfiError> {
        catch_ffi(|| {
            let core_scope = match scope {
                FfiPolicyScope::Global => PolicyScope::Global,
                FfiPolicyScope::Profile { slug } => PolicyScope::Profile(slug),
                FfiPolicyScope::Client { id } => PolicyScope::Client(id),
            };
            Ok(self
                .core
                .delete_tool_policy(core_scope, &plugin_id, &tool)?)
        })
    }

    pub fn list_tool_policies(&self) -> Result<Vec<FfiToolPolicyInfo>, FfiError> {
        catch_ffi(|| {
            Ok(self
                .core
                .list_tool_policies()?
                .into_iter()
                .map(|tp| FfiToolPolicyInfo {
                    scope: tp.scope,
                    plugin_id: tp.plugin_id,
                    tool: tp.tool,
                    policy: tp.policy,
                    until_ts: tp.until_ts,
                })
                .collect())
        })
    }

    pub fn set_plugin_config(&self, id: String, config_json: String) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.set_plugin_config(&id, &config_json)?))
    }

    pub fn set_plugin_secret(
        &self,
        id: String,
        key: String,
        value: String,
    ) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.set_plugin_secret(&id, &key, &value)?))
    }

    pub fn list_profiles(&self) -> Result<Vec<FfiProfileInfo>, FfiError> {
        catch_ffi(|| {
            Ok(self
                .core
                .list_profiles()?
                .into_iter()
                .map(|p| FfiProfileInfo {
                    id: p.id,
                    slug: p.slug,
                    name: p.name,
                    plugin_ids: p.plugin_ids,
                })
                .collect())
        })
    }

    pub fn upsert_profile(
        &self,
        id: String,
        slug: String,
        name: String,
    ) -> Result<FfiProfileInfo, FfiError> {
        catch_ffi(|| {
            let p = self.core.upsert_profile(&id, &slug, &name)?;
            Ok(FfiProfileInfo {
                id: p.id,
                slug: p.slug,
                name: p.name,
                plugin_ids: p.plugin_ids,
            })
        })
    }

    pub fn set_profile_plugins(
        &self,
        profile_id: String,
        plugin_ids: Vec<String>,
    ) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.set_profile_plugins(&profile_id, &plugin_ids)?))
    }

    pub fn delete_profile(&self, id: String) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.delete_profile(&id)?))
    }

    pub fn endpoint_url(&self, profile_slug: String) -> Result<String, FfiError> {
        catch_ffi(|| Ok(self.core.endpoint_url(&profile_slug)?))
    }

    pub fn list_grants(&self) -> Result<Vec<FfiGrantInfo>, FfiError> {
        catch_ffi(|| {
            Ok(self
                .core
                .list_grants()?
                .into_iter()
                .map(|g| FfiGrantInfo {
                    id: g.id,
                    client_id: g.client_id,
                    client_name: g.client_name,
                    profile_id: g.profile_id,
                    scopes: g.scopes,
                    created_at: g.created_at,
                    expires_at: g.expires_at,
                    revoked_at: g.revoked_at,
                })
                .collect())
        })
    }

    pub fn revoke_grant(&self, id: String) -> Result<(), FfiError> {
        catch_ffi(|| Ok(self.core.revoke_grant(&id)?))
    }

    pub fn resolve_approval(&self, id: String, decision: FfiApprovalDecision) {
        let mapped = match decision {
            FfiApprovalDecision::AllowOnce => ApprovalDecision::AllowOnce,
            FfiApprovalDecision::AllowForHour => ApprovalDecision::AllowForHour,
            FfiApprovalDecision::Deny => ApprovalDecision::Deny,
        };
        self.core.resolve_approval(&id, mapped);
    }

    pub fn resolve_consent(&self, id: String, approved: bool) {
        self.core.resolve_consent(&id, approved);
    }

    pub fn query_audit(&self, q: FfiAuditQuery) -> Result<Vec<FfiAuditEntry>, FfiError> {
        catch_ffi(|| {
            let entries = self.core.query_audit(&AuditQuery {
                plugin_id: q.plugin_id,
                profile_id: q.profile_id,
                client_id: q.client_id,
                decision: q.decision,
                since_ts: q.since_ts,
                until_ts: q.until_ts,
                limit: q.limit.map(|v| v as usize),
            })?;
            Ok(entries
                .into_iter()
                .map(|e| FfiAuditEntry {
                    id: e.id,
                    ts: e.ts,
                    request_id: e.request_id,
                    client_id: e.client_id,
                    profile_id: e.profile_id,
                    plugin_id: e.plugin_id,
                    tool: e.tool,
                    decision: e.decision,
                    reason: e.reason,
                    duration_ms: e.duration_ms,
                    status: e.status,
                    args_preview: e.args_preview,
                    output_bytes: e.output_bytes,
                    egress_json: e.egress_json,
                })
                .collect())
        })
    }

    pub fn export_audit_jsonl(&self, q: FfiAuditQuery) -> Result<String, FfiError> {
        catch_ffi(|| {
            Ok(self.core.export_audit_jsonl(&AuditQuery {
                plugin_id: q.plugin_id,
                profile_id: q.profile_id,
                client_id: q.client_id,
                decision: q.decision,
                since_ts: q.since_ts,
                until_ts: q.until_ts,
                limit: q.limit.map(|v| v as usize),
            })?)
        })
    }
}

fn map_plugin_info(p: yadori_core::PluginInfo) -> FfiPluginInfo {
    FfiPluginInfo {
        id: p.id,
        version: p.version,
        name: p.name,
        enabled: p.enabled,
        publisher_key: p.publisher_key,
        wasm_sha256: p.wasm_sha256,
        tool_count: p.tool_count as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyPlatform;

    impl FfiPlatform for DummyPlatform {
        fn device_public_key(&self) -> Vec<u8> {
            Vec::new()
        }

        fn sign(&self, _data: Vec<u8>) -> Result<Vec<u8>, FfiError> {
            Err(FfiError::Platform {
                msg: "unimplemented".into(),
            })
        }

        fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, FfiError> {
            Ok(plaintext)
        }

        fn open(&self, sealed: Vec<u8>) -> Result<Vec<u8>, FfiError> {
            Ok(sealed)
        }

        fn notify(&self, _notification: FfiNotification) -> Result<(), FfiError> {
            Ok(())
        }

        fn request_approval(&self, _req: FfiApprovalRequest) {}

        fn request_consent(&self, _req: FfiConsentRequest) {}

        fn on_event(&self, _ev: FfiCoreEvent) {}
    }

    #[test]
    fn ffi_core_handle_starts_and_stops_in_pulley_mode() {
        let tmp = std::env::temp_dir().join(format!("yadori-ffi-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let handle = YadoriCoreHandle::new(
            FfiCoreConfig {
                data_dir: tmp.to_string_lossy().into_owned(),
                execution_mode: FfiExecutionMode::Pulley,
                verification_mode: FfiVerificationMode::RequireSignature,
                ask_timeout_secs: 45,
                rate_limit_per_min: 30,
                audit_retention_days: 30,
            },
            Arc::new(DummyPlatform),
        )
        .unwrap();

        handle.start().unwrap();
        let status = handle.status();
        assert!(status.running);
        assert_eq!(status.execution_mode, "pulley");
        handle.stop();
        assert!(!handle.status().running);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
