use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context as _, Result, bail};
use clap::Parser;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use tracing_subscriber::EnvFilter;
use yadori_core::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, PermissionDecisions,
    Platform, UserNotification, YadoriCore,
};
use yadori_mcp::{HttpConfig, McpDispatcher, SessionInfo, serve_http, serve_stdio};
use yadori_package::VerificationMode;
use yadori_runtime::ExecutionMode;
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

    /// Bearer token for --http (randomly generated and printed to stderr when omitted).
    #[arg(long)]
    token: Option<String>,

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

    /// Automatically approve `ask` policy prompts (debug only).
    #[arg(long)]
    auto_approve: bool,

    /// Automatically deny `ask` policy prompts.
    #[arg(long)]
    auto_deny: bool,

    /// Enable debug-level tracing logs on stderr.
    #[arg(long)]
    trace: bool,
}

#[derive(Clone, Copy)]
enum ApprovalMode {
    Prompt,
    AutoApprove,
    AutoDeny,
}

struct LocalPlatform {
    signing_key: SigningKey,
    seal_key: Zeroizing<[u8; 32]>,
    approval_mode: ApprovalMode,
    core: Mutex<Option<Arc<YadoriCore>>>,
}

impl LocalPlatform {
    fn load_or_create(data_dir: &Path, approval_mode: ApprovalMode) -> Result<Self> {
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
            approval_mode,
            core: Mutex::new(None),
        })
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
        let decision = match self.approval_mode {
            ApprovalMode::AutoApprove => ApprovalDecision::AllowOnce,
            ApprovalMode::AutoDeny => ApprovalDecision::Deny,
            ApprovalMode::Prompt => {
                eprintln!(
                    "[yadori-hostd] approval requested: {}.{} (client={}, reason={})",
                    req.plugin_id, req.tool, req.client_id, req.reason
                );
                eprint!("[yadori-hostd] allow once [y], allow 1h [h], deny [N]: ");
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                match line.trim().to_ascii_lowercase().as_str() {
                    "y" | "yes" => ApprovalDecision::AllowOnce,
                    "h" => ApprovalDecision::AllowForHour,
                    _ => ApprovalDecision::Deny,
                }
            }
        };
        if let Some(core) = self.core.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            core.resolve_approval(&req.id, decision);
        }
    }

    fn request_consent(&self, req: ConsentRequest) {
        tracing::info!(
            cid = %req.id,
            client_id = %req.client_id,
            profile = %req.profile_slug,
            match_code = %req.match_code,
            "consent requested (no relay configured in M1 hostd)"
        );
    }

    fn on_event(&self, ev: CoreEvent) {
        tracing::debug!(event = ?ev, "core event");
    }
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

    if !args.stdio && args.http.is_none() {
        bail!("specify either --stdio or --http <LOOPBACK_ADDR>");
    }
    if let Some(addr) = args.http
        && !addr.ip().is_loopback()
    {
        bail!("--http must bind to a loopback address (127.0.0.1 or ::1), got {addr}");
    }

    let approval_mode = if args.auto_approve {
        ApprovalMode::AutoApprove
    } else if args.auto_deny {
        ApprovalMode::AutoDeny
    } else {
        ApprovalMode::Prompt
    };

    std::fs::create_dir_all(&args.data_dir)?;
    let platform = Arc::new(LocalPlatform::load_or_create(
        &args.data_dir,
        approval_mode,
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
        ..Default::default()
    };
    let core = YadoriCore::new(config, platform.clone())?;
    *platform.core.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&core));
    core.start().await?;

    // Install any packages supplied via --plugin and assign them to the active profile
    if !args.plugins.is_empty() {
        let decisions = PermissionDecisions {
            network: args.grant_all_plugin_permissions,
            storage: args.grant_all_plugin_permissions,
            notifications: args.grant_all_plugin_permissions,
        };
        let mut assigned: Vec<String> = core
            .list_profiles()?
            .into_iter()
            .find(|p| p.slug == args.profile || p.id == args.profile)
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
        let prof = core.upsert_profile(&args.profile, &args.profile, &args.profile)?;
        core.set_profile_plugins(&prof.id, &assigned)?;
    }

    // Create a local session grant for stdio/localhost MCP clients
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

    if args.stdio {
        serve_stdio(dispatcher, session).await?;
    } else if let Some(addr) = args.http {
        let token = match args.token {
            Some(t) => t,
            None => {
                let mut raw = [0u8; 24];
                rand::fill(&mut raw);
                let generated = hex::encode(raw);
                eprintln!("[yadori-hostd] listening on http://{addr}/mcp");
                eprintln!("[yadori-hostd] bearer token: {generated}");
                generated
            }
        };
        let http_cfg = HttpConfig {
            bind_addr: addr,
            bearer_token: token,
            default_session: session,
        };
        serve_http(http_cfg, dispatcher).await?;
    }

    core.stop().await;
    Ok(())
}
