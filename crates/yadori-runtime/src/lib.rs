pub mod config;
pub mod egress;
mod host;
pub mod inspect;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::sync::Semaphore;
use wasmtime::component::{Component, InstancePre};
use wasmtime::{Config, Engine, Store, StoreLimitsBuilder, UpdateDeadline};
use yadori_manifest::{Manifest, ManifestError, RuntimeToolDef};

pub use config::{ExecutionMode, RuntimeConfig};
pub use egress::{
    DnsResolver, EgressError, EgressLogEntry, HickoryDnsResolver, HttpBackend, MockHttpBackend,
    OutgoingHttpRequest, ReqwestHttpBackend, StaticDnsResolver, is_globally_routable_ip,
};
pub use host::{HostCallbacks, HostState, WitLogLevel};
pub use inspect::{
    ApprovedCapabilities, ComponentInterfaceSummary, InspectError, inspect_component_imports,
    inspect_wasm_interfaces,
};

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("wasmtime error: {0}")]
    Wasmtime(String),
    #[error("inspection rejected plugin: {0}")]
    Inspect(#[from] InspectError),
    #[error("manifest validation failed: {0}")]
    Manifest(#[from] ManifestError),
    #[error("plugin '{0}' is not loaded")]
    PluginNotLoaded(String),
    #[error("plugin '{0}' is disabled (auto-disabled after repeated traps)")]
    PluginDisabled(String),
    #[error("runtime busy; concurrency limit reached")]
    Busy,
    #[error("plugin execution timed out")]
    Timeout,
    #[error("plugin execution cancelled")]
    Cancelled,
    #[error("plugin exceeded memory limit ({0} MB)")]
    MemoryLimit(u32),
    #[error("plugin output exceeded limit ({max_bytes} bytes, got {actual_bytes} bytes)")]
    OutputTooLarge {
        actual_bytes: usize,
        max_bytes: usize,
    },
    #[error("plugin trapped: {0}")]
    Trap(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallContext {
    pub request_id: String,
    pub client_id: String,
    pub profile: String,
    pub locale: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolAnnotations {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: String,
    pub output_schema: Option<String>,
    pub annotations: ToolAnnotations,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    Text(String),
    Json(String),
    Image { mime: String, data: Vec<u8> },
    ResourceLink { uri: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallResult {
    pub content: Vec<Content>,
    pub structured: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolError {
    InvalidInput(String),
    NotConfigured(String),
    Upstream(String),
    Internal(String),
}

#[derive(Debug, Clone)]
pub struct CallOutcome {
    pub result: Result<CallResult, ToolError>,
    pub egress_logs: Vec<EgressLogEntry>,
    pub output_bytes: usize,
    pub duration: Duration,
}

#[derive(Debug, Clone, Default)]
pub struct CancelHandle {
    cancelled: Arc<AtomicBool>,
}

impl CancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

struct LoadedPlugin {
    manifest: Arc<Manifest>,
    approved: ApprovedCapabilities,
    instance_pre: host::PluginPre<HostState>,
    semaphore: Arc<Semaphore>,
    consecutive_traps: Arc<Mutex<u32>>,
    disabled: Arc<AtomicBool>,
    cache_hit: bool,
}

pub struct PluginRuntime {
    engine: Engine,
    config: RuntimeConfig,
    callbacks: Arc<dyn HostCallbacks>,
    dns: Arc<dyn DnsResolver>,
    http_backend: Arc<dyn HttpBackend>,
    global_sem: Arc<Semaphore>,
    plugins: Mutex<BTreeMap<String, Arc<LoadedPlugin>>>,
    ticker_stop: Arc<AtomicBool>,
    ticker_handle: Option<std::thread::JoinHandle<()>>,
}

impl PluginRuntime {
    pub fn new(
        mut config: RuntimeConfig,
        callbacks: Arc<dyn HostCallbacks>,
        dns: Arc<dyn DnsResolver>,
        http_backend: Arc<dyn HttpBackend>,
    ) -> Result<Self, RuntimeError> {
        let ios_mode = cfg!(target_os = "ios") || config.ios_sandbox_mode;
        if ios_mode {
            config.execution_mode = ExecutionMode::Pulley;
            config.ios_sandbox_mode = true;
        }
        let mut wt_cfg = Config::new();
        wt_cfg.epoch_interruption(true);
        wt_cfg.wasm_component_model(true);
        wt_cfg.wasm_backtrace_details(if config.wasm_backtrace_details {
            wasmtime::WasmBacktraceDetails::Enable
        } else {
            wasmtime::WasmBacktraceDetails::Disable
        });
        if ios_mode {
            wt_cfg.signals_based_traps(false);
            wt_cfg.macos_use_mach_ports(false);
            wt_cfg.memory_reservation(0);
            wt_cfg.memory_guard_size(0);
            wt_cfg.memory_reservation_for_growth(16 * 1024 * 1024);
            wt_cfg.memory_init_cow(false);
        }
        if config.execution_mode == ExecutionMode::Pulley {
            wt_cfg
                .target("pulley64")
                .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;
        } else if config.debug_info {
            wt_cfg.debug_info(true);
        }
        let engine = Engine::new(&wt_cfg).map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;

        let ticker_stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&ticker_stop);
        let tick_engine = engine.clone();
        let tick_period = config.epoch_tick;
        // Dedicated OS thread so a CPU-bound guest on a single-threaded async runtime
        // can never starve epoch advancement.
        let ticker_handle = std::thread::Builder::new()
            .name("yadori-epoch-ticker".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(tick_period);
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    tick_engine.increment_epoch();
                }
            })
            .map_err(|e| RuntimeError::Wasmtime(format!("failed to spawn epoch ticker: {e}")))?;

        Ok(Self {
            engine,
            global_sem: Arc::new(Semaphore::new(config.global_concurrency)),
            config,
            callbacks,
            dns,
            http_backend,
            plugins: Mutex::new(BTreeMap::new()),
            ticker_stop,
            ticker_handle: Some(ticker_handle),
        })
    }

    pub fn execution_mode(&self) -> ExecutionMode {
        self.config.execution_mode
    }

    /// Compiles (or loads from `.cwasm` cache), statically inspects imports, links only
    /// authorized capabilities, calls `list_tools`, and verifies the runtime tool set matches
    /// the manifest before activating the plugin.
    pub async fn load_plugin(
        &self,
        manifest: Manifest,
        wasm_bytes: &[u8],
        approved: ApprovedCapabilities,
    ) -> Result<Vec<ToolDef>, RuntimeError> {
        let _warnings = manifest.validate()?;
        let (component, cache_hit) = self.compile_or_load_cached(wasm_bytes)?;

        // Defense Layer #1: static import inspection
        inspect_component_imports(&self.engine, &component, &manifest, approved)?;

        // Defense Layer #2: link ONLY approved capabilities
        let linker = host::configure_linker(&self.engine, &manifest, approved)
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;
        let raw_pre: InstancePre<HostState> = linker
            .instantiate_pre(&component)
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;
        let instance_pre =
            host::PluginPre::new(raw_pre).map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;

        let plugin = Arc::new(LoadedPlugin {
            manifest: Arc::new(manifest),
            approved,
            instance_pre,
            semaphore: Arc::new(Semaphore::new(self.config.per_plugin_concurrency)),
            consecutive_traps: Arc::new(Mutex::new(0)),
            disabled: Arc::new(AtomicBool::new(false)),
            cache_hit,
        });

        // Verify runtime tool definitions match the manifest before activating
        let tools = self.invoke_list_tools(&plugin).await?;
        let rt_defs: Vec<RuntimeToolDef> = tools
            .iter()
            .map(|t| RuntimeToolDef {
                name: t.name.clone(),
                description: t.description.clone(),
                input_schema: t.input_schema.clone(),
            })
            .collect();
        plugin.manifest.verify_runtime_tools(&rt_defs)?;

        let id = plugin.manifest.id.clone();
        self.plugins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, plugin);
        Ok(tools)
    }

    pub fn last_load_was_cache_hit(&self, plugin_id: &str) -> Option<bool> {
        self.plugins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin_id)
            .map(|p| p.cache_hit)
    }

    pub fn is_plugin_disabled(&self, plugin_id: &str) -> bool {
        self.plugins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin_id)
            .is_some_and(|p| p.disabled.load(Ordering::Relaxed))
    }

    pub fn unload_plugin(&self, plugin_id: &str) {
        self.plugins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(plugin_id);
    }

    pub async fn call_tool(
        &self,
        plugin_id: &str,
        tool_name: &str,
        arguments_json: &str,
        ctx: CallContext,
        cancel: CancelHandle,
    ) -> Result<CallOutcome, RuntimeError> {
        let plugin = self
            .plugins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin_id)
            .cloned()
            .ok_or_else(|| RuntimeError::PluginNotLoaded(plugin_id.to_string()))?;
        if plugin.disabled.load(Ordering::Relaxed) {
            return Err(RuntimeError::PluginDisabled(plugin_id.to_string()));
        }

        let _global_permit = tokio::time::timeout(
            self.config.busy_wait,
            Arc::clone(&self.global_sem).acquire_owned(),
        )
        .await
        .map_err(|_| RuntimeError::Busy)?
        .map_err(|_| RuntimeError::Busy)?;
        let _plugin_permit = tokio::time::timeout(
            self.config.busy_wait,
            Arc::clone(&plugin.semaphore).acquire_owned(),
        )
        .await
        .map_err(|_| RuntimeError::Busy)?
        .map_err(|_| RuntimeError::Busy)?;

        let started = Instant::now();
        let timeout = Duration::from_millis(plugin.manifest.limits.timeout_ms);
        let deadline = started + timeout;
        let memory_bytes = (plugin.manifest.limits.memory_mb as usize) * 1024 * 1024;
        let limits = StoreLimitsBuilder::new()
            .memory_size(memory_bytes)
            .tables(10_000)
            .instances(64)
            .trap_on_grow_failure(true)
            .build();

        let egress_guard =
            if !plugin.manifest.permissions.network.is_empty() && plugin.approved.network {
                Some(Arc::new(egress::EgressGuard::new(
                    Arc::clone(&plugin.manifest),
                    Arc::clone(&self.dns),
                    Arc::clone(&self.http_backend),
                )))
            } else {
                None
            };

        let host_state = HostState::new(
            &plugin.manifest,
            ctx.request_id.clone(),
            Arc::clone(&self.callbacks),
            limits,
            egress_guard.clone(),
            Arc::clone(&cancel.cancelled),
            deadline,
        );

        let mut store = Store::new(&self.engine, host_state);
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|mut store_ctx| {
            let state = store_ctx.data_mut();
            if state.cancelled.load(Ordering::Relaxed) {
                return Err(wasmtime::Error::msg("yadori:cancelled"));
            }
            if Instant::now() >= state.deadline {
                state.timed_out = true;
                return Err(wasmtime::Error::msg("yadori:timeout"));
            }
            Ok(UpdateDeadline::Continue(1))
        });

        let instance = plugin
            .instance_pre
            .instantiate_async(&mut store)
            .await
            .map_err(|e| self.classify_wasm_error(&plugin, &cancel, store.data().timed_out, e))?;

        let wit_ctx = host::WitCallContext {
            request_id: ctx.request_id,
            client_id: ctx.client_id,
            profile: ctx.profile,
            locale: ctx.locale,
        };

        let call_res = instance
            .yadori_plugin_tools()
            .call_call_tool(&mut store, tool_name, arguments_json, &wit_ctx)
            .await;

        let egress_logs = egress_guard.map(|g| g.take_logs()).unwrap_or_default();

        let wit_result = match call_res {
            Ok(r) => r,
            Err(e) => {
                return Err(self.classify_wasm_error(&plugin, &cancel, store.data().timed_out, e));
            }
        };

        // Non-trap call resets consecutive trap counter
        *plugin
            .consecutive_traps
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = 0;

        let max_output_bytes = (plugin.manifest.limits.max_output_kb as usize) * 1024;
        match wit_result {
            Ok(res) => {
                let output_bytes = measure_output_bytes(&res);
                if output_bytes > max_output_bytes {
                    return Err(RuntimeError::OutputTooLarge {
                        actual_bytes: output_bytes,
                        max_bytes: max_output_bytes,
                    });
                }
                Ok(CallOutcome {
                    result: Ok(convert_call_result(res)),
                    egress_logs,
                    output_bytes,
                    duration: started.elapsed(),
                })
            }
            Err(err) => Ok(CallOutcome {
                result: Err(convert_tool_error(err)),
                egress_logs,
                output_bytes: 0,
                duration: started.elapsed(),
            }),
        }
    }

    async fn invoke_list_tools(&self, plugin: &LoadedPlugin) -> Result<Vec<ToolDef>, RuntimeError> {
        let memory_bytes = (plugin.manifest.limits.memory_mb as usize) * 1024 * 1024;
        let limits = StoreLimitsBuilder::new()
            .memory_size(memory_bytes)
            .tables(10_000)
            .instances(64)
            .trap_on_grow_failure(true)
            .build();
        let deadline = Instant::now() + Duration::from_secs(5);
        let host_state = HostState::new(
            &plugin.manifest,
            "list-tools".into(),
            Arc::clone(&self.callbacks),
            limits,
            None,
            Arc::new(AtomicBool::new(false)),
            deadline,
        );
        let mut store = Store::new(&self.engine, host_state);
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|mut store_ctx| {
            let state = store_ctx.data_mut();
            if Instant::now() >= state.deadline {
                state.timed_out = true;
                return Err(wasmtime::Error::msg("yadori:timeout"));
            }
            Ok(UpdateDeadline::Continue(1))
        });

        let instance = plugin
            .instance_pre
            .instantiate_async(&mut store)
            .await
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;
        let tools = instance
            .yadori_plugin_tools()
            .call_list_tools(&mut store)
            .await
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;

        Ok(tools
            .into_iter()
            .map(|t| ToolDef {
                name: t.name,
                title: t.title,
                description: t.description,
                input_schema: t.input_schema,
                output_schema: t.output_schema,
                annotations: ToolAnnotations {
                    read_only: t.annotations.read_only,
                    destructive: t.annotations.destructive,
                    idempotent: t.annotations.idempotent,
                    open_world: t.annotations.open_world,
                },
            })
            .collect())
    }

    fn classify_wasm_error(
        &self,
        plugin: &LoadedPlugin,
        cancel: &CancelHandle,
        timed_out: bool,
        err: wasmtime::Error,
    ) -> RuntimeError {
        let msg = format!("{err:#}");
        if cancel.is_cancelled() || msg.contains("yadori:cancelled") {
            return RuntimeError::Cancelled;
        }
        if timed_out || msg.contains("yadori:timeout") || msg.contains("epoch") {
            return RuntimeError::Timeout;
        }
        if msg.contains("memory")
            && (msg.contains("limit")
                || msg.contains("cannot grow")
                || msg.contains("out of bounds"))
        {
            return RuntimeError::MemoryLimit(plugin.manifest.limits.memory_mb);
        }

        let mut count = plugin
            .consecutive_traps
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *count += 1;
        if *count >= self.config.consecutive_trap_limit {
            plugin.disabled.store(true, Ordering::Relaxed);
            self.callbacks.on_plugin_auto_disabled(
                &plugin.manifest.id,
                &format!("auto-disabled after {} consecutive traps", *count),
            );
        }
        RuntimeError::Trap(msg)
    }

    fn cache_path(&self, wasm_bytes: &[u8]) -> Option<PathBuf> {
        let dir = self.config.cache_dir.as_ref()?;
        let mut hasher = Sha256::new();
        hasher.update(wasm_bytes);
        let sha = hex::encode(hasher.finalize());
        let target = self.config.execution_mode.cache_tag();
        let nosig = if self.config.ios_sandbox_mode {
            "-nosig"
        } else {
            ""
        };
        let dbg =
            if self.config.debug_info && self.config.execution_mode == ExecutionMode::Cranelift {
                "-dbg"
            } else {
                ""
            };
        let wt_ver = env!("CARGO_PKG_VERSION");
        Some(dir.join(format!("{sha}-wt52-{wt_ver}-{target}{nosig}{dbg}.cwasm")))
    }

    fn compile_or_load_cached(&self, wasm_bytes: &[u8]) -> Result<(Component, bool), RuntimeError> {
        let cache_path = self.cache_path(wasm_bytes);
        if let Some(ref path) = cache_path
            && path.exists()
        {
            // SAFETY: cache files live inside the host-owned cache directory and are written
            // exclusively by `Engine::precompile_component` below; any mismatch falls back to
            // recompiling.
            if let Ok(component) = unsafe { Component::deserialize_file(&self.engine, path) } {
                return Ok((component, true));
            }
        }

        let compiled = self
            .engine
            .precompile_component(wasm_bytes)
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;

        if let Some(ref path) = cache_path {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let tmp = path.with_extension("cwasm.tmp");
            std::fs::write(&tmp, &compiled)?;
            std::fs::rename(&tmp, path)?;
        }

        // SAFETY: `compiled` was just produced by `self.engine.precompile_component`.
        let component = unsafe { Component::deserialize(&self.engine, &compiled) }
            .map_err(|e| RuntimeError::Wasmtime(e.to_string()))?;
        Ok((component, false))
    }
}

impl Drop for PluginRuntime {
    fn drop(&mut self) {
        self.ticker_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.ticker_handle.take() {
            let _ = handle.join();
        }
    }
}

fn measure_output_bytes(res: &host::WitCallResult) -> usize {
    let content_bytes: usize = res
        .content
        .iter()
        .map(|item| match item {
            host::WitContent::Text(s) | host::WitContent::Json(s) => s.len(),
            host::WitContent::Image((mime, bytes)) => mime.len() + bytes.len(),
            host::WitContent::ResourceLink((uri, name)) => uri.len() + name.len(),
        })
        .sum();
    let structured_bytes = res.structured.as_ref().map_or(0, String::len);
    content_bytes + structured_bytes
}

fn convert_call_result(res: host::WitCallResult) -> CallResult {
    CallResult {
        content: res
            .content
            .into_iter()
            .map(|c| match c {
                host::WitContent::Text(s) => Content::Text(s),
                host::WitContent::Json(s) => Content::Json(s),
                host::WitContent::Image((mime, data)) => Content::Image { mime, data },
                host::WitContent::ResourceLink((uri, name)) => Content::ResourceLink { uri, name },
            })
            .collect(),
        structured: res.structured,
        is_error: res.is_error,
    }
}

fn convert_tool_error(err: host::WitToolError) -> ToolError {
    match err {
        host::WitToolError::InvalidInput(s) => ToolError::InvalidInput(s),
        host::WitToolError::NotConfigured(s) => ToolError::NotConfigured(s),
        host::WitToolError::Upstream(s) => ToolError::Upstream(s),
        host::WitToolError::Internal(s) => ToolError::Internal(s),
    }
}
