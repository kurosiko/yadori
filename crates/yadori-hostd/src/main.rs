use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context as _, Result, bail};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::Parser;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing_subscriber::EnvFilter;
use yadori_core::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, PermissionDecisions,
    Platform, PolicyScope, UserNotification, YadoriCore,
};
use yadori_mcp::{HttpConfig, McpDispatcher, SessionInfo, serve_http, serve_stdio};
use yadori_package::VerificationMode;
use yadori_policy::PolicyRule;
use yadori_runtime::ExecutionMode;
use yadori_store::AuditQuery;
use zeroize::Zeroizing;

#[derive(Parser, Debug)]
#[command(
    name = "yadori-hostd",
    about = "Yadori desktop/development MCP host daemon"
)]
struct Args {
    #[arg(long, default_value = ".yadori")]
    data_dir: PathBuf,

    /// Serve MCP over stdio (JSON-RPC on stdout, logs strictly on stderr).
    #[arg(long)]
    stdio: bool,

    /// Serve MCP Streamable HTTP on a loopback address (e.g. 127.0.0.1:8931).
    #[arg(long)]
    http: Option<SocketAddr>,

    /// Connect to a Yadori relay server (e.g. http://127.0.0.1:8787 or https://relay.example.com).
    #[arg(long)]
    relay: Option<String>,

    /// Bearer token for --http and/or --admin-http (generated randomly when omitted).
    #[arg(long)]
    token: Option<String>,

    /// Loopback HTTP hook listening on `POST /wake` to simulate FCM wake reconnection.
    #[arg(long)]
    wake_hook: Option<SocketAddr>,

    /// Loopback Bearer-authenticated debug/E2E control server.
    #[arg(long)]
    admin_http: Option<SocketAddr>,

    /// Profile slug to expose.
    #[arg(long, default_value = "default")]
    profile: String,

    /// Install/load a .yadori plugin package before serving (repeatable).
    #[arg(long = "plugin")]
    plugins: Vec<PathBuf>,

    /// Allow unsigned .yadori packages (development only).
    #[arg(long)]
    allow_unsigned: bool,

    /// Grant declared optional permissions for plugins loaded via --plugin.
    #[arg(long)]
    grant_all_plugin_permissions: bool,

    /// Use Pulley interpreter instead of Cranelift.
    #[arg(long)]
    pulley: bool,

    /// Emit Cranelift debug info for source-level WASM debugging (e.g. lldb).
    #[arg(long)]
    debug_wasm: bool,

    /// Automatically approve `ask` policy prompts (debug only).
    #[arg(long)]
    auto_approve: bool,

    /// Automatically deny `ask` policy prompts.
    #[arg(long)]
    auto_deny: bool,

    /// Automatically approve OAuth consent prompts (debug/E2E only).
    #[arg(long)]
    auto_approve_consent: bool,

    /// Automatically deny OAuth consent prompts.
    #[arg(long)]
    auto_deny_consent: bool,

    /// Timeout in seconds for `ask` policy prompts.
    #[arg(long, default_value_t = yadori_policy::DEFAULT_ASK_TIMEOUT_SECS)]
    ask_timeout_secs: u64,

    /// Record relay tunnel frames as JSONL (bodies hashed by default).
    #[arg(long)]
    record_frames: Option<PathBuf>,

    /// Include plaintext frame bodies when --record-frames is active (development only).
    #[arg(long)]
    record_bodies: bool,

    /// Enable debug-level tracing logs on stderr.
    #[arg(long)]
    trace: bool,
}

#[derive(Clone, Copy)]
enum ApprovalMode {
    Prompt,
    AutoApprove,
    AutoDeny,
    Timeout,
}

#[derive(Clone, Copy)]
enum ConsentMode {
    Prompt,
    AutoApprove,
    AutoDeny,
}

struct LocalPlatform {
    signing_key: SigningKey,
    seal_key: Zeroizing<[u8; 32]>,
    approval_mode: Mutex<ApprovalMode>,
    consent_mode: ConsentMode,
    core: Mutex<Option<Arc<YadoriCore>>>,
}

impl LocalPlatform {
    fn load_or_create(
        data_dir: &Path,
        approval_mode: ApprovalMode,
        consent_mode: ConsentMode,
    ) -> Result<Self> {
        let keys_dir = data_dir.join("keys");
        std::fs::create_dir_all(&keys_dir)?;
        let sign_path = keys_dir.join("device_p256.key");
        let seal_path = keys_dir.join("seal_aes256.key");

        let sign_bytes = load_or_create_32(&sign_path)?;
        let signing_key = SigningKey::from_bytes((&*sign_bytes).into())
            .context("invalid persisted P-256 signing key")?;
        let seal_key = load_or_create_32(&seal_path)?;

        Ok(Self {
            signing_key,
            seal_key,
            approval_mode: Mutex::new(approval_mode),
            consent_mode,
            core: Mutex::new(None),
        })
    }

    fn set_approval_mode(&self, mode: ApprovalMode) {
        *self.approval_mode.lock().unwrap_or_else(|e| e.into_inner()) = mode;
    }
}

fn load_or_create_32(path: &Path) -> Result<Zeroizing<[u8; 32]>> {
    if path.exists() {
        let raw = Zeroizing::new(std::fs::read(path)?);
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("key file {:?} must be exactly 32 bytes", path))?;
        return Ok(Zeroizing::new(arr));
    }
    let mut bytes = Zeroizing::new([0u8; 32]);
    rand::fill(bytes.as_mut());
    write_secret_file(path, bytes.as_ref())?;
    Ok(bytes)
}

fn write_secret_file(path: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(data)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, data)?;
    }
    Ok(())
}

impl Platform for LocalPlatform {
    fn device_public_key(&self) -> Vec<u8> {
        self.signing_key
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        let sig: Signature = self.signing_key.sign(data);
        Ok(sig.to_bytes().to_vec())
    }

    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let cipher = Aes256Gcm::new((&*self.seal_key).into());
        let mut nonce_bytes = [0u8; 12];
        rand::fill(&mut nonce_bytes);
        let nonce = Nonce::from(nonce_bytes);
        let ciphertext = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|e| format!("AES-GCM encrypt failed: {e}"))?;
        let mut out = Vec::with_capacity(12 + ciphertext.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        if sealed.len() < 12 {
            return Err("sealed blob too short".into());
        }
        let cipher = Aes256Gcm::new((&*self.seal_key).into());
        let nonce_arr: [u8; 12] = sealed[..12]
            .try_into()
            .map_err(|_| "invalid nonce length".to_string())?;
        let nonce = Nonce::from(nonce_arr);
        let plain = cipher
            .decrypt(&nonce, &sealed[12..])
            .map_err(|e| format!("AES-GCM decrypt failed: {e}"))?;
        Ok(Zeroizing::new(plain))
    }

    fn notify(&self, n: UserNotification) -> Result<(), String> {
        tracing::info!(title = %n.title, body = %n.body, "notification");
        Ok(())
    }

    fn request_approval(&self, req: ApprovalRequest) {
        let mode = *self.approval_mode.lock().unwrap_or_else(|e| e.into_inner());
        let core_opt = self.core.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match mode {
            ApprovalMode::Timeout => {
                // Intentionally leave unresolved to exercise approval_timeout.
                tracing::debug!(id = %req.id, "leaving approval pending for timeout mode");
            }
            ApprovalMode::AutoApprove => {
                if let Some(core) = core_opt {
                    core.resolve_approval(&req.id, ApprovalDecision::AllowOnce);
                }
            }
            ApprovalMode::AutoDeny => {
                if let Some(core) = core_opt {
                    core.resolve_approval(&req.id, ApprovalDecision::Deny);
                }
            }
            ApprovalMode::Prompt => {
                tokio::task::spawn_blocking(move || {
                    eprintln!(
                        "[yadori-hostd] approval requested: {}.{} (client={}, reason={})",
                        req.plugin_id, req.tool, req.client_id, req.reason
                    );
                    eprint!("[yadori-hostd] allow once [y], allow 1h [h], deny [N]: ");
                    let _ = std::io::stderr().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    let decision = match line.trim().to_ascii_lowercase().as_str() {
                        "y" | "yes" => ApprovalDecision::AllowOnce,
                        "h" => ApprovalDecision::AllowForHour,
                        _ => ApprovalDecision::Deny,
                    };
                    if let Some(core) = core_opt {
                        core.resolve_approval(&req.id, decision);
                    }
                });
            }
        }
    }

    fn request_consent(&self, req: ConsentRequest) {
        let core_opt = self.core.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match self.consent_mode {
            ConsentMode::AutoApprove => {
                if let Some(core) = core_opt {
                    core.resolve_consent(&req.id, true);
                }
            }
            ConsentMode::AutoDeny => {
                if let Some(core) = core_opt {
                    core.resolve_consent(&req.id, false);
                }
            }
            ConsentMode::Prompt => {
                tokio::task::spawn_blocking(move || {
                    eprintln!(
                        "[yadori-hostd] OAuth consent requested: code={} client={} ({}) redirect={} profile={} scopes={}",
                        req.match_code,
                        req.client_name.as_deref().unwrap_or(&req.client_id),
                        req.client_id,
                        req.redirect_host,
                        req.profile_slug,
                        req.scopes.join(" ")
                    );
                    eprint!("[yadori-hostd] approve connection? [y/N]: ");
                    let _ = std::io::stderr().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    let approved = matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
                    if let Some(core) = core_opt {
                        core.resolve_consent(&req.id, approved);
                    }
                });
            }
        }
    }

    fn on_event(&self, ev: CoreEvent) {
        tracing::debug!(event = ?ev, "core event");
    }
}

#[derive(Clone)]
struct AdminState {
    core: Arc<YadoriCore>,
    platform: Arc<LocalPlatform>,
    relay_url: Option<String>,
    profile: String,
    token: String,
}

fn check_bearer(headers: &HeaderMap, expected: &str) -> bool {
    let Some(val) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    val.strip_prefix("Bearer ") == Some(expected)
}

async fn admin_status(
    State(st): State<AdminState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let endpoint_url = st.core.endpoint_url(&st.profile).ok();
    let grants = st.core.list_grants().unwrap_or_default();
    let plugins = st.core.list_plugins().unwrap_or_default();
    (
        StatusCode::OK,
        Json(json!({
            "device_id": st.core.device_id(),
            "relay_url": st.core.relay_url(),
            "endpoint_url": endpoint_url,
            "tunnel_state": format!("{:?}", st.core.tunnel_state()),
            "grants": grants,
            "plugins": plugins,
        })),
    )
}

#[derive(Deserialize)]
struct InstallPayload {
    path: PathBuf,
    #[serde(default)]
    grant_all_permissions: bool,
}

async fn admin_install(
    State(st): State<AdminState>,
    headers: HeaderMap,
    Json(req): Json<InstallPayload>,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let bytes = match std::fs::read(&req.path) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": e.to_string() })),
            );
        }
    };
    let decisions = PermissionDecisions {
        network: req.grant_all_permissions,
        storage: req.grant_all_permissions,
        notifications: req.grant_all_permissions,
    };
    let info = match st.core.install_package_direct(&bytes, decisions).await {
        Ok(i) => i,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": e.to_string() })),
            );
        }
    };
    let mut assigned = st
        .core
        .list_profiles()
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.slug == st.profile || p.id == st.profile)
        .map(|p| p.plugin_ids)
        .unwrap_or_default();
    if !assigned.contains(&info.id) {
        assigned.push(info.id.clone());
    }
    if let Ok(prof) = st
        .core
        .upsert_profile(&st.profile, &st.profile, &st.profile)
    {
        let _ = st.core.set_profile_plugins(&prof.id, &assigned);
    }
    (StatusCode::OK, Json(json!({ "plugin": info })))
}

#[derive(Deserialize)]
struct PolicyPayload {
    scope: String,
    plugin_id: String,
    tool: String,
    policy: String,
}

async fn admin_policy(
    State(st): State<AdminState>,
    headers: HeaderMap,
    Json(req): Json<PolicyPayload>,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let scope = if req.scope == "global" {
        PolicyScope::Global
    } else if let Some(p) = req.scope.strip_prefix("profile:") {
        PolicyScope::Profile(p.to_string())
    } else if let Some(c) = req.scope.strip_prefix("client:") {
        PolicyScope::Client(c.to_string())
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid scope" })),
        );
    };
    let rule = match req.policy.as_str() {
        "allow" => PolicyRule::Allow,
        "ask" => PolicyRule::Ask,
        "deny" => PolicyRule::Deny,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid policy" })),
            );
        }
    };
    match st
        .core
        .set_tool_policy(scope, &req.plugin_id, &req.tool, rule)
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
struct ApprovalModePayload {
    mode: String,
}

async fn admin_approval_mode(
    State(st): State<AdminState>,
    headers: HeaderMap,
    Json(req): Json<ApprovalModePayload>,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let mode = match req.mode.as_str() {
        "auto_approve" => ApprovalMode::AutoApprove,
        "auto_deny" => ApprovalMode::AutoDeny,
        "timeout" => ApprovalMode::Timeout,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid mode" })),
            );
        }
    };
    st.platform.set_approval_mode(mode);
    (StatusCode::OK, Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RevokePayload {
    grant_id: String,
}

async fn admin_revoke(
    State(st): State<AdminState>,
    headers: HeaderMap,
    Json(req): Json<RevokePayload>,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    match st.core.revoke_grant(&req.grant_id) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

async fn admin_disconnect(
    State(st): State<AdminState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    st.core.disconnect_tunnel().await;
    (StatusCode::OK, Json(json!({ "ok": true })))
}

async fn admin_connect(
    State(st): State<AdminState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let Some(relay) = st.relay_url else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "no --relay configured" })),
        );
    };
    match st.core.connect_tunnel(&relay).await {
        Ok(device_id) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "device_id": device_id })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

async fn admin_audit(
    State(st): State<AdminState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !check_bearer(&headers, &st.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }
    let entries = st
        .core
        .query_audit(&AuditQuery::default())
        .unwrap_or_default();
    (StatusCode::OK, Json(json!({ "entries": entries })))
}

async fn spawn_admin_server(addr: SocketAddr, state: AdminState) -> Result<()> {
    let router = Router::new()
        .route("/admin/status", get(admin_status))
        .route("/admin/install", post(admin_install))
        .route("/admin/policy", post(admin_policy))
        .route("/admin/approval-mode", post(admin_approval_mode))
        .route("/admin/revoke", post(admin_revoke))
        .route("/admin/tunnel/disconnect", post(admin_disconnect))
        .route("/admin/tunnel/connect", post(admin_connect))
        .route("/admin/audit", get(admin_audit))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(())
}

async fn spawn_wake_hook(
    addr: SocketAddr,
    core: Arc<YadoriCore>,
    relay_url: Option<String>,
) -> Result<()> {
    let router = Router::new().route(
        "/wake",
        post(move || {
            let core = Arc::clone(&core);
            let relay_url = relay_url.clone();
            async move {
                if let Some(relay) = relay_url {
                    let _ = core.connect_tunnel(&relay).await;
                } else {
                    core.trigger_reconnect();
                }
                (StatusCode::OK, Json(json!({ "ok": true })))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let filter = if args.trace {
        EnvFilter::new("debug")
    } else {
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"))
    };
    // Always log to stderr so --stdio stdout carries pure JSON-RPC only.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .init();

    if !args.stdio && args.http.is_none() && args.relay.is_none() {
        bail!("specify at least one of --stdio, --http <LOOPBACK_ADDR>, or --relay <URL>");
    }
    if let Some(addr) = args.http
        && !addr.ip().is_loopback()
    {
        bail!("--http must bind to a loopback address (127.0.0.1 or ::1), got {addr}");
    }
    if let Some(addr) = args.admin_http
        && !addr.ip().is_loopback()
    {
        bail!("--admin-http must bind to a loopback address (127.0.0.1 or ::1), got {addr}");
    }
    if let Some(addr) = args.wake_hook
        && !addr.ip().is_loopback()
    {
        bail!("--wake-hook must bind to a loopback address (127.0.0.1 or ::1), got {addr}");
    }

    let approval_mode = if args.auto_approve {
        ApprovalMode::AutoApprove
    } else if args.auto_deny {
        ApprovalMode::AutoDeny
    } else {
        ApprovalMode::Prompt
    };
    let consent_mode = if args.auto_approve_consent {
        ConsentMode::AutoApprove
    } else if args.auto_deny_consent {
        ConsentMode::AutoDeny
    } else {
        ConsentMode::Prompt
    };

    std::fs::create_dir_all(&args.data_dir)?;
    let platform = Arc::new(LocalPlatform::load_or_create(
        &args.data_dir,
        approval_mode,
        consent_mode,
    )?);
    let config = CoreConfig {
        data_dir: args.data_dir.clone(),
        execution_mode: if args.pulley {
            ExecutionMode::Pulley
        } else {
            ExecutionMode::Cranelift
        },
        verification_mode: if args.allow_unsigned {
            VerificationMode::AllowUnsignedDev
        } else {
            VerificationMode::RequireSignature
        },
        ask_timeout: Duration::from_secs(args.ask_timeout_secs),
        debug_info: args.debug_wasm,
        ..Default::default()
    };
    let core = YadoriCore::new(config, platform.clone())?;
    *platform.core.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&core));
    if let Some(ref rec_path) = args.record_frames {
        core.set_frame_recorder(rec_path.clone(), args.record_bodies)?;
    }
    core.start().await?;

    // Ensure active profile exists even when starting with zero plugins.
    let prof = core.upsert_profile(&args.profile, &args.profile, &args.profile)?;

    // Install any packages supplied via --plugin and assign them to the active profile.
    if !args.plugins.is_empty() {
        let decisions = PermissionDecisions {
            network: args.grant_all_plugin_permissions,
            storage: args.grant_all_plugin_permissions,
            notifications: args.grant_all_plugin_permissions,
        };
        let mut assigned: Vec<String> = core
            .list_profiles()?
            .into_iter()
            .find(|p| p.id == prof.id)
            .map(|p| p.plugin_ids)
            .unwrap_or_default();
        for path in &args.plugins {
            let bytes = std::fs::read(path)
                .with_context(|| format!("failed to read plugin package {:?}", path))?;
            let info = core.install_package_direct(&bytes, decisions).await?;
            if !assigned.contains(&info.id) {
                assigned.push(info.id);
            }
        }
        core.set_profile_plugins(&prof.id, &assigned)?;
    }

    let token = match args.token {
        Some(t) => t,
        None => {
            let mut raw = [0u8; 24];
            rand::fill(&mut raw);
            hex::encode(raw)
        }
    };

    if let Some(wake_addr) = args.wake_hook {
        spawn_wake_hook(wake_addr, Arc::clone(&core), args.relay.clone()).await?;
        eprintln!("[yadori-hostd] wake hook listening on http://{wake_addr}/wake");
    }
    if let Some(admin_addr) = args.admin_http {
        spawn_admin_server(
            admin_addr,
            AdminState {
                core: Arc::clone(&core),
                platform: Arc::clone(&platform),
                relay_url: args.relay.clone(),
                profile: args.profile.clone(),
                token: token.clone(),
            },
        )
        .await?;
        eprintln!("[yadori-hostd] admin API listening on http://{admin_addr}");
    }

    if let Some(ref relay_url) = args.relay {
        let device_id = core.connect_tunnel(relay_url).await?;
        let endpoint = core.endpoint_url(&args.profile)?;
        eprintln!("[yadori-hostd] registered device_id={device_id}");
        eprintln!("[yadori-hostd] relay endpoint={endpoint}");
    }

    if args.stdio {
        let grant = core.create_grant(
            "local",
            Some("yadori-hostd".into()),
            &args.profile,
            vec!["tools:read".into(), "tools:write".into()],
            365 * 86_400,
        )?;
        let session = SessionInfo {
            client_id: "local".into(),
            grant_id: grant.id,
            profile: args.profile.clone(),
            locale: "en".into(),
        };
        let dispatcher = Arc::new(McpDispatcher::new(
            Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>
        ));
        serve_stdio(dispatcher, session).await?;
    } else if let Some(addr) = args.http {
        let grant = core.create_grant(
            "local",
            Some("yadori-hostd".into()),
            &args.profile,
            vec!["tools:read".into(), "tools:write".into()],
            365 * 86_400,
        )?;
        let session = SessionInfo {
            client_id: "local".into(),
            grant_id: grant.id,
            profile: args.profile.clone(),
            locale: "en".into(),
        };
        let dispatcher = Arc::new(McpDispatcher::new(
            Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>
        ));
        eprintln!("[yadori-hostd] listening on http://{addr}/mcp");
        eprintln!("[yadori-hostd] bearer token: {token}");
        let http_cfg = HttpConfig {
            bind_addr: addr,
            bearer_token: token,
            default_session: session,
        };
        serve_http(http_cfg, dispatcher).await?;
    } else {
        // Relay-only daemon mode
        let _ = tokio::signal::ctrl_c().await;
    }

    core.stop().await;
    Ok(())
}
