use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt as _, Full};
use wasmtime::StoreLimits;
use wasmtime::component::{Linker, ResourceTable};
use wasmtime_wasi::cli::{WasiCli, WasiCliView};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use wasmtime_wasi_http::{
    RequestOptions, WasiBody, WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView,
};
use yadori_manifest::Manifest;
use zeroize::Zeroizing;

use crate::egress::{EgressGuard, MAX_REQUEST_BODY_BYTES, egress_error_to_wasi_http};
use crate::inspect::ApprovedCapabilities;

wasmtime::component::bindgen!({
    path: "../../wit/yadori-plugin",
    world: "plugin",
    imports: { default: async | trappable },
    exports: { default: async },
    with: {
        "wasi:http": wasmtime_wasi_http::p2::bindings::http,
        "wasi:clocks": wasmtime_wasi::p2::bindings::clocks,
        "wasi:random": wasmtime_wasi::p2::bindings::random,
        "wasi:io": wasmtime_wasi::p2::bindings::io,
    },
});

pub use exports::yadori::plugin::tools::{
    CallContext as WitCallContext, CallResult as WitCallResult, ToolError as WitToolError,
};
pub use yadori::plugin::log::Level as WitLogLevel;
pub use yadori::plugin::types::Content as WitContent;

pub const MAX_LOG_LINES_PER_SEC: u32 = 50;

pub trait HostCallbacks: Send + Sync {
    fn kv_get(&self, plugin_id: &str, key: &str) -> Option<Vec<u8>>;
    fn kv_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: &[u8],
        quota_bytes: u64,
    ) -> Result<(), String>;
    fn kv_delete(&self, plugin_id: &str, key: &str);
    fn kv_list_keys(&self, plugin_id: &str, prefix: &str) -> Vec<String>;
    fn get_secret(&self, plugin_id: &str, key: &str) -> Option<Zeroizing<String>>;
    fn get_config(&self, plugin_id: &str) -> String;
    fn on_log(&self, plugin_id: &str, level: WitLogLevel, message: &str);
    fn on_progress(
        &self,
        request_id: &str,
        progress: f64,
        total: Option<f64>,
        message: Option<&str>,
    );
    fn on_notify(&self, plugin_id: &str, title: &str, body: &str) -> Result<(), String>;
    fn on_plugin_auto_disabled(&self, plugin_id: &str, reason: &str);
}

struct EgressHttpHooks {
    guard: Arc<EgressGuard>,
}

impl WasiHttpHooks for EgressHttpHooks {
    fn is_supported_scheme(&mut self, scheme: &http::uri::Scheme) -> bool {
        scheme == &http::uri::Scheme::HTTPS
    }

    fn default_scheme(&mut self) -> Option<http::uri::Scheme> {
        Some(http::uri::Scheme::HTTPS)
    }

    fn send_request(
        &mut self,
        request: http::Request<WasiBody>,
        _options: Option<RequestOptions>,
        _fut: Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
    ) -> Box<
        dyn Future<
                Output = wasmtime::Result<
                    (
                        http::Response<WasiBody>,
                        Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
                    ),
                    wasmtime_wasi_http::Error,
                >,
            > + Send,
    > {
        let guard = Arc::clone(&self.guard);
        Box::new(async move {
            let (parts, body) = request.into_parts();
            let collected = body
                .collect()
                .await
                .map_err(|_| wasmtime_wasi_http::Error::HttpProtocolError)?;
            let req_bytes = collected.to_bytes();
            if req_bytes.len() > MAX_REQUEST_BODY_BYTES {
                return Err(wasmtime_wasi_http::Error::HttpRequestBodySize(Some(
                    MAX_REQUEST_BODY_BYTES as u64,
                )));
            }

            let method = parts.method;
            let uri = parts.uri;
            let headers = parts.headers;
            // Execute DNS/TLS/HTTP on a Tokio task stack, never on Wasmtime's mmap fiber stack.
            let resp =
                tokio::spawn(async move { guard.execute(method, uri, headers, req_bytes).await })
                    .await
                    .map_err(|_| wasmtime_wasi_http::Error::DestinationUnavailable)?
                    .map_err(|e| egress_error_to_wasi_http(&e))?;

            let (resp_parts, resp_body): (http::response::Parts, Bytes) = resp.into_parts();
            let wasi_body: WasiBody = Full::new(resp_body)
                .map_err(|never| match never {})
                .boxed_unsync();
            let response = http::Response::from_parts(resp_parts, wasi_body);
            let done: Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send> =
                Box::new(async { Ok(()) });
            Ok((response, done))
        })
    }
}

struct LogRateState {
    window_start: Instant,
    count: u32,
}

impl Default for LogRateState {
    fn default() -> Self {
        Self {
            window_start: Instant::now(),
            count: 0,
        }
    }
}

pub struct HostState {
    pub plugin_id: String,
    pub request_id: String,
    pub allowed_secret_keys: BTreeSet<String>,
    pub storage_quota_bytes: Option<u64>,
    pub callbacks: Arc<dyn HostCallbacks>,
    pub limits: StoreLimits,
    pub wasi_ctx: WasiCtx,
    pub http_ctx: WasiHttpCtx,
    pub table: ResourceTable,
    pub egress_guard: Option<Arc<EgressGuard>>,
    http_hooks: EgressHttpHooks,
    log_rate: LogRateState,
    pub cancelled: Arc<AtomicBool>,
    pub deadline: Instant,
    pub timed_out: bool,
}

impl HostState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        manifest: &Manifest,
        request_id: String,
        callbacks: Arc<dyn HostCallbacks>,
        limits: StoreLimits,
        egress_guard: Option<Arc<EgressGuard>>,
        cancelled: Arc<AtomicBool>,
        deadline: Instant,
    ) -> Self {
        // ADR-0007: strictly empty, non-inheriting WasiCtx (no env, no args, no cwd,
        // empty stdin, sink stdout/stderr, no terminals).
        let wasi_ctx = WasiCtxBuilder::new().build();
        let allowed_secret_keys = manifest.secrets.iter().map(|s| s.key.clone()).collect();
        let dummy_guard = egress_guard.clone().unwrap_or_else(|| {
            Arc::new(EgressGuard::new(
                Arc::new(manifest.clone()),
                Arc::new(crate::egress::StaticDnsResolver::default()),
                Arc::new(crate::egress::MockHttpBackend::new(Arc::new(|_| {
                    Err(crate::egress::EgressError::Denied(
                        "network disabled".into(),
                    ))
                }))),
            ))
        });
        Self {
            plugin_id: manifest.id.clone(),
            request_id,
            allowed_secret_keys,
            storage_quota_bytes: manifest.storage_quota_bytes(),
            callbacks,
            limits,
            wasi_ctx,
            http_ctx: WasiHttpCtx::new(),
            table: ResourceTable::new(),
            egress_guard,
            http_hooks: EgressHttpHooks { guard: dummy_guard },
            log_rate: LogRateState::default(),
            cancelled,
            deadline,
            timed_out: false,
        }
    }
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi_ctx,
            table: &mut self.table,
        }
    }
}

impl WasiHttpView for HostState {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http_ctx,
            table: &mut self.table,
            hooks: &mut self.http_hooks,
        }
    }
}

impl yadori::plugin::types::Host for HostState {}

impl yadori::plugin::config::Host for HostState {
    async fn get(&mut self) -> wasmtime::Result<String> {
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        // Offload host callbacks off Wasmtime's mmap fiber stack (required for Android ART JNI).
        tokio::task::spawn_blocking(move || cb.get_config(&plugin_id))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("config callback task failed: {e}")))
    }
}

impl yadori::plugin::secrets::Host for HostState {
    async fn get(&mut self, key: String) -> wasmtime::Result<Option<String>> {
        if !self.allowed_secret_keys.contains(&key) {
            return Ok(None);
        }
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        // Offload onto a real OS thread stack so UniFFI/JNI Keystore open() never triggers SIGSEGV.
        let secret = tokio::task::spawn_blocking(move || cb.get_secret(&plugin_id, &key))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("secret callback task failed: {e}")))?;
        Ok(secret.map(|z| z.to_string()))
    }
}

impl yadori::plugin::log::Host for HostState {
    async fn log(&mut self, level: WitLogLevel, message: String) -> wasmtime::Result<()> {
        let now = Instant::now();
        if now.duration_since(self.log_rate.window_start) >= Duration::from_secs(1) {
            self.log_rate.window_start = now;
            self.log_rate.count = 0;
        }
        if self.log_rate.count >= MAX_LOG_LINES_PER_SEC {
            return Ok(());
        }
        self.log_rate.count += 1;
        let truncated = if message.len() > 2048 {
            &message[..2048]
        } else {
            &message
        };
        tracing::info!(
            target: "yadori.plugin",
            plugin_id = %self.plugin_id,
            level = ?level,
            "{truncated}"
        );
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        let msg = truncated.to_string();
        tokio::task::spawn_blocking(move || cb.on_log(&plugin_id, level, &msg))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("log callback task failed: {e}")))?;
        Ok(())
    }
}

impl yadori::plugin::progress::Host for HostState {
    async fn report(
        &mut self,
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    ) -> wasmtime::Result<()> {
        let cb = Arc::clone(&self.callbacks);
        let request_id = self.request_id.clone();
        tokio::task::spawn_blocking(move || {
            cb.on_progress(&request_id, progress, total, message.as_deref());
        })
        .await
        .map_err(|e| wasmtime::Error::msg(format!("progress callback task failed: {e}")))?;
        Ok(())
    }
}

impl yadori::plugin::kv::Host for HostState {
    async fn get(&mut self, key: String) -> wasmtime::Result<Option<Vec<u8>>> {
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        tokio::task::spawn_blocking(move || cb.kv_get(&plugin_id, &key))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("kv_get callback task failed: {e}")))
    }

    async fn set(&mut self, key: String, value: Vec<u8>) -> wasmtime::Result<Result<(), String>> {
        let Some(quota) = self.storage_quota_bytes else {
            return Ok(Err("storage permission not granted".into()));
        };
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        tokio::task::spawn_blocking(move || cb.kv_set(&plugin_id, &key, &value, quota))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("kv_set callback task failed: {e}")))
    }

    async fn delete(&mut self, key: String) -> wasmtime::Result<()> {
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        tokio::task::spawn_blocking(move || cb.kv_delete(&plugin_id, &key))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("kv_delete callback task failed: {e}")))?;
        Ok(())
    }

    async fn list_keys(&mut self, prefix: String) -> wasmtime::Result<Vec<String>> {
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        tokio::task::spawn_blocking(move || cb.kv_list_keys(&plugin_id, &prefix))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("kv_list_keys callback task failed: {e}")))
    }
}

impl yadori::plugin::notify::Host for HostState {
    async fn notify(
        &mut self,
        title: String,
        body: String,
    ) -> wasmtime::Result<Result<(), String>> {
        let cb = Arc::clone(&self.callbacks);
        let plugin_id = self.plugin_id.clone();
        tokio::task::spawn_blocking(move || cb.on_notify(&plugin_id, &title, &body))
            .await
            .map_err(|e| wasmtime::Error::msg(format!("notify callback task failed: {e}")))
    }
}

/// Registers only the allowed interfaces for a specific plugin (Defense Layer #2).
/// Never registers `wasi:filesystem/*` or `wasi:sockets/*`.
pub fn configure_linker(
    engine: &wasmtime::Engine,
    manifest: &Manifest,
    approved: ApprovedCapabilities,
) -> wasmtime::Result<Linker<HostState>> {
    let mut linker: Linker<HostState> = Linker::new(engine);

    // Baseline safe WASI interfaces: clocks, random, io, stdin/stdout/stderr
    wasmtime_wasi::p2::add_to_linker_proxy_interfaces_async(&mut linker)?;

    // ADR-0007: remaining empty/non-inheriting CLI interfaces emitted by Rust wasm32-wasip2 std
    {
        use wasmtime_wasi::p2::bindings::cli;
        cli::environment::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::exit::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::terminal_input::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::terminal_output::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::terminal_stdin::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::terminal_stdout::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
        cli::terminal_stderr::add_to_linker::<HostState, WasiCli>(
            &mut linker,
            <HostState as WasiCliView>::cli,
        )?;
    }

    // Baseline safe Yadori interfaces
    yadori::plugin::types::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
        &mut linker,
        |s| s,
    )?;
    yadori::plugin::config::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
        &mut linker,
        |s| s,
    )?;
    yadori::plugin::log::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
        &mut linker,
        |s| s,
    )?;
    yadori::plugin::progress::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
        &mut linker,
        |s| s,
    )?;
    yadori::plugin::secrets::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
        &mut linker,
        |s| s,
    )?;

    // Optional capabilities: registered ONLY when declared AND approved
    if manifest.permissions.storage.is_some() && approved.storage {
        yadori::plugin::kv::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
            &mut linker,
            |s| s,
        )?;
    }
    if manifest.permissions.notifications && approved.notifications {
        yadori::plugin::notify::add_to_linker::<HostState, wasmtime::component::HasSelf<HostState>>(
            &mut linker,
            |s| s,
        )?;
    }
    if !manifest.permissions.network.is_empty() && approved.network {
        wasmtime_wasi_http::p2::add_only_http_to_linker_async(&mut linker)?;
    }

    Ok(linker)
}
