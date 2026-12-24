pub mod platform;
pub mod recorder;
pub mod tunnel;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use thiserror::Error;
use tokio::sync::{broadcast, mpsc, oneshot};
use ulid::Ulid;
use yadori_manifest::{DefaultPolicy, Manifest, ManifestError, public_tool_name};
use yadori_mcp::{
    AppErrorCode, BoxFuture, CallDispatchError, Catalog, McpBackend, ProgressEvent, PublicTool,
    PublicToolAnnotations, ToolCallOutcome, ToolCallRequest, ToolContent,
};
use yadori_package::{
    PackageError, TofuStatus, VerifiedPackage, check_tofu, read_and_verify_package,
};
use yadori_policy::{
    Decision, DecisionInput, FallbackPolicy, GrantScope, GrantState, PolicyError, PolicyRule,
    PolicyState, RateLimiter, Reason, ToolAnnotations as PolicyAnnotations, ToolKey, decide,
};
use yadori_runtime::{
    ApprovedCapabilities, CallContext as RtCallContext, CancelHandle, Content as RtContent,
    DnsResolver, ExecutionMode, HickoryDnsResolver, HostCallbacks, HttpBackend, PluginRuntime,
    ReqwestHttpBackend, RuntimeConfig, RuntimeError, ToolDef as RtToolDef,
    ToolError as RtToolError, WitLogLevel,
};
use yadori_store::{
    AuditEntry, AuditQuery, GrantRecord, NewAuditEntry, PluginRecord, ProfileRecord, SecretSealer,
    Store, StoreError, ToolPolicyRecord,
};
use zeroize::Zeroizing;

pub use platform::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, CoreStatus,
    GrantInfo, InstallPreview, PermissionDecisions, Platform, PluginDetail, PluginInfo,
    PluginSecretInfo, PluginToolInfo, PolicyScope, ProfileInfo, UserNotification,
};

pub const DEFAULT_PROFILE_ID: &str = "default";
pub const DEFAULT_PROFILE_SLUG: &str = "default";

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("package error: {0}")]
    Package(#[from] PackageError),
    #[error("manifest error: {0}")]
    Manifest(#[from] ManifestError),
    #[error("runtime error: {0}")]
    Runtime(#[from] RuntimeError),
    #[error("policy error: {0}")]
    Policy(#[from] PolicyError),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid argument: {0}")]
    Invalid(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

struct PlatformSealer(Arc<dyn Platform>);

impl SecretSealer for PlatformSealer {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, StoreError> {
        self.0.seal(plaintext).map_err(StoreError::Seal)
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        self.0.open(sealed).map_err(StoreError::Seal)
    }
}

struct SharedState {
    store: Mutex<Store>,
    platform: Arc<dyn Platform>,
    sealer: PlatformSealer,
    rate_limiter: Mutex<RateLimiter>,
    pending_approvals: Mutex<BTreeMap<String, oneshot::Sender<ApprovalDecision>>>,
    pending_consents: Mutex<BTreeMap<String, oneshot::Sender<bool>>>,
    progress_routes: Mutex<BTreeMap<String, mpsc::Sender<ProgressEvent>>>,
    loaded_tools: Mutex<BTreeMap<String, (Manifest, Vec<RtToolDef>)>>,
    list_changed_tx: broadcast::Sender<String>,
}

struct CoreHostCallbacks {
    shared: Arc<SharedState>,
}

impl HostCallbacks for CoreHostCallbacks {
    fn kv_get(&self, plugin_id: &str, key: &str) -> Option<Vec<u8>> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kv_get(plugin_id, key)
            .ok()
            .flatten()
    }

    fn kv_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: &[u8],
        quota_bytes: u64,
    ) -> Result<(), String> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kv_set(plugin_id, key, value, quota_bytes)
            .map_err(|e| e.to_string())
    }

    fn kv_delete(&self, plugin_id: &str, key: &str) {
        let _ = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kv_delete(plugin_id, key);
    }

    fn kv_list_keys(&self, plugin_id: &str, prefix: &str) -> Vec<String> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kv_list_keys(plugin_id, prefix)
            .unwrap_or_default()
    }

    fn get_secret(&self, plugin_id: &str, key: &str) -> Option<Zeroizing<String>> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .secret_get(plugin_id, key, &self.shared.sealer)
            .ok()
            .flatten()
    }

    fn get_config(&self, plugin_id: &str) -> String {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_plugin_config(plugin_id)
            .ok()
            .flatten()
            .unwrap_or_else(|| "{}".to_string())
    }

    fn on_log(&self, _plugin_id: &str, _level: WitLogLevel, _message: &str) {}

    fn on_progress(
        &self,
        request_id: &str,
        progress: f64,
        total: Option<f64>,
        message: Option<&str>,
    ) {
        let tx = self
            .shared
            .progress_routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(request_id)
            .cloned();
        if let Some(tx) = tx {
            let _ = tx.try_send(ProgressEvent {
                progress,
                total,
                message: message.map(str::to_string),
            });
        }
    }

    fn on_notify(&self, plugin_id: &str, title: &str, body: &str) -> Result<(), String> {
        self.shared.platform.notify(UserNotification {
            title: format!("[{plugin_id}] {title}"),
            body: body.to_string(),
        })
    }

    fn on_plugin_auto_disabled(&self, plugin_id: &str, reason: &str) {
        let now = now_unix_secs();
        let _ = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_plugin_enabled(plugin_id, false, now);
        self.shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(plugin_id);
        let _ = self.shared.platform.notify(UserNotification {
            title: format!("Plugin disabled: {plugin_id}"),
            body: reason.to_string(),
        });
        self.shared
            .platform
            .on_event(CoreEvent::PluginAutoDisabled {
                id: plugin_id.to_string(),
                reason: reason.to_string(),
            });
        let _ = self.shared.list_changed_tx.send("*".to_string());
    }
}

pub struct YadoriCore {
    config: CoreConfig,
    shared: Arc<SharedState>,
    runtime: PluginRuntime,
    running: AtomicBool,
    previews: Mutex<BTreeMap<String, VerifiedPackage>>,
    device_meta: Mutex<Option<tunnel::DeviceMeta>>,
    active_tunnel: Mutex<Option<tunnel::ActiveTunnel>>,
    tunnel_op_lock: tokio::sync::Mutex<()>,
    frame_recorder: Mutex<Option<Arc<recorder::FrameRecorder>>>,
}

impl YadoriCore {
    pub fn new(config: CoreConfig, platform: Arc<dyn Platform>) -> Result<Arc<Self>, CoreError> {
        let dns: Arc<dyn DnsResolver> =
            Arc::new(HickoryDnsResolver::new().map_err(CoreError::Platform)?);
        let http: Arc<dyn HttpBackend> = Arc::new(ReqwestHttpBackend);
        Self::new_with_backends(config, platform, dns, http)
    }

    pub fn new_with_backends(
        config: CoreConfig,
        platform: Arc<dyn Platform>,
        dns: Arc<dyn DnsResolver>,
        http_backend: Arc<dyn HttpBackend>,
    ) -> Result<Arc<Self>, CoreError> {
        std::fs::create_dir_all(&config.data_dir)?;
        let plugins_dir = config.data_dir.join("plugins");
        let cache_dir = config.data_dir.join("cache");
        std::fs::create_dir_all(&plugins_dir)?;
        std::fs::create_dir_all(&cache_dir)?;

        let store = Store::open(config.data_dir.join("yadori.db"))?;
        let (list_changed_tx, _) = broadcast::channel(64);
        let sealer = PlatformSealer(Arc::clone(&platform));
        let shared = Arc::new(SharedState {
            store: Mutex::new(store),
            platform,
            sealer,
            rate_limiter: Mutex::new(RateLimiter::new(
                config.rate_limit_per_min,
                yadori_policy::DEFAULT_RATE_LIMIT_WINDOW_SECS,
            )),
            pending_approvals: Mutex::new(BTreeMap::new()),
            pending_consents: Mutex::new(BTreeMap::new()),
            progress_routes: Mutex::new(BTreeMap::new()),
            loaded_tools: Mutex::new(BTreeMap::new()),
            list_changed_tx,
        });

        let rt_cfg = RuntimeConfig {
            cache_dir: Some(cache_dir),
            execution_mode: config.execution_mode,
            debug_info: config.debug_info,
            ..Default::default()
        };
        let callbacks = Arc::new(CoreHostCallbacks {
            shared: Arc::clone(&shared),
        });
        let runtime = PluginRuntime::new(rt_cfg, callbacks, dns, http_backend)?;

        let device_meta = tunnel::load_device_meta(&config.data_dir);
        Ok(Arc::new(Self {
            config,
            shared,
            runtime,
            running: AtomicBool::new(false),
            previews: Mutex::new(BTreeMap::new()),
            device_meta: Mutex::new(device_meta),
            active_tunnel: Mutex::new(None),
            tunnel_op_lock: tokio::sync::Mutex::new(()),
            frame_recorder: Mutex::new(None),
        }))
    }

    pub async fn start(&self) -> Result<(), CoreError> {
        // Ensure default profile exists
        let enabled_plugins = {
            let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.get_profile_by_slug(DEFAULT_PROFILE_SLUG)?.is_none() {
                store.upsert_profile(&ProfileRecord {
                    id: DEFAULT_PROFILE_ID.to_string(),
                    slug: DEFAULT_PROFILE_SLUG.to_string(),
                    name: "Default".to_string(),
                })?;
            }
            // Prune expired audit entries
            let cutoff = now_unix_secs() - i64::from(self.config.audit_retention_days) * 86_400;
            let _ = store.audit_prune_before(cutoff);
            store
                .list_plugins()?
                .into_iter()
                .filter(|p| p.enabled)
                .collect::<Vec<_>>()
        };

        for p in enabled_plugins {
            if let Err(err) = self.load_stored_plugin(&p).await {
                tracing::warn!(plugin_id = %p.id, "failed to load enabled plugin on startup: {err}");
            }
        }
        self.running.store(true, Ordering::Relaxed);
        self.shared.platform.on_event(CoreEvent::Started);
        Ok(())
    }

    pub async fn stop(&self) {
        self.disconnect_tunnel().await;
        self.running.store(false, Ordering::Relaxed);
        self.shared.platform.on_event(CoreEvent::Stopped);
    }

    pub fn status(&self) -> CoreStatus {
        let plugins = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .list_plugins()
            .unwrap_or_default();
        let enabled = plugins.iter().filter(|p| p.enabled).count();
        let tool_count: usize = self
            .shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|(_, tools)| tools.len())
            .sum();
        CoreStatus {
            running: self.running.load(Ordering::Relaxed),
            execution_mode: match self.runtime.execution_mode() {
                ExecutionMode::Cranelift => "cranelift".to_string(),
                ExecutionMode::Pulley => "pulley".to_string(),
            },
            plugin_count: plugins.len(),
            enabled_plugin_count: enabled,
            tool_count,
        }
    }

    pub fn inspect_package(&self, bytes: &[u8]) -> Result<InstallPreview, CoreError> {
        let verified = read_and_verify_package(bytes, self.config.verification_mode)?;
        let existing_key = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_plugin(&verified.manifest.id)?
            .map(|p| p.publisher_key);
        let tofu_status = match &verified.publisher_key {
            Some(new_key) => check_tofu(existing_key.as_deref(), new_key),
            None => TofuStatus::FirstInstall,
        };
        let mut warnings: Vec<String> =
            verified.warnings.iter().map(|w| format!("{w:?}")).collect();
        if let TofuStatus::PublisherChanged { .. } = tofu_status {
            warnings.push("publisher signing key changed; treat as reinstall".to_string());
        }
        if verified.publisher_key.is_none() {
            warnings.push("unsigned package (developer mode)".to_string());
        }

        let preview_id = Ulid::generate().to_string();
        let preview = InstallPreview {
            preview_id: preview_id.clone(),
            plugin_id: verified.manifest.id.clone(),
            name: verified.manifest.name.clone(),
            version: verified.manifest.version.to_string(),
            description: verified.manifest.description.clone(),
            publisher_key: verified.publisher_key.clone(),
            publisher_fingerprint: verified.publisher_fingerprint.clone(),
            tofu_status,
            required_network_hosts: verified
                .manifest
                .permissions
                .network
                .iter()
                .map(|r| r.host.clone())
                .collect(),
            requests_storage: verified.manifest.permissions.storage.is_some(),
            requests_notifications: verified.manifest.permissions.notifications,
            secrets: verified
                .manifest
                .secrets
                .iter()
                .map(|s| s.key.clone())
                .collect(),
            tools: verified
                .manifest
                .tools
                .iter()
                .map(|t| (t.name.clone(), t.annotations))
                .collect(),
            warnings,
            raw_warnings: verified.warnings.clone(),
        };
        self.previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(preview_id, verified);
        Ok(preview)
    }

    pub async fn install_package(
        &self,
        preview_id: &str,
        decisions: PermissionDecisions,
    ) -> Result<PluginInfo, CoreError> {
        let verified = self
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(preview_id)
            .ok_or_else(|| CoreError::NotFound(format!("preview '{preview_id}'")))?;

        let approved = ApprovedCapabilities {
            network: decisions.network && !verified.manifest.permissions.network.is_empty(),
            storage: decisions.storage && verified.manifest.permissions.storage.is_some(),
            notifications: decisions.notifications && verified.manifest.permissions.notifications,
        };

        // Validate compilation, static imports, and runtime tool-list parity before persisting
        let tools = self
            .runtime
            .load_plugin(verified.manifest.clone(), &verified.wasm_bytes, approved)
            .await?;

        let wasm_path = self.plugin_wasm_path(&verified.manifest.id);
        std::fs::write(&wasm_path, &verified.wasm_bytes)?;

        let now = now_unix_secs();
        let manifest_json = serde_json::to_string(&verified.manifest)
            .map_err(|e| CoreError::Invalid(e.to_string()))?;
        let plugin_id = verified.manifest.id.clone();
        let version = verified.manifest.version.to_string();
        let name = verified.manifest.name.clone();
        let publisher_key = verified.publisher_key.clone().unwrap_or_default();
        let wasm_sha256 = verified.wasm_sha256.clone();

        {
            let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
            store.upsert_plugin(&PluginRecord {
                id: plugin_id.clone(),
                version: version.clone(),
                name: name.clone(),
                publisher_key: publisher_key.clone(),
                wasm_sha256: wasm_sha256.clone(),
                manifest_json,
                enabled: true,
                installed_at: now,
                updated_at: now,
            })?;
            store.set_plugin_permission(&plugin_id, "network", approved.network)?;
            store.set_plugin_permission(&plugin_id, "storage", approved.storage)?;
            store.set_plugin_permission(&plugin_id, "notifications", approved.notifications)?;
        }

        let tool_count = tools.len();
        self.shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(plugin_id.clone(), (verified.manifest, tools));
        self.shared.platform.on_event(CoreEvent::PluginInstalled {
            id: plugin_id.clone(),
            version: version.clone(),
        });
        let _ = self.shared.list_changed_tx.send("*".to_string());

        Ok(PluginInfo {
            id: plugin_id,
            version,
            name,
            enabled: true,
            publisher_key,
            wasm_sha256,
            tool_count,
        })
    }

    pub async fn install_package_direct(
        &self,
        bytes: &[u8],
        decisions: PermissionDecisions,
    ) -> Result<PluginInfo, CoreError> {
        let preview = self.inspect_package(bytes)?;
        self.install_package(&preview.preview_id, decisions).await
    }

    pub fn list_plugins(&self) -> Result<Vec<PluginInfo>, CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        let loaded = self
            .shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let records = store.list_plugins()?;
        Ok(records
            .into_iter()
            .map(|p| {
                let tool_count = loaded.get(&p.id).map_or(0, |(_, t)| t.len());
                PluginInfo {
                    id: p.id,
                    version: p.version,
                    name: p.name,
                    enabled: p.enabled,
                    publisher_key: p.publisher_key,
                    wasm_sha256: p.wasm_sha256,
                    tool_count,
                }
            })
            .collect())
    }

    pub async fn set_plugin_enabled(&self, id: &str, enabled: bool) -> Result<(), CoreError> {
        let rec = {
            let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
            store.set_plugin_enabled(id, enabled, now_unix_secs())?;
            store
                .get_plugin(id)?
                .ok_or_else(|| CoreError::NotFound(format!("plugin '{id}'")))?
        };
        if enabled {
            self.load_stored_plugin(&rec).await?;
        } else {
            self.runtime.unload_plugin(id);
            self.shared
                .loaded_tools
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
        }
        self.shared
            .platform
            .on_event(CoreEvent::PluginEnabledChanged {
                id: id.to_string(),
                enabled,
            });
        let _ = self.shared.list_changed_tx.send("*".to_string());
        Ok(())
    }

    pub fn uninstall_plugin(&self, id: &str) -> Result<(), CoreError> {
        self.runtime.unload_plugin(id);
        self.shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_plugin(id)?;
        let wasm_path = self.plugin_wasm_path(id);
        if wasm_path.exists() {
            let _ = std::fs::remove_file(wasm_path);
        }
        let _ = self.shared.list_changed_tx.send("*".to_string());
        Ok(())
    }

    pub fn set_tool_policy(
        &self,
        scope: PolicyScope,
        plugin_id: &str,
        tool: &str,
        rule: PolicyRule,
    ) -> Result<(), CoreError> {
        let (policy_str, until_ts) = encode_policy_rule(rule);
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_tool_policy(&ToolPolicyRecord {
                scope: scope.to_db_key(),
                plugin_id: plugin_id.to_string(),
                tool: tool.to_string(),
                policy: policy_str,
                until_ts,
            })?;
        let target = match scope {
            PolicyScope::Profile(slug) => slug,
            _ => "*".to_string(),
        };
        let _ = self.shared.list_changed_tx.send(target);
        Ok(())
    }

    pub fn delete_tool_policy(
        &self,
        scope: PolicyScope,
        plugin_id: &str,
        tool: &str,
    ) -> Result<(), CoreError> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_tool_policy(&scope.to_db_key(), plugin_id, tool)?;
        let target = match scope {
            PolicyScope::Profile(slug) => slug,
            _ => "*".to_string(),
        };
        let _ = self.shared.list_changed_tx.send(target);
        Ok(())
    }

    pub fn list_tool_policies(&self) -> Result<Vec<ToolPolicyRecord>, CoreError> {
        Ok(self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .list_tool_policies()?)
    }

    pub fn get_plugin_detail(&self, id: &str) -> Result<PluginDetail, CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        let rec = store
            .get_plugin(id)?
            .ok_or_else(|| CoreError::NotFound(format!("plugin '{id}'")))?;
        let manifest = Manifest::from_json_str(&rec.manifest_json)?;
        let perms: BTreeMap<String, bool> =
            store.list_plugin_permissions(id)?.into_iter().collect();
        let configured_secrets: BTreeSet<String> =
            store.secret_list_keys(id)?.into_iter().collect();
        let config_json = store
            .get_plugin_config(id)?
            .unwrap_or_else(|| "{}".to_string());
        let policies: BTreeMap<String, ToolPolicyRecord> = store
            .list_tool_policies()?
            .into_iter()
            .filter(|tp| tp.scope == "global" && tp.plugin_id == id)
            .map(|tp| (tp.tool.clone(), tp))
            .collect();
        drop(store);

        let secrets = manifest
            .secrets
            .iter()
            .map(|s| PluginSecretInfo {
                key: s.key.clone(),
                label: s.label.clone(),
                required: s.required,
                configured: configured_secrets.contains(&s.key),
            })
            .collect();

        let policy_str = |p: DefaultPolicy| match p {
            DefaultPolicy::Allow => "allow",
            DefaultPolicy::Ask => "ask",
            DefaultPolicy::Deny => "deny",
        };
        let tools = manifest
            .tools
            .iter()
            .map(|t| {
                let effective = manifest
                    .effective_default_policy(&t.name)
                    .unwrap_or(DefaultPolicy::Ask);
                let global = policies.get(&t.name);
                PluginToolInfo {
                    name: t.name.clone(),
                    title: t.title.clone(),
                    description: t.description.clone(),
                    read_only_hint: t.annotations.read_only_hint,
                    destructive_hint: t.annotations.destructive_hint,
                    idempotent_hint: t.annotations.idempotent_hint,
                    open_world_hint: t.annotations.open_world_hint,
                    default_policy: policy_str(t.default_policy).to_string(),
                    effective_default_policy: policy_str(effective).to_string(),
                    global_policy: global.map(|g| g.policy.clone()),
                    global_until_ts: global.and_then(|g| g.until_ts),
                }
            })
            .collect();

        Ok(PluginDetail {
            id: rec.id,
            version: rec.version,
            name: rec.name,
            description: manifest.description,
            enabled: rec.enabled,
            publisher_key: rec.publisher_key,
            wasm_sha256: rec.wasm_sha256,
            config_schema_json: manifest
                .config_schema
                .as_ref()
                .and_then(|v| serde_json::to_string(v).ok()),
            config_json,
            declared_network_hosts: manifest
                .permissions
                .network
                .iter()
                .map(|n| n.host.clone())
                .collect(),
            approved_network: *perms.get("network").unwrap_or(&false),
            requests_storage: manifest.permissions.storage.is_some(),
            approved_storage: *perms.get("storage").unwrap_or(&false),
            requests_notifications: manifest.permissions.notifications,
            approved_notifications: *perms.get("notifications").unwrap_or(&false),
            secrets,
            tools,
        })
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), CoreError> {
        if id == DEFAULT_PROFILE_ID || id == DEFAULT_PROFILE_SLUG {
            return Err(CoreError::Invalid(
                "cannot delete the default profile".into(),
            ));
        }
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_profile(id)?;
        let _ = self.shared.list_changed_tx.send("*".to_string());
        Ok(())
    }

    pub async fn on_push(
        self: &Arc<Self>,
        data: std::collections::HashMap<String, String>,
    ) -> Result<(), CoreError> {
        if data.get("t").map(String::as_str) != Some("wake") {
            return Ok(());
        }
        let Some(relay) = self.relay_url() else {
            return Err(CoreError::Invalid(
                "cannot handle wake push: no relay URL registered".into(),
            ));
        };
        if self.active_tunnel_sender().is_some() {
            self.trigger_reconnect();
        } else {
            let _ = self.connect_tunnel(&relay).await?;
        }
        Ok(())
    }

    pub fn set_plugin_config(&self, id: &str, config_json: &str) -> Result<(), CoreError> {
        let value: Value =
            serde_json::from_str(config_json).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        let plugin = store
            .get_plugin(id)?
            .ok_or_else(|| CoreError::NotFound(format!("plugin '{id}'")))?;
        let manifest = Manifest::from_json_str(&plugin.manifest_json)?;
        manifest.validate_config(&value)?;
        store.set_plugin_config(id, config_json)?;
        Ok(())
    }

    pub fn set_plugin_secret(&self, id: &str, key: &str, value: &str) -> Result<(), CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        let plugin = store
            .get_plugin(id)?
            .ok_or_else(|| CoreError::NotFound(format!("plugin '{id}'")))?;
        let manifest = Manifest::from_json_str(&plugin.manifest_json)?;
        if !manifest.secrets.iter().any(|s| s.key == key) {
            return Err(CoreError::Invalid(format!(
                "secret '{key}' is not declared in plugin '{id}' manifest"
            )));
        }
        store.secret_set(id, key, value, &self.shared.sealer)?;
        Ok(())
    }

    pub fn list_profiles(&self) -> Result<Vec<ProfileInfo>, CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        let profiles = store.list_profiles()?;
        let mut out = Vec::with_capacity(profiles.len());
        for p in profiles {
            let plugin_ids = store.list_profile_plugins(&p.id)?;
            out.push(ProfileInfo {
                id: p.id,
                slug: p.slug,
                name: p.name,
                plugin_ids,
            });
        }
        Ok(out)
    }

    pub fn upsert_profile(
        &self,
        id: &str,
        slug: &str,
        name: &str,
    ) -> Result<ProfileInfo, CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        store.upsert_profile(&ProfileRecord {
            id: id.to_string(),
            slug: slug.to_string(),
            name: name.to_string(),
        })?;
        let plugin_ids = store.list_profile_plugins(id)?;
        drop(store);
        let _ = self.shared.list_changed_tx.send(slug.to_string());
        Ok(ProfileInfo {
            id: id.to_string(),
            slug: slug.to_string(),
            name: name.to_string(),
            plugin_ids,
        })
    }

    pub fn set_profile_plugins(
        &self,
        profile_id: &str,
        plugin_ids: &[String],
    ) -> Result<(), CoreError> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_profile_plugins(profile_id, plugin_ids)?;
        let _ = self.shared.list_changed_tx.send("*".to_string());
        Ok(())
    }

    pub fn create_grant(
        &self,
        client_id: &str,
        client_name: Option<String>,
        profile_id: &str,
        scopes: Vec<String>,
        ttl_secs: i64,
    ) -> Result<GrantInfo, CoreError> {
        let now = now_unix_secs();
        let id = format!("g_{}", Ulid::generate());
        let rec = GrantRecord {
            id: id.clone(),
            client_id: client_id.to_string(),
            client_name,
            profile_id: profile_id.to_string(),
            scopes,
            created_at: now,
            expires_at: now.saturating_add(ttl_secs),
            revoked_at: None,
        };
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upsert_grant(&rec)?;
        Ok(record_to_grant_info(rec))
    }

    pub fn list_grants(&self) -> Result<Vec<GrantInfo>, CoreError> {
        Ok(self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .list_grants()?
            .into_iter()
            .map(record_to_grant_info)
            .collect())
    }

    pub fn revoke_grant(&self, id: &str) -> Result<(), CoreError> {
        self.shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revoke_grant(id, now_unix_secs())?;
        if let Some(sender) = self.active_tunnel_sender() {
            let frame = yadori_proto::Frame::new(yadori_proto::FrameBody::Revoke {
                grant_id: id.to_string(),
            });
            self.record_frame("out", &frame);
            let _ = sender.try_send(frame);
        }
        self.shared
            .platform
            .on_event(CoreEvent::GrantRevoked { id: id.to_string() });
        Ok(())
    }

    pub fn resolve_approval(&self, id: &str, decision: ApprovalDecision) {
        if let Some(tx) = self
            .shared
            .pending_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
        {
            let _ = tx.send(decision);
        }
    }

    pub fn resolve_consent(&self, id: &str, approved: bool) {
        if let Some(tx) = self
            .shared
            .pending_consents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
        {
            let _ = tx.send(approved);
        }
    }

    pub fn query_audit(&self, q: &AuditQuery) -> Result<Vec<AuditEntry>, CoreError> {
        Ok(self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audit_query(q)?)
    }

    pub fn export_audit_jsonl(&self, q: &AuditQuery) -> Result<String, CoreError> {
        Ok(self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audit_export_jsonl(q)?)
    }

    pub fn prune_audit(&self, cutoff_ts: i64) -> Result<usize, CoreError> {
        Ok(self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audit_prune_before(cutoff_ts)?)
    }

    fn plugin_wasm_path(&self, plugin_id: &str) -> PathBuf {
        self.config
            .data_dir
            .join("plugins")
            .join(format!("{plugin_id}.wasm"))
    }

    async fn load_stored_plugin(&self, rec: &PluginRecord) -> Result<(), CoreError> {
        let manifest = Manifest::from_json_str(&rec.manifest_json)?;
        let perms: BTreeMap<String, bool> = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .list_plugin_permissions(&rec.id)?
            .into_iter()
            .collect();
        let approved = ApprovedCapabilities {
            network: *perms.get("network").unwrap_or(&false),
            storage: *perms.get("storage").unwrap_or(&false),
            notifications: *perms.get("notifications").unwrap_or(&false),
        };
        let wasm = std::fs::read(self.plugin_wasm_path(&rec.id))?;
        let tools = self
            .runtime
            .load_plugin(manifest.clone(), &wasm, approved)
            .await?;
        self.shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(rec.id.clone(), (manifest, tools));
        Ok(())
    }

    fn build_policy_state(&self) -> Result<PolicyState, CoreError> {
        let mut state = PolicyState {
            ask_timeout: self.config.ask_timeout,
            ..Default::default()
        };
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        for g in store.list_grants()? {
            let scopes: BTreeSet<GrantScope> = g
                .scopes
                .iter()
                .filter_map(|s| match s.as_str() {
                    "tools:read" => Some(GrantScope::ToolsRead),
                    "tools:write" => Some(GrantScope::ToolsWrite),
                    _ => None,
                })
                .collect();
            state.grants.insert(
                g.id.clone(),
                GrantState {
                    id: g.id,
                    client_id: g.client_id,
                    profile_id: g.profile_id,
                    scopes,
                    expires_at: g.expires_at,
                    revoked: g.revoked_at.is_some(),
                },
            );
        }
        for p in store.list_plugins()? {
            if p.enabled {
                state.enabled_plugins.insert(p.id);
            }
        }
        for prof in store.list_profiles()? {
            let assigned: BTreeSet<String> =
                store.list_profile_plugins(&prof.id)?.into_iter().collect();
            state.profile_plugins.insert(prof.id, assigned);
        }
        for tp in store.list_tool_policies()? {
            let rule = decode_policy_rule(&tp.policy, tp.until_ts);
            let key = ToolKey::new(tp.plugin_id, tp.tool);
            if tp.scope == "global" {
                state.user_policies.insert(key, rule);
            } else if let Some(pid) = tp.scope.strip_prefix("profile:") {
                state.profile_overrides.insert((pid.to_string(), key), rule);
            } else if let Some(cid) = tp.scope.strip_prefix("client:") {
                state.client_overrides.insert((cid.to_string(), key), rule);
            }
        }
        drop(store);

        let loaded = self
            .shared
            .loaded_tools
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (plugin_id, (manifest, _)) in loaded.iter() {
            for t in &manifest.tools {
                let rule = match manifest
                    .effective_default_policy(&t.name)
                    .unwrap_or(DefaultPolicy::Ask)
                {
                    DefaultPolicy::Allow => PolicyRule::Allow,
                    DefaultPolicy::Ask => PolicyRule::Ask,
                    DefaultPolicy::Deny => PolicyRule::Deny,
                };
                state
                    .manifest_defaults
                    .insert(ToolKey::new(plugin_id.clone(), t.name.clone()), rule);
            }
        }
        Ok(state)
    }

    pub fn build_profile_catalog(&self, profile: &str) -> Result<Catalog, CoreError> {
        let profile_id = self.resolve_profile_id(profile)?;
        let state = self.build_policy_state()?;
        let snapshot: Vec<(String, RtToolDef)> = {
            let loaded = self
                .shared
                .loaded_tools
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let assigned = state.profile_plugins.get(&profile_id);
            let mut items = Vec::new();
            for (plugin_id, (_, tools)) in loaded.iter() {
                if !state.enabled_plugins.contains(plugin_id) {
                    continue;
                }
                if !assigned.is_some_and(|set| set.contains(plugin_id)) {
                    continue;
                }
                for t in tools {
                    items.push((plugin_id.clone(), t.clone()));
                }
            }
            items
        };

        let now = now_unix_secs();
        let is_denied_rule = |r: Option<&PolicyRule>| match r {
            Some(PolicyRule::Deny) => true,
            Some(PolicyRule::AllowUntil {
                expires_at,
                fallback: FallbackPolicy::Deny,
            }) => now >= *expires_at,
            _ => false,
        };
        let mut out = Vec::new();
        for (plugin_id, t) in snapshot {
            let key = ToolKey::new(plugin_id.clone(), t.name.clone());
            let profile_rule = state
                .profile_overrides
                .get(&(profile_id.clone(), key.clone()));
            let global_rule = state.user_policies.get(&key);
            let default_rule = state.manifest_defaults.get(&key);
            // Security invariant: deny always wins across all layers.
            let denied = is_denied_rule(profile_rule)
                || is_denied_rule(global_rule)
                || is_denied_rule(default_rule);
            if denied {
                continue;
            }
            let input_schema = serde_json::from_str(&t.input_schema)
                .unwrap_or_else(|_| serde_json::json!({ "type": "object" }));
            let output_schema = t
                .output_schema
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok());
            out.push(PublicTool {
                name: public_tool_name(&plugin_id, &t.name),
                title: t.title,
                description: t.description,
                input_schema,
                output_schema,
                annotations: PublicToolAnnotations {
                    read_only_hint: t.annotations.read_only,
                    destructive_hint: t.annotations.destructive,
                    idempotent_hint: t.annotations.idempotent,
                    open_world_hint: t.annotations.open_world,
                },
            });
        }
        Ok(Catalog::from_tools(out))
    }

    fn record_audit(&self, entry: NewAuditEntry) {
        let _ = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audit_append(&entry);
    }

    fn resolve_profile_id(&self, profile_slug_or_id: &str) -> Result<String, CoreError> {
        let store = self.shared.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = store.get_profile_by_slug(profile_slug_or_id)? {
            return Ok(p.id);
        }
        Ok(profile_slug_or_id.to_string())
    }
}

impl McpBackend for YadoriCore {
    fn list_catalog<'a>(
        &'a self,
        profile: &'a str,
        client_id: &'a str,
        grant_id: &'a str,
    ) -> BoxFuture<'a, Result<Catalog, CallDispatchError>> {
        Box::pin(async move {
            let profile_id = self
                .resolve_profile_id(profile)
                .map_err(|e| CallDispatchError::app(AppErrorCode::Internal, e.to_string()))?;
            let state = self
                .build_policy_state()
                .map_err(|e| CallDispatchError::app(AppErrorCode::Internal, e.to_string()))?;
            let now = now_unix_secs();

            let snapshot: Vec<(String, RtToolDef)> = {
                let loaded = self
                    .shared
                    .loaded_tools
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let assigned = state.profile_plugins.get(&profile_id);
                let mut items = Vec::new();
                for (plugin_id, (_, tools)) in loaded.iter() {
                    if !state.enabled_plugins.contains(plugin_id) {
                        continue;
                    }
                    if !assigned.is_some_and(|set| set.contains(plugin_id)) {
                        continue;
                    }
                    for t in tools {
                        items.push((plugin_id.clone(), t.clone()));
                    }
                }
                items
            };

            let mut out = Vec::new();
            for (plugin_id, t) in snapshot {
                let decision = decide(
                    &DecisionInput {
                        client_id: client_id.to_string(),
                        grant_id: grant_id.to_string(),
                        profile_id: profile_id.clone(),
                        plugin_id: plugin_id.clone(),
                        tool: t.name.clone(),
                        annotations: PolicyAnnotations {
                            read_only: t.annotations.read_only,
                            destructive: t.annotations.destructive,
                            idempotent: t.annotations.idempotent,
                            open_world: t.annotations.open_world,
                        },
                    },
                    &state,
                    now,
                );
                if matches!(decision, Decision::Deny { .. }) {
                    continue;
                }
                let input_schema = serde_json::from_str(&t.input_schema)
                    .unwrap_or_else(|_| serde_json::json!({ "type": "object" }));
                let output_schema = t
                    .output_schema
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok());
                out.push(PublicTool {
                    name: public_tool_name(&plugin_id, &t.name),
                    title: t.title,
                    description: t.description,
                    input_schema,
                    output_schema,
                    annotations: PublicToolAnnotations {
                        read_only_hint: t.annotations.read_only,
                        destructive_hint: t.annotations.destructive,
                        idempotent_hint: t.annotations.idempotent,
                        open_world_hint: t.annotations.open_world,
                    },
                });
            }
            Ok(Catalog::from_tools(out))
        })
    }

    fn call_tool<'a>(
        &'a self,
        req: ToolCallRequest,
    ) -> BoxFuture<'a, Result<ToolCallOutcome, CallDispatchError>> {
        Box::pin(async move {
            let now = now_unix_secs();
            let profile_id = self
                .resolve_profile_id(&req.profile)
                .map_err(|e| CallDispatchError::app(AppErrorCode::Internal, e.to_string()))?;

            // Locate tool definition & annotations
            let tool_def = {
                let loaded = self
                    .shared
                    .loaded_tools
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let Some((_, tools)) = loaded.get(&req.plugin_id) else {
                    self.record_audit(NewAuditEntry {
                        ts: now,
                        request_id: req.request_id.clone(),
                        client_id: Some(req.client_id.clone()),
                        profile_id: Some(profile_id),
                        plugin_id: Some(req.plugin_id.clone()),
                        tool: Some(req.tool_name.clone()),
                        decision: "deny".into(),
                        reason: Some("plugin_not_loaded".into()),
                        status: Some("error".into()),
                        ..Default::default()
                    });
                    return Err(CallDispatchError::UnknownTool(public_tool_name(
                        &req.plugin_id,
                        &req.tool_name,
                    )));
                };
                tools.iter().find(|t| t.name == req.tool_name).cloned()
            };
            let Some(tool_def) = tool_def else {
                return Err(CallDispatchError::UnknownTool(public_tool_name(
                    &req.plugin_id,
                    &req.tool_name,
                )));
            };

            // Rate limit check
            if let Err(reason) = self
                .shared
                .rate_limiter
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .check_and_record(&req.client_id, &req.plugin_id, &req.tool_name, now)
            {
                self.record_audit(NewAuditEntry {
                    ts: now,
                    request_id: req.request_id,
                    client_id: Some(req.client_id),
                    profile_id: Some(profile_id),
                    plugin_id: Some(req.plugin_id),
                    tool: Some(req.tool_name),
                    decision: "deny".into(),
                    reason: Some(format!("{reason:?}")),
                    status: Some("rate_limited".into()),
                    ..Default::default()
                });
                return Err(CallDispatchError::app(
                    AppErrorCode::RateLimited,
                    "rate limit exceeded",
                ));
            }

            // Policy decision (deny always wins)
            let state = self
                .build_policy_state()
                .map_err(|e| CallDispatchError::app(AppErrorCode::Internal, e.to_string()))?;
            let decision = decide(
                &DecisionInput {
                    client_id: req.client_id.clone(),
                    grant_id: req.grant_id.clone(),
                    profile_id: profile_id.clone(),
                    plugin_id: req.plugin_id.clone(),
                    tool: req.tool_name.clone(),
                    annotations: PolicyAnnotations {
                        read_only: tool_def.annotations.read_only,
                        destructive: tool_def.annotations.destructive,
                        idempotent: tool_def.annotations.idempotent,
                        open_world: tool_def.annotations.open_world,
                    },
                },
                &state,
                now,
            );

            let audit_reason = match decision {
                Decision::Allow { reason } => format!("{reason:?}"),
                Decision::Deny { reason } => {
                    let code = match reason {
                        Reason::GrantMissing
                        | Reason::GrantRevoked
                        | Reason::GrantExpired
                        | Reason::GrantMismatch => AppErrorCode::GrantInvalid,
                        Reason::PluginDisabled => AppErrorCode::PluginDisabled,
                        _ => AppErrorCode::PolicyDenied,
                    };
                    self.record_audit(NewAuditEntry {
                        ts: now,
                        request_id: req.request_id,
                        client_id: Some(req.client_id),
                        profile_id: Some(profile_id),
                        plugin_id: Some(req.plugin_id),
                        tool: Some(req.tool_name),
                        decision: "deny".into(),
                        reason: Some(format!("{reason:?}")),
                        status: Some(code.as_str().into()),
                        ..Default::default()
                    });
                    return Err(CallDispatchError::app(
                        code,
                        format!("policy denied: {reason:?}"),
                    ));
                }
                Decision::Ask { reason, timeout } => {
                    let approval_id = format!("apr_{}", Ulid::generate());
                    let (tx, rx) = oneshot::channel();
                    self.shared
                        .pending_approvals
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(approval_id.clone(), tx);
                    self.shared.platform.request_approval(ApprovalRequest {
                        id: approval_id.clone(),
                        request_id: req.request_id.clone(),
                        client_id: req.client_id.clone(),
                        profile_id: profile_id.clone(),
                        plugin_id: req.plugin_id.clone(),
                        tool: req.tool_name.clone(),
                        reason: format!("{reason:?}"),
                        timeout_secs: timeout.as_secs(),
                    });
                    match tokio::time::timeout(timeout, rx).await {
                        Ok(Ok(ApprovalDecision::AllowOnce)) => "approved_once".to_string(),
                        Ok(Ok(ApprovalDecision::AllowForHour)) => {
                            if let Ok(rule) =
                                PolicyRule::allow_until(now_unix_secs(), 3600, FallbackPolicy::Ask)
                            {
                                let _ = self.set_tool_policy(
                                    PolicyScope::Client(req.client_id.clone()),
                                    &req.plugin_id,
                                    &req.tool_name,
                                    rule,
                                );
                            }
                            "approved_1h".to_string()
                        }
                        Ok(Ok(ApprovalDecision::Deny)) | Ok(Err(_)) => {
                            self.record_audit(NewAuditEntry {
                                ts: now,
                                request_id: req.request_id,
                                client_id: Some(req.client_id),
                                profile_id: Some(profile_id),
                                plugin_id: Some(req.plugin_id),
                                tool: Some(req.tool_name),
                                decision: "ask_rejected".into(),
                                reason: Some("approval_rejected".into()),
                                status: Some("approval_rejected".into()),
                                ..Default::default()
                            });
                            return Err(CallDispatchError::app(
                                AppErrorCode::ApprovalRejected,
                                "user rejected tool execution",
                            ));
                        }
                        Err(_) => {
                            self.shared
                                .pending_approvals
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .remove(&approval_id);
                            self.record_audit(NewAuditEntry {
                                ts: now,
                                request_id: req.request_id,
                                client_id: Some(req.client_id),
                                profile_id: Some(profile_id),
                                plugin_id: Some(req.plugin_id),
                                tool: Some(req.tool_name),
                                decision: "ask_timeout".into(),
                                reason: Some("approval_timeout".into()),
                                status: Some("approval_timeout".into()),
                                ..Default::default()
                            });
                            return Err(CallDispatchError::app(
                                AppErrorCode::ApprovalTimeout,
                                "approval request timed out",
                            ));
                        }
                    }
                }
            };

            // Route progress notifications
            if let Some(ref ptx) = req.progress_tx {
                self.shared
                    .progress_routes
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(req.request_id.clone(), ptx.clone());
            }

            let cancel = CancelHandle::new();
            let cancel_watcher_stop = Arc::new(AtomicBool::new(false));
            let watcher_flag = Arc::clone(&req.cancel);
            let watcher_cancel = cancel.clone();
            let watcher_stop = Arc::clone(&cancel_watcher_stop);
            let watcher = tokio::spawn(async move {
                while !watcher_stop.load(Ordering::Relaxed) {
                    if watcher_flag.load(Ordering::Relaxed) {
                        watcher_cancel.cancel();
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            });

            let exec = self
                .runtime
                .call_tool(
                    &req.plugin_id,
                    &req.tool_name,
                    &req.arguments,
                    RtCallContext {
                        request_id: req.request_id.clone(),
                        client_id: req.client_id.clone(),
                        profile: profile_id.clone(),
                        locale: req.locale,
                    },
                    cancel,
                )
                .await;

            cancel_watcher_stop.store(true, Ordering::Relaxed);
            watcher.abort();
            self.shared
                .progress_routes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&req.request_id);

            match exec {
                Ok(outcome) => {
                    let egress_json = if outcome.egress_logs.is_empty() {
                        None
                    } else {
                        serde_json::to_string(&outcome.egress_logs).ok()
                    };
                    let duration_ms = outcome.duration.as_millis() as i64;
                    match outcome.result {
                        Ok(res) => {
                            self.record_audit(NewAuditEntry {
                                ts: now,
                                request_id: req.request_id,
                                client_id: Some(req.client_id),
                                profile_id: Some(profile_id),
                                plugin_id: Some(req.plugin_id),
                                tool: Some(req.tool_name),
                                decision: "allow".into(),
                                reason: Some(audit_reason),
                                duration_ms: Some(duration_ms),
                                status: Some(if res.is_error { "tool_error" } else { "ok" }.into()),
                                output_bytes: Some(outcome.output_bytes as i64),
                                egress_json,
                                ..Default::default()
                            });
                            Ok(ToolCallOutcome {
                                content: res
                                    .content
                                    .into_iter()
                                    .map(|c| match c {
                                        RtContent::Text(s) => ToolContent::Text(s),
                                        RtContent::Json(s) => ToolContent::Json(s),
                                        RtContent::Image { mime, data } => {
                                            ToolContent::Image { mime, data }
                                        }
                                        RtContent::ResourceLink { uri, name } => {
                                            ToolContent::ResourceLink { uri, name }
                                        }
                                    })
                                    .collect(),
                                structured: res
                                    .structured
                                    .and_then(|s| serde_json::from_str(&s).ok()),
                                is_error: res.is_error,
                            })
                        }
                        Err(err) => {
                            let (code, msg) = match err {
                                RtToolError::InvalidInput(m) => (AppErrorCode::Internal, m),
                                RtToolError::NotConfigured(m) => {
                                    (AppErrorCode::PluginNotConfigured, m)
                                }
                                RtToolError::Upstream(m) => (
                                    if m.to_ascii_lowercase().contains("denied") {
                                        AppErrorCode::EgressDenied
                                    } else {
                                        AppErrorCode::Internal
                                    },
                                    m,
                                ),
                                RtToolError::Internal(m) => (AppErrorCode::Internal, m),
                            };
                            self.record_audit(NewAuditEntry {
                                ts: now,
                                request_id: req.request_id,
                                client_id: Some(req.client_id),
                                profile_id: Some(profile_id),
                                plugin_id: Some(req.plugin_id),
                                tool: Some(req.tool_name),
                                decision: "allow".into(),
                                reason: Some(audit_reason),
                                duration_ms: Some(duration_ms),
                                status: Some(code.as_str().into()),
                                egress_json,
                                ..Default::default()
                            });
                            Err(CallDispatchError::app(code, msg))
                        }
                    }
                }
                Err(err) => {
                    let code = runtime_error_code(&err);
                    self.record_audit(NewAuditEntry {
                        ts: now,
                        request_id: req.request_id,
                        client_id: Some(req.client_id),
                        profile_id: Some(profile_id),
                        plugin_id: Some(req.plugin_id),
                        tool: Some(req.tool_name),
                        decision: "allow".into(),
                        reason: Some(audit_reason),
                        status: Some(code.as_str().into()),
                        ..Default::default()
                    });
                    Err(CallDispatchError::app(code, err.to_string()))
                }
            }
        })
    }

    fn subscribe_list_changed(&self) -> broadcast::Receiver<String> {
        self.shared.list_changed_tx.subscribe()
    }
}

fn runtime_error_code(err: &RuntimeError) -> AppErrorCode {
    match err {
        RuntimeError::PluginDisabled(_) => AppErrorCode::PluginDisabled,
        RuntimeError::Busy => AppErrorCode::Busy,
        RuntimeError::Timeout | RuntimeError::Cancelled => AppErrorCode::Timeout,
        RuntimeError::MemoryLimit(_) => AppErrorCode::MemoryLimit,
        RuntimeError::OutputTooLarge { .. } => AppErrorCode::OutputTooLarge,
        _ => AppErrorCode::Internal,
    }
}

fn encode_policy_rule(rule: PolicyRule) -> (String, Option<i64>) {
    match rule {
        PolicyRule::Allow => ("allow".into(), None),
        PolicyRule::Ask => ("ask".into(), None),
        PolicyRule::Deny => ("deny".into(), None),
        PolicyRule::AllowUntil {
            expires_at,
            fallback,
        } => {
            let tag = match fallback {
                FallbackPolicy::Ask => "allow_until_ask",
                FallbackPolicy::Deny => "allow_until_deny",
            };
            (tag.into(), Some(expires_at))
        }
    }
}

fn decode_policy_rule(policy: &str, until_ts: Option<i64>) -> PolicyRule {
    match (policy, until_ts) {
        ("allow", _) => PolicyRule::Allow,
        ("deny", _) => PolicyRule::Deny,
        ("allow_until_ask", Some(exp)) => PolicyRule::AllowUntil {
            expires_at: exp,
            fallback: FallbackPolicy::Ask,
        },
        ("allow_until_deny", Some(exp)) => PolicyRule::AllowUntil {
            expires_at: exp,
            fallback: FallbackPolicy::Deny,
        },
        ("allow_until", Some(exp)) => PolicyRule::AllowUntil {
            expires_at: exp,
            fallback: FallbackPolicy::Ask,
        },
        _ => PolicyRule::Ask,
    }
}

fn record_to_grant_info(g: GrantRecord) -> GrantInfo {
    GrantInfo {
        id: g.id,
        client_id: g.client_id,
        client_name: g.client_name,
        profile_id: g.profile_id,
        scopes: g.scopes,
        created_at: g.created_at,
        expires_at: g.expires_at,
        revoked_at: g.revoked_at,
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
