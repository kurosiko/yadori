use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use clap::{Parser, Subcommand, ValueEnum};
use http::{Response, StatusCode};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde::Deserialize;
use serde_json::{Value, json};
use yadori_core::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, PermissionDecisions,
    Platform, UserNotification, YadoriCore,
};
use yadori_manifest::is_valid_plugin_id;
use yadori_mcp::{McpDispatcher, SessionInfo};
use yadori_package::{
    ICON_FILE, MANIFEST_FILE, README_FILE, SigningKeyPair, VerificationMode, pack_package,
    read_and_verify_package,
};
use yadori_runtime::{
    ApprovedCapabilities, CallContext, CancelHandle, DnsResolver, ExecutionMode,
    HickoryDnsResolver, HostCallbacks, HttpBackend, MockHttpBackend, PluginRuntime,
    ReqwestHttpBackend, RuntimeConfig, StaticDnsResolver, WitLogLevel, inspect_wasm_interfaces,
};
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(name = "yadori", about = "Yadori developer CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Generate an Ed25519 signing key for .yadori packages.
    Keygen {
        /// Output path for the secret key (0600 permissions on Unix).
        out: PathBuf,
    },
    /// Plugin development commands.
    Plugin {
        #[command(subcommand)]
        action: PluginCommands,
    },
    /// Diagnostic and replay commands.
    Debug {
        #[command(subcommand)]
        action: DebugCommands,
    },
}

#[derive(Subcommand)]
enum DebugCommands {
    /// Replay recorded `req` frames from a JSONL file against core or a relay endpoint.
    Replay {
        file: PathBuf,
        #[arg(long, value_enum)]
        target: ReplayTarget,
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long, default_value = "default")]
        profile: String,
        #[arg(long = "plugin")]
        plugins: Vec<PathBuf>,
        #[arg(long)]
        allow_unsigned: bool,
        #[arg(long)]
        grant_all_plugin_permissions: bool,
        #[arg(long)]
        auto_approve: bool,
        #[arg(long)]
        pulley: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ReplayTarget {
    Core,
    Relay,
}

#[derive(Subcommand)]
enum PluginCommands {
    /// Scaffold a new Rust wasm32-wasip2 plugin crate.
    New {
        name: String,
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Build a plugin crate for wasm32-wasip2 release.
    Build {
        #[arg(long, default_value = "Cargo.toml")]
        manifest_path: PathBuf,
    },
    /// Pack and optionally sign a .yadori package.
    Pack {
        plugin_dir: PathBuf,
        #[arg(long)]
        wasm: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// Sign (or re-sign) an existing .yadori package with an Ed25519 key.
    Sign {
        file: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Inspect manifest, signature, warnings, and static WASM imports/exports of a .yadori package.
    Inspect {
        file: PathBuf,
        #[arg(long)]
        allow_unsigned: bool,
    },
    /// Execute a single tool call inside a .yadori package using the real Wasmtime runtime.
    Run {
        file: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long, default_value = "{}")]
        args: String,
        #[arg(long)]
        allow_net: bool,
        #[arg(long)]
        allow_storage: bool,
        #[arg(long)]
        allow_notify: bool,
        #[arg(long)]
        allow_unsigned: bool,
        #[arg(long)]
        pulley: bool,
        #[arg(long = "secret")]
        secrets: Vec<String>,
        #[arg(long, default_value = "{}")]
        config: String,
        #[arg(long)]
        http_mock: Option<PathBuf>,
    },
}

#[derive(Deserialize)]
struct MockHttpEntry {
    url: String,
    status: u16,
    body: String,
}

struct CliCallbacks {
    secrets: BTreeMap<String, String>,
    config: String,
}

impl HostCallbacks for CliCallbacks {
    fn kv_get(&self, _plugin_id: &str, _key: &str) -> Option<Vec<u8>> {
        None
    }

    fn kv_set(
        &self,
        _plugin_id: &str,
        _key: &str,
        _value: &[u8],
        _quota_bytes: u64,
    ) -> Result<(), String> {
        Ok(())
    }

    fn kv_delete(&self, _plugin_id: &str, _key: &str) {}

    fn kv_list_keys(&self, _plugin_id: &str, _prefix: &str) -> Vec<String> {
        Vec::new()
    }

    fn get_secret(&self, _plugin_id: &str, key: &str) -> Option<Zeroizing<String>> {
        self.secrets.get(key).map(|s| Zeroizing::new(s.clone()))
    }

    fn get_config(&self, _plugin_id: &str) -> String {
        self.config.clone()
    }

    fn on_log(&self, plugin_id: &str, level: WitLogLevel, message: &str) {
        eprintln!("[{plugin_id}:{level:?}] {message}");
    }

    fn on_progress(
        &self,
        _request_id: &str,
        progress: f64,
        total: Option<f64>,
        message: Option<&str>,
    ) {
        eprintln!("[progress] {progress}/{total:?} {}", message.unwrap_or(""));
    }

    fn on_notify(&self, plugin_id: &str, title: &str, body: &str) -> Result<(), String> {
        eprintln!("[notify:{plugin_id}] {title}: {body}");
        Ok(())
    }

    fn on_plugin_auto_disabled(&self, plugin_id: &str, reason: &str) {
        eprintln!("[auto-disabled:{plugin_id}] {reason}");
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Keygen { out } => cmd_keygen(&out),
        Commands::Plugin { action } => match action {
            PluginCommands::New { name, dir } => cmd_plugin_new(&name, dir.as_deref()),
            PluginCommands::Build { manifest_path } => cmd_plugin_build(&manifest_path),
            PluginCommands::Pack {
                plugin_dir,
                wasm,
                out,
                key,
            } => cmd_plugin_pack(&plugin_dir, &wasm, &out, key.as_deref()),
            PluginCommands::Sign { file, key, out } => cmd_plugin_sign(&file, &key, out.as_deref()),
            PluginCommands::Inspect {
                file,
                allow_unsigned,
            } => cmd_plugin_inspect(&file, allow_unsigned).await,
            PluginCommands::Run {
                file,
                tool,
                args,
                allow_net,
                allow_storage,
                allow_notify,
                allow_unsigned,
                pulley,
                secrets,
                config,
                http_mock,
            } => {
                cmd_plugin_run(
                    &file,
                    &tool,
                    &args,
                    ApprovedCapabilities {
                        network: allow_net,
                        storage: allow_storage,
                        notifications: allow_notify,
                    },
                    allow_unsigned,
                    pulley,
                    &secrets,
                    &config,
                    http_mock.as_deref(),
                )
                .await
            }
        },
        Commands::Debug { action } => match action {
            DebugCommands::Replay {
                file,
                target,
                url,
                token,
                data_dir,
                profile,
                plugins,
                allow_unsigned,
                grant_all_plugin_permissions,
                auto_approve,
                pulley,
            } => {
                cmd_debug_replay(
                    &file,
                    target,
                    url.as_deref(),
                    token.as_deref(),
                    data_dir.as_deref(),
                    &profile,
                    &plugins,
                    allow_unsigned,
                    grant_all_plugin_permissions,
                    auto_approve,
                    pulley,
                )
                .await
            }
        },
    }
}

fn cmd_keygen(out: &Path) -> Result<()> {
    let kp = SigningKeyPair::generate();
    let encoded = Zeroizing::new(BASE64.encode(*kp.to_secret_bytes()));
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(out)?;
        f.write_all(encoded.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(out, encoded.as_bytes())?;
    }
    println!("public_key: {}", kp.public_key_base64());
    println!("fingerprint_sha256: {}", kp.fingerprint_sha256());
    Ok(())
}

fn cmd_plugin_new(name: &str, dir: Option<&Path>) -> Result<()> {
    if !is_valid_plugin_id(name) {
        bail!("plugin name '{name}' must match ^[a-z][a-z0-9_]{{1,23}}$ without '__'");
    }
    let root = dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(name));
    std::fs::create_dir_all(root.join("src"))?;
    let cargo_toml = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nyadori-plugin-sdk = {{ path = \"../sdk/rust/yadori-plugin-sdk\" }}\n"
    );
    let manifest = serde_json::json!({
        "schema_version": 1,
        "id": name,
        "name": name,
        "version": "0.1.0",
        "description": format!("{name} Yadori plugin"),
        "runtime": {
            "kind": "wasm-component",
            "world": "yadori:plugin/plugin@0.1.0",
            "entrypoint": "plugin.wasm"
        },
        "permissions": {},
        "tools": [
            {
                "name": "hello",
                "annotations": { "readOnlyHint": true },
                "default_policy": "allow"
            }
        ]
    });
    let lib_rs = "use yadori_plugin_sdk::{\n    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,\n    text_result,\n};\n\nstruct Plugin;\n\nimpl ToolHandler for Plugin {\n    fn list_tools() -> Vec<ToolDef> {\n        vec![ToolDef {\n            name: \"hello\".into(),\n            title: Some(\"Hello\".into()),\n            description: \"Sample tool\".into(),\n            input_schema: r#\"{\"type\":\"object\"}\"#.into(),\n            output_schema: None,\n            annotations: ToolAnnotations {\n                read_only: true,\n                destructive: false,\n                idempotent: true,\n                open_world: false,\n            },\n        }]\n    }\n\n    fn call_tool(_name: String, _args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {\n        Ok(text_result(\"hello from yadori\"))\n    }\n}\n\nexport_plugin!(Plugin);\n";
    std::fs::write(root.join("Cargo.toml"), cargo_toml)?;
    std::fs::write(
        root.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    std::fs::write(root.join("src/lib.rs"), lib_rs)?;
    println!("scaffolded plugin at {}", root.display());
    Ok(())
}

fn cmd_plugin_build(manifest_path: &Path) -> Result<()> {
    let status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-wasip2",
            "--manifest-path",
        ])
        .arg(manifest_path)
        .status()
        .context("failed to invoke cargo build")?;
    if !status.success() {
        bail!("plugin build failed");
    }
    Ok(())
}

fn cmd_plugin_pack(
    plugin_dir: &Path,
    wasm: &Path,
    out: &Path,
    key_path: Option<&Path>,
) -> Result<()> {
    let manifest_bytes = std::fs::read(plugin_dir.join(MANIFEST_FILE))?;
    let wasm_bytes = std::fs::read(wasm)?;
    let mut files = BTreeMap::from([
        (MANIFEST_FILE.to_string(), manifest_bytes),
        ("plugin.wasm".to_string(), wasm_bytes),
    ]);
    for optional in [ICON_FILE, README_FILE] {
        let p = plugin_dir.join(optional);
        if p.exists() {
            files.insert(optional.to_string(), std::fs::read(p)?);
        }
    }
    let signer = match key_path {
        Some(path) => Some(load_signing_key(path)?),
        None => None,
    };
    let pkg = pack_package(&files, signer.as_ref())?;
    std::fs::write(out, &pkg)?;
    println!("packed {} ({} bytes)", out.display(), pkg.len());
    Ok(())
}

fn load_signing_key(path: &Path) -> Result<SigningKeyPair> {
    let text = Zeroizing::new(std::fs::read_to_string(path)?);
    let raw = Zeroizing::new(BASE64.decode(text.trim())?);
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("signing key must decode to 32 bytes"))?;
    Ok(SigningKeyPair::from_secret_bytes(arr))
}

fn cmd_plugin_sign(file: &Path, key_path: &Path, out: Option<&Path>) -> Result<()> {
    let bytes = std::fs::read(file)?;
    let verified = read_and_verify_package(&bytes, VerificationMode::AllowUnsignedDev)?;
    let signer = load_signing_key(key_path)?;
    let signed = pack_package(&verified.files, Some(&signer))?;

    let dest = out.unwrap_or(file);
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".{}.sign.tmp",
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("pkg")
    );
    let tmp_path = parent.join(tmp_name);
    std::fs::write(&tmp_path, &signed)?;
    std::fs::rename(&tmp_path, dest)?;

    println!("signed {} ({} bytes)", dest.display(), signed.len());
    println!("fingerprint_sha256: {}", signer.fingerprint_sha256());
    Ok(())
}

async fn cmd_plugin_inspect(file: &Path, allow_unsigned: bool) -> Result<()> {
    let bytes = std::fs::read(file)?;
    let mode = if allow_unsigned {
        VerificationMode::AllowUnsignedDev
    } else {
        VerificationMode::RequireSignature
    };
    let verified = read_and_verify_package(&bytes, mode)?;
    let interfaces =
        inspect_wasm_interfaces(&verified.wasm_bytes).map_err(|e| anyhow::anyhow!(e))?;
    let out = serde_json::json!({
        "id": verified.manifest.id,
        "name": verified.manifest.name,
        "version": verified.manifest.version.to_string(),
        "publisher_fingerprint": verified.publisher_fingerprint,
        "wasm_sha256": verified.wasm_sha256,
        "imports": interfaces.imports,
        "exports": interfaces.exports,
        "permissions": verified.manifest.permissions,
        "secrets": verified.manifest.secrets,
        "tools": verified.manifest.tools,
        "warnings": verified.warnings.iter().map(|w| format!("{w:?}")).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_plugin_run(
    file: &Path,
    tool: &str,
    args: &str,
    approved: ApprovedCapabilities,
    allow_unsigned: bool,
    pulley: bool,
    secrets_kv: &[String],
    config: &str,
    http_mock: Option<&Path>,
) -> Result<()> {
    let bytes = std::fs::read(file)?;
    let mode = if allow_unsigned {
        VerificationMode::AllowUnsignedDev
    } else {
        VerificationMode::RequireSignature
    };
    let verified = read_and_verify_package(&bytes, mode)?;

    let mut secrets = BTreeMap::new();
    for pair in secrets_kv {
        let (k, v) = pair
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("--secret must be KEY=VALUE"))?;
        secrets.insert(k.to_string(), v.to_string());
    }

    let (dns, http_backend): (Arc<dyn DnsResolver>, Arc<dyn HttpBackend>) =
        if let Some(mock_path) = http_mock {
            let text = std::fs::read_to_string(mock_path)?;
            let entries: Vec<MockHttpEntry> = serde_json::from_str(&text)?;
            let mut dns_builder = StaticDnsResolver::default();
            let mut map = BTreeMap::new();
            for entry in entries {
                if let Ok(uri) = entry.url.parse::<http::Uri>()
                    && let Some(host) = uri.host()
                {
                    dns_builder = dns_builder
                        .with_entry(host, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
                }
                map.insert(entry.url, (entry.status, entry.body));
            }
            let backend = MockHttpBackend::new(Arc::new(move |req| {
                let url = req.uri.to_string();
                let (status, body) = map
                    .get(&url)
                    .cloned()
                    .unwrap_or((404, "mock not found".into()));
                Ok(Response::builder()
                    .status(StatusCode::from_u16(status).unwrap_or(StatusCode::OK))
                    .body(Bytes::from(body))
                    .unwrap())
            }));
            (Arc::new(dns_builder), Arc::new(backend))
        } else {
            (
                Arc::new(HickoryDnsResolver::new().map_err(|e| anyhow::anyhow!(e))?),
                Arc::new(ReqwestHttpBackend),
            )
        };

    let rt = PluginRuntime::new(
        RuntimeConfig {
            execution_mode: if pulley {
                ExecutionMode::Pulley
            } else {
                ExecutionMode::Cranelift
            },
            ..Default::default()
        },
        Arc::new(CliCallbacks {
            secrets,
            config: config.to_string(),
        }),
        dns,
        http_backend,
    )?;

    let plugin_id = verified.manifest.id.clone();
    rt.load_plugin(verified.manifest, &verified.wasm_bytes, approved)
        .await?;
    let outcome = rt
        .call_tool(
            &plugin_id,
            tool,
            args,
            CallContext {
                request_id: "cli".into(),
                client_id: "cli".into(),
                profile: "cli".into(),
                locale: "en".into(),
            },
            CancelHandle::new(),
        )
        .await?;
    println!("{}", serde_json::to_string_pretty(&outcome.result)?);
    Ok(())
}

struct ReplayPlatform {
    signing_key: SigningKey,
    seal_key: Zeroizing<[u8; 32]>,
    auto_approve: bool,
    core: Mutex<Option<Arc<YadoriCore>>>,
}

impl ReplayPlatform {
    fn new_ephemeral(auto_approve: bool) -> Result<Self> {
        let mut sign_bytes = Zeroizing::new([0u8; 32]);
        rand::fill(sign_bytes.as_mut());
        let signing_key = SigningKey::from_bytes((&*sign_bytes).into())
            .context("failed to initialize ephemeral P-256 signing key")?;
        let mut seal_key = Zeroizing::new([0u8; 32]);
        rand::fill(seal_key.as_mut());
        Ok(Self {
            signing_key,
            seal_key,
            auto_approve,
            core: Mutex::new(None),
        })
    }
}

impl Platform for ReplayPlatform {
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
        let plain = cipher
            .decrypt(&Nonce::from(nonce_arr), &sealed[12..])
            .map_err(|e| format!("AES-GCM decrypt failed: {e}"))?;
        Ok(Zeroizing::new(plain))
    }

    fn notify(&self, n: UserNotification) -> Result<(), String> {
        eprintln!("[replay:notify] {}: {}", n.title, n.body);
        Ok(())
    }

    fn request_approval(&self, req: ApprovalRequest) {
        if let Some(core) = self.core.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            let decision = if self.auto_approve {
                ApprovalDecision::AllowOnce
            } else {
                ApprovalDecision::Deny
            };
            core.resolve_approval(&req.id, decision);
        }
    }

    fn request_consent(&self, req: ConsentRequest) {
        if let Some(core) = self.core.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            core.resolve_consent(&req.id, false);
        }
    }

    fn on_event(&self, _ev: CoreEvent) {}
}

fn is_redacted_body(body: &Value) -> bool {
    let Some(obj) = body.as_object() else {
        return false;
    };
    obj.contains_key("sha256")
        && obj.contains_key("bytes")
        && !obj.contains_key("jsonrpc")
        && !obj.contains_key("method")
}

struct ReplayFrame {
    id: Option<String>,
    body: Value,
}

fn load_replay_frames(path: &Path) -> Result<Vec<ReplayFrame>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read frames file {}", path.display()))?;
    let mut frames = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: Value = serde_json::from_str(trimmed)
            .with_context(|| format!("invalid JSON at line {}", idx + 1))?;
        if entry.get("dir").and_then(Value::as_str) != Some("in")
            || entry.get("t").and_then(Value::as_str) != Some("req")
        {
            continue;
        }
        let req_id = entry
            .get("id")
            .or_else(|| entry.pointer("/frame/id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let Some(body) = entry.pointer("/frame/body") else {
            eprintln!(
                "[replay] skipping line {}: missing frame.body (re-record with --record-bodies)",
                idx + 1
            );
            continue;
        };
        if is_redacted_body(body) {
            eprintln!(
                "[replay] skipping redacted req frame at line {} (id={}): body was hashed; re-record with --record-bodies",
                idx + 1,
                req_id.as_deref().unwrap_or("-")
            );
            continue;
        }
        frames.push(ReplayFrame {
            id: req_id,
            body: body.clone(),
        });
    }
    Ok(frames)
}

#[allow(clippy::too_many_arguments)]
async fn cmd_debug_replay(
    file: &Path,
    target: ReplayTarget,
    url: Option<&str>,
    token: Option<&str>,
    data_dir: Option<&Path>,
    profile: &str,
    plugins: &[PathBuf],
    allow_unsigned: bool,
    grant_all_plugin_permissions: bool,
    auto_approve: bool,
    pulley: bool,
) -> Result<()> {
    let frames = load_replay_frames(file)?;
    match target {
        ReplayTarget::Core => {
            let temp_dir = if data_dir.is_none() {
                Some(tempfile::tempdir()?)
            } else {
                None
            };
            let resolved_dir = data_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(|| temp_dir.as_ref().unwrap().path().to_path_buf());
            std::fs::create_dir_all(&resolved_dir)?;

            let platform = Arc::new(ReplayPlatform::new_ephemeral(auto_approve)?);
            let cfg = CoreConfig {
                data_dir: resolved_dir,
                execution_mode: if pulley {
                    ExecutionMode::Pulley
                } else {
                    ExecutionMode::Cranelift
                },
                verification_mode: if allow_unsigned {
                    VerificationMode::AllowUnsignedDev
                } else {
                    VerificationMode::RequireSignature
                },
                ..Default::default()
            };
            let core = YadoriCore::new(cfg, platform.clone())?;
            *platform.core.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&core));
            core.start().await?;
            let prof = core.upsert_profile(profile, profile, profile)?;
            if !plugins.is_empty() {
                let decisions = PermissionDecisions {
                    network: grant_all_plugin_permissions,
                    storage: grant_all_plugin_permissions,
                    notifications: grant_all_plugin_permissions,
                };
                let mut assigned = prof.plugin_ids.clone();
                for path in plugins {
                    let pkg = std::fs::read(path)
                        .with_context(|| format!("failed to read plugin {}", path.display()))?;
                    let info = core.install_package_direct(&pkg, decisions).await?;
                    if !assigned.contains(&info.id) {
                        assigned.push(info.id);
                    }
                }
                core.set_profile_plugins(&prof.id, &assigned)?;
            }
            let grant = core.create_grant(
                "replay",
                Some("yadori-debug-replay".into()),
                profile,
                vec!["tools:read".into(), "tools:write".into()],
                3600,
            )?;
            let session = SessionInfo {
                client_id: "replay".into(),
                grant_id: grant.id,
                profile: profile.to_string(),
                locale: "en".into(),
            };
            let dispatcher =
                McpDispatcher::new(Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>);
            for frame in frames {
                if let Some(resp) = dispatcher
                    .handle_message_with_request_id(&frame.body, &session, frame.id, None)
                    .await
                {
                    println!("{}", serde_json::to_string(&resp)?);
                }
            }
            core.stop().await;
            Ok(())
        }
        ReplayTarget::Relay => {
            let Some(endpoint) = url else {
                bail!("--url is required when --target relay");
            };
            let client = reqwest::Client::new();
            let init_body = json!({
                "jsonrpc": "2.0",
                "id": "replay-init",
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "yadori-debug-replay", "version": env!("CARGO_PKG_VERSION") }
                }
            });
            let mut init_req = client
                .post(endpoint)
                .header("Accept", "application/json, text/event-stream")
                .json(&init_body);
            if let Some(tok) = token {
                init_req = init_req.bearer_auth(tok);
            }
            let init_res = init_req.send().await.context("initialize request failed")?;
            let status = init_res.status();
            let session_id = init_res
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            if !status.is_success() {
                let err_text = init_res.text().await.unwrap_or_default();
                bail!("relay initialize failed with HTTP {status}: {err_text}");
            }
            let Some(sid) = session_id else {
                bail!("relay initialize response missing Mcp-Session-Id header");
            };

            let mut initialized_req = client
                .post(endpoint)
                .header("Mcp-Session-Id", &sid)
                .header("Accept", "application/json, text/event-stream")
                .json(&json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/initialized"
                }));
            if let Some(tok) = token {
                initialized_req = initialized_req.bearer_auth(tok);
            }
            let _ = initialized_req.send().await;

            for frame in frames {
                let mut req = client
                    .post(endpoint)
                    .header("Mcp-Session-Id", &sid)
                    .header("Accept", "application/json, text/event-stream")
                    .json(&frame.body);
                if let Some(tok) = token {
                    req = req.bearer_auth(tok);
                }
                let res = req.send().await.context("replay request failed")?;
                let text = res.text().await.unwrap_or_default();
                println!("{}", text.trim());
            }
            Ok(())
        }
    }
}
