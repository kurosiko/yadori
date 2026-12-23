use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use clap::{Parser, Subcommand};
use http::{Response, StatusCode};
use serde::Deserialize;
use yadori_manifest::is_valid_plugin_id;
use yadori_package::{
    ICON_FILE, MANIFEST_FILE, README_FILE, SigningKeyPair, VerificationMode, pack_package,
    read_and_verify_package,
};
use yadori_runtime::{
    ApprovedCapabilities, CallContext, CancelHandle, DnsResolver, ExecutionMode,
    HickoryDnsResolver, HostCallbacks, HttpBackend, MockHttpBackend, PluginRuntime,
    ReqwestHttpBackend, RuntimeConfig, StaticDnsResolver, WitLogLevel,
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
    /// Inspect manifest, signature, warnings, and static WASM imports of a .yadori package.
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
        Some(path) => {
            let text = Zeroizing::new(std::fs::read_to_string(path)?);
            let raw = Zeroizing::new(BASE64.decode(text.trim())?);
            let arr: [u8; 32] = raw
                .as_slice()
                .try_into()
                .map_err(|_| anyhow::anyhow!("signing key must decode to 32 bytes"))?;
            Some(SigningKeyPair::from_secret_bytes(arr))
        }
        None => None,
    };
    let pkg = pack_package(&files, signer.as_ref())?;
    std::fs::write(out, &pkg)?;
    println!("packed {} ({} bytes)", out.display(), pkg.len());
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
    let out = serde_json::json!({
        "id": verified.manifest.id,
        "name": verified.manifest.name,
        "version": verified.manifest.version.to_string(),
        "publisher_fingerprint": verified.publisher_fingerprint,
        "wasm_sha256": verified.wasm_sha256,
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
