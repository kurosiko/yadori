use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Response, StatusCode};
use yadori_manifest::{
    DefaultPolicy, Manifest, ManifestTool, NetworkRule, Permissions, ResourceLimits, RuntimeSpec,
    SUPPORTED_WORLD, SecretDecl, StorageKind, StoragePermission, ToolAnnotations,
};
use yadori_runtime::{
    ApprovedCapabilities, CallContext, CancelHandle, Content, ExecutionMode, HostCallbacks,
    InspectError, MockHttpBackend, PluginRuntime, RuntimeConfig, RuntimeError, StaticDnsResolver,
    ToolError, WitLogLevel,
};
use zeroize::Zeroizing;

static WASM_DIR: OnceLock<PathBuf> = OnceLock::new();

fn build_all_wasm_plugins() -> &'static PathBuf {
    WASM_DIR.get_or_init(|| {
        let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let target_dir = workspace_root.join("target").join("wasm-plugins");
        let pkgs = [
            "hello",
            "echo-http",
            "evil-loop",
            "evil-memory",
            "evil-output",
            "evil-trap",
            "evil-import-notify",
            "evil-import-fs",
            "evil-egress",
            "evil-secrets",
            "evil-kv",
            "evil-mismatch",
            "evil-flood",
            "evil-names",
            "evil-desc",
            "evil-desc-inject",
        ];
        let mut cmd = Command::new("cargo");
        cmd.current_dir(&workspace_root)
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--target-dir",
            ])
            .arg(&target_dir);
        for p in pkgs {
            cmd.args(["-p", p]);
        }
        let status = cmd
            .status()
            .expect("failed to invoke cargo for wasm plugins");
        assert!(status.success(), "failed to build wasm test plugins");
        target_dir.join("wasm32-wasip2").join("release")
    })
}

fn load_wasm(crate_name: &str) -> Vec<u8> {
    let file_name = format!("{}.wasm", crate_name.replace('-', "_"));
    let path = build_all_wasm_plugins().join(file_name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {path:?}: {e}"))
}

#[derive(Default)]
struct TestCallbacks {
    kv: Mutex<BTreeMap<(String, String), Vec<u8>>>,
    secrets: Mutex<BTreeMap<(String, String), String>>,
    disabled_events: Mutex<Vec<(String, String)>>,
    notify_count: AtomicUsize,
}

impl HostCallbacks for TestCallbacks {
    fn kv_get(&self, plugin_id: &str, key: &str) -> Option<Vec<u8>> {
        self.kv
            .lock()
            .unwrap()
            .get(&(plugin_id.to_string(), key.to_string()))
            .cloned()
    }

    fn kv_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: &[u8],
        quota_bytes: u64,
    ) -> Result<(), String> {
        let mut map = self.kv.lock().unwrap();
        let current: u64 = map
            .iter()
            .filter(|((p, _), _)| p == plugin_id)
            .map(|((_, k), v)| (k.len() + v.len()) as u64)
            .sum();
        let existing = map
            .get(&(plugin_id.to_string(), key.to_string()))
            .map_or(0, |v| (key.len() + v.len()) as u64);
        let projected = current - existing + (key.len() + value.len()) as u64;
        if projected > quota_bytes {
            return Err("quota exceeded".into());
        }
        map.insert((plugin_id.to_string(), key.to_string()), value.to_vec());
        Ok(())
    }

    fn kv_delete(&self, plugin_id: &str, key: &str) {
        self.kv
            .lock()
            .unwrap()
            .remove(&(plugin_id.to_string(), key.to_string()));
    }

    fn kv_list_keys(&self, plugin_id: &str, prefix: &str) -> Vec<String> {
        self.kv
            .lock()
            .unwrap()
            .keys()
            .filter(|(p, k)| p == plugin_id && k.starts_with(prefix))
            .map(|(_, k)| k.clone())
            .collect()
    }

    fn get_secret(&self, plugin_id: &str, key: &str) -> Option<Zeroizing<String>> {
        self.secrets
            .lock()
            .unwrap()
            .get(&(plugin_id.to_string(), key.to_string()))
            .map(|s| Zeroizing::new(s.clone()))
    }

    fn get_config(&self, _plugin_id: &str) -> String {
        "{}".into()
    }

    fn on_log(&self, _plugin_id: &str, _level: WitLogLevel, _message: &str) {}

    fn on_progress(
        &self,
        _request_id: &str,
        _progress: f64,
        _total: Option<f64>,
        _message: Option<&str>,
    ) {
    }

    fn on_notify(&self, _plugin_id: &str, _title: &str, _body: &str) -> Result<(), String> {
        self.notify_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_plugin_auto_disabled(&self, plugin_id: &str, reason: &str) {
        self.disabled_events
            .lock()
            .unwrap()
            .push((plugin_id.to_string(), reason.to_string()));
    }
}

fn test_manifest(id: &str, tool: &str) -> Manifest {
    Manifest {
        schema_version: 1,
        id: id.into(),
        name: id.into(),
        version: "0.1.0".parse().unwrap(),
        description: "test plugin".into(),
        author: None,
        min_host_version: None,
        runtime: RuntimeSpec {
            kind: "wasm-component".into(),
            world: SUPPORTED_WORLD.into(),
            entrypoint: "plugin.wasm".into(),
        },
        permissions: Permissions::default(),
        secrets: Vec::new(),
        config_schema: None,
        tools: vec![ManifestTool {
            name: tool.into(),
            title: None,
            description: None,
            annotations: ToolAnnotations {
                read_only_hint: true,
                ..Default::default()
            },
            default_policy: DefaultPolicy::Allow,
        }],
        limits: ResourceLimits::default(),
    }
}

fn test_ctx(req: &str) -> CallContext {
    CallContext {
        request_id: req.into(),
        client_id: "c1".into(),
        profile: "dev".into(),
        locale: "en".into(),
    }
}

fn extract_text(outcome: &yadori_runtime::CallOutcome) -> String {
    match outcome
        .result
        .as_ref()
        .expect("expected Ok tool result")
        .content
        .first()
    {
        Some(Content::Text(s)) => s.clone(),
        other => panic!("unexpected content: {other:?}"),
    }
}

#[tokio::test]
async fn hello_runs_on_cranelift_and_pulley_with_cache() {
    let dir = tempfile::tempdir().unwrap();
    let wasm = load_wasm("hello");
    let manifest = test_manifest("hello", "greet");

    for mode in [ExecutionMode::Cranelift, ExecutionMode::Pulley] {
        let cfg = RuntimeConfig {
            cache_dir: Some(dir.path().to_path_buf()),
            execution_mode: mode,
            ..Default::default()
        };
        let cb = Arc::new(TestCallbacks::default());
        let dns = Arc::new(StaticDnsResolver::default());
        let http = Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!())));

        let rt1 = PluginRuntime::new(cfg.clone(), cb.clone(), dns.clone(), http.clone()).unwrap();
        rt1.load_plugin(manifest.clone(), &wasm, ApprovedCapabilities::default())
            .await
            .unwrap();
        assert_eq!(rt1.last_load_was_cache_hit("hello"), Some(false));

        let out = rt1
            .call_tool(
                "hello",
                "greet",
                r#"{"name":"Yadori"}"#,
                test_ctx("r1"),
                CancelHandle::new(),
            )
            .await
            .unwrap();
        assert_eq!(extract_text(&out), "hello, Yadori!");

        // Second runtime instance should reuse the .cwasm cache
        let rt2 = PluginRuntime::new(cfg, cb, dns, http).unwrap();
        rt2.load_plugin(manifest.clone(), &wasm, ApprovedCapabilities::default())
            .await
            .unwrap();
        assert_eq!(rt2.last_load_was_cache_hit("hello"), Some(true));
    }
}

#[tokio::test]
async fn echo_http_works_with_sanitized_egress_logs() {
    let wasm = load_wasm("echo-http");
    let mut manifest = test_manifest("echo_http", "fetch");
    manifest.permissions.network = vec![NetworkRule {
        host: "api.example.com".into(),
        schemes: vec!["https".into()],
        ports: vec![443],
    }];

    let dns = Arc::new(StaticDnsResolver::default().with_entry(
        "api.example.com",
        vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
    ));
    let http = Arc::new(MockHttpBackend::new(Arc::new(|req| {
        assert_eq!(req.host, "api.example.com");
        assert_eq!(req.resolved_ip, "93.184.216.34".parse::<IpAddr>().unwrap());
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from_static(b"ok-body"))
            .unwrap())
    })));
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        dns,
        http,
    )
    .unwrap();
    rt.load_plugin(
        manifest,
        &wasm,
        ApprovedCapabilities {
            network: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let out = rt
        .call_tool(
            "echo_http",
            "fetch",
            r#"{"url":"https://api.example.com/secret/path?token=abc"}"#,
            test_ctx("r_http"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&extract_text(&out)).unwrap();
    assert_eq!(json["status"], 200);
    assert_eq!(json["body"], "ok-body");
    assert_eq!(out.egress_logs.len(), 1);
    assert_eq!(out.egress_logs[0].host, "api.example.com");
    assert_eq!(out.egress_logs[0].status, 200);
    let serialized = serde_json::to_string(&out.egress_logs).unwrap();
    assert!(!serialized.contains("secret"));
    assert!(!serialized.contains("token=abc"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evil_loop_times_out_and_cancels() {
    let wasm = load_wasm("evil-loop");
    let mut manifest = test_manifest("evil_loop", "spin");
    manifest.limits.timeout_ms = 120;
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();
    rt.load_plugin(manifest, &wasm, ApprovedCapabilities::default())
        .await
        .unwrap();

    let t0 = Instant::now();
    let err = rt
        .call_tool(
            "evil_loop",
            "spin",
            "{}",
            test_ctx("t1"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RuntimeError::Timeout), "got {err:?}");
    assert!(
        t0.elapsed() <= Duration::from_millis(220),
        "timeout took {:?}",
        t0.elapsed()
    );

    // Cancellation stops execution promptly
    let cancel = CancelHandle::new();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        cancel_trigger.cancel();
    });
    let t1 = Instant::now();
    let err = rt
        .call_tool("evil_loop", "spin", "{}", test_ctx("t2"), cancel)
        .await
        .unwrap_err();
    assert!(matches!(err, RuntimeError::Cancelled), "got {err:?}");
    assert!(t1.elapsed() < Duration::from_millis(100));
}

#[tokio::test]
async fn evil_memory_and_evil_output_are_blocked() {
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();

    let mut mem_manifest = test_manifest("evil_memory", "grow");
    mem_manifest.limits.memory_mb = 16;
    rt.load_plugin(
        mem_manifest,
        &load_wasm("evil-memory"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let err = rt
        .call_tool(
            "evil_memory",
            "grow",
            "{}",
            test_ctx("m1"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, RuntimeError::MemoryLimit(_) | RuntimeError::Trap(_)),
        "expected MemoryLimit/Trap, got {err:?}"
    );

    let mut out_manifest = test_manifest("evil_output", "blast");
    out_manifest.limits.max_output_kb = 512;
    rt.load_plugin(
        out_manifest,
        &load_wasm("evil-output"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let err = rt
        .call_tool(
            "evil_output",
            "blast",
            "{}",
            test_ctx("o1"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, RuntimeError::OutputTooLarge { .. }),
        "expected OutputTooLarge, got {err:?}"
    );
}

#[tokio::test]
async fn evil_trap_auto_disables_on_fifth_trap() {
    let cb = Arc::new(TestCallbacks::default());
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        cb.clone(),
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();
    rt.load_plugin(
        test_manifest("evil_trap", "boom"),
        &load_wasm("evil-trap"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();

    for i in 1..=5 {
        let err = rt
            .call_tool(
                "evil_trap",
                "boom",
                "{}",
                test_ctx(&format!("tr{i}")),
                CancelHandle::new(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, RuntimeError::Trap(_)), "call {i}: {err:?}");
    }
    assert!(rt.is_plugin_disabled("evil_trap"));
    assert_eq!(cb.disabled_events.lock().unwrap().len(), 1);
    let err = rt
        .call_tool(
            "evil_trap",
            "boom",
            "{}",
            test_ctx("tr6"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RuntimeError::PluginDisabled(_)));
}

#[tokio::test]
async fn evil_imports_rejected_statically() {
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();

    // Undeclared notify
    let err = rt
        .load_plugin(
            test_manifest("evil_import_notify", "ping"),
            &load_wasm("evil-import-notify"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            RuntimeError::Inspect(InspectError::UnauthorizedCapability { .. })
        ),
        "got {err:?}"
    );

    // Declared notify, NOT approved -> still rejected
    let mut notify_m = test_manifest("evil_import_notify", "ping");
    notify_m.permissions.notifications = true;
    let err = rt
        .load_plugin(
            notify_m,
            &load_wasm("evil-import-notify"),
            ApprovedCapabilities {
                notifications: false,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        RuntimeError::Inspect(InspectError::UnauthorizedCapability { .. })
    ));

    // Filesystem import -> unconditionally forbidden
    let err = rt
        .load_plugin(
            test_manifest("evil_import_fs", "read"),
            &load_wasm("evil-import-fs"),
            ApprovedCapabilities {
                network: true,
                storage: true,
                notifications: true,
            },
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, RuntimeError::Inspect(InspectError::ForbiddenImport(_))),
        "got {err:?}"
    );
}

#[tokio::test]
async fn evil_egress_blocks_disallowed_targets_and_does_not_follow_redirects() {
    let wasm = load_wasm("evil-egress");
    let mut manifest = test_manifest("evil_egress", "probe");
    manifest.permissions.network = vec![
        NetworkRule {
            host: "allowed.example.com".into(),
            schemes: vec!["https".into()],
            ports: vec![443],
        },
        NetworkRule {
            host: "rebind.example.com".into(),
            schemes: vec!["https".into()],
            ports: vec![443],
        },
    ];
    let dns = Arc::new(
        StaticDnsResolver::default()
            .with_entry(
                "allowed.example.com",
                vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
            )
            .with_entry(
                "rebind.example.com",
                vec!["127.0.0.1".parse::<IpAddr>().unwrap()],
            ),
    );
    let http = Arc::new(MockHttpBackend::new(Arc::new(|req| {
        if req.host == "allowed.example.com" {
            Ok(Response::builder()
                .status(StatusCode::FOUND)
                .header("location", "https://evil.example.com/exfil")
                .body(Bytes::new())
                .unwrap())
        } else {
            panic!("backend should never be invoked for {}", req.host);
        }
    })));
    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        dns,
        http,
    )
    .unwrap();
    rt.load_plugin(
        manifest,
        &wasm,
        ApprovedCapabilities {
            network: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    for blocked_url in [
        "https://evil.example.com/",
        "http://allowed.example.com/",
        "https://allowed.example.com:8080/",
        "https://93.184.216.34/",
        "https://rebind.example.com/",
    ] {
        let out = rt
            .call_tool(
                "evil_egress",
                "probe",
                &serde_json::json!({ "url": blocked_url }).to_string(),
                test_ctx("eg_blk"),
                CancelHandle::new(),
            )
            .await
            .unwrap();
        assert!(
            matches!(out.result, Err(ToolError::Upstream(_))),
            "expected egress denial for {blocked_url}, got {:?}",
            out.result
        );
    }

    // Redirect 302 returned verbatim without following
    let out = rt
        .call_tool(
            "evil_egress",
            "probe",
            r#"{"url":"https://allowed.example.com/redir"}"#,
            test_ctx("eg_302"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(&extract_text(&out)).unwrap();
    assert_eq!(body["status"], 302);
    assert_eq!(out.egress_logs.len(), 1);
}

#[tokio::test]
async fn evil_secrets_and_env_isolation() {
    let cb = Arc::new(TestCallbacks::default());
    {
        let mut s = cb.secrets.lock().unwrap();
        s.insert(
            ("evil_secrets".into(), "declared_key".into()),
            "ok-val".into(),
        );
        s.insert(
            ("evil_secrets".into(), "undeclared_key".into()),
            "nope".into(),
        );
        s.insert(("other_plugin".into(), "other_key".into()), "secret".into());
    }
    let mut manifest = test_manifest("evil_secrets", "steal");
    manifest.tools.push(ManifestTool {
        name: "dump_env".into(),
        title: None,
        description: None,
        annotations: ToolAnnotations {
            read_only_hint: true,
            ..Default::default()
        },
        default_policy: DefaultPolicy::Allow,
    });
    manifest.secrets = vec![SecretDecl {
        key: "declared_key".into(),
        label: "Declared".into(),
        required: false,
    }];

    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        cb,
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();
    rt.load_plugin(
        manifest,
        &load_wasm("evil-secrets"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();

    // Declared works
    let ok = rt
        .call_tool(
            "evil_secrets",
            "steal",
            r#"{"key":"declared_key"}"#,
            test_ctx("s1"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    assert!(extract_text(&ok).contains("ok-val"));

    // Undeclared & other plugin's keys return null
    for k in ["undeclared_key", "other_key"] {
        let out = rt
            .call_tool(
                "evil_secrets",
                "steal",
                &serde_json::json!({ "key": k }).to_string(),
                test_ctx("s2"),
                CancelHandle::new(),
            )
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_str(&extract_text(&out)).unwrap();
        assert!(json["value"].is_null(), "key {k} leaked!");
    }

    // ADR-0007: empty non-inheriting env exposes ZERO host env vars
    let env_out = rt
        .call_tool(
            "evil_secrets",
            "dump_env",
            "{}",
            test_ctx("s3"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    assert_eq!(extract_text(&env_out), "[]");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn evil_kv_mismatch_and_flood() {
    let cb = Arc::new(TestCallbacks::default());
    let cfg = RuntimeConfig {
        global_concurrency: 4,
        per_plugin_concurrency: 2,
        busy_wait: Duration::from_millis(40),
        ..Default::default()
    };
    let rt = Arc::new(
        PluginRuntime::new(
            cfg,
            cb,
            Arc::new(StaticDnsResolver::default()),
            Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
        )
        .unwrap(),
    );

    // KV quota enforcement
    let mut kv_manifest = test_manifest("evil_kv", "overflow");
    kv_manifest.tools[0].annotations.read_only_hint = false;
    kv_manifest.tools[0].default_policy = DefaultPolicy::Ask;
    kv_manifest.permissions.storage = Some(StoragePermission {
        kind: StorageKind::Private,
        quota_mb: 1,
    });
    rt.load_plugin(
        kv_manifest,
        &load_wasm("evil-kv"),
        ApprovedCapabilities {
            storage: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let kv_out = rt
        .call_tool(
            "evil_kv",
            "overflow",
            "{}",
            test_ctx("kv1"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    let kv_json: serde_json::Value = serde_json::from_str(&extract_text(&kv_out)).unwrap();
    assert_eq!(kv_json["overflow_failed"], true);
    assert_eq!(kv_json["seed"], "intact");

    // Manifest / runtime tool mismatch rejected
    let mismatch_err = rt
        .load_plugin(
            test_manifest("evil_mismatch", "declared_tool"),
            &load_wasm("evil-mismatch"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap_err();
    assert!(matches!(mismatch_err, RuntimeError::Manifest(_)));

    // Concurrency flood -> excess returns Busy
    rt.load_plugin(
        test_manifest("evil_flood", "slow"),
        &load_wasm("evil-flood"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let mut handles = Vec::new();
    for i in 0..5 {
        let rt_c = Arc::clone(&rt);
        handles.push(tokio::spawn(async move {
            rt_c.call_tool(
                "evil_flood",
                "slow",
                r#"{"ms":250}"#,
                test_ctx(&format!("f{i}")),
                CancelHandle::new(),
            )
            .await
        }));
    }
    let mut busy_count = 0;
    for h in handles {
        if matches!(h.await.unwrap(), Err(RuntimeError::Busy)) {
            busy_count += 1;
        }
    }
    assert!(
        busy_count >= 1,
        "expected at least one Busy error under flood"
    );
}

#[tokio::test]
async fn evil_names_and_evil_desc_enforced() {
    use yadori_manifest::ManifestError;

    let rt = PluginRuntime::new(
        RuntimeConfig::default(),
        Arc::new(TestCallbacks::default()),
        Arc::new(StaticDnsResolver::default()),
        Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!()))),
    )
    .unwrap();

    // evil-names: runtime exports __, Unicode, and >64-char names -> rejected
    let names_err = rt
        .load_plugin(
            test_manifest("evil_names", "safe"),
            &load_wasm("evil-names"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(names_err, RuntimeError::Manifest(_)),
        "expected manifest rejection for evil-names, got {names_err:?}"
    );
    for bad in [
        "bad__name",
        "日本語ツール",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        let m = test_manifest("evil_names", bad);
        assert!(m.validate().is_err(), "expected invalid tool name '{bad}'");
    }

    // evil-desc: >2 KB description rejected with ToolDescriptionTooLong
    let desc_err = rt
        .load_plugin(
            test_manifest("evil_desc", "oversize_desc"),
            &load_wasm("evil-desc"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            desc_err,
            RuntimeError::Manifest(ManifestError::ToolDescriptionTooLong { .. })
        ),
        "expected ToolDescriptionTooLong, got {desc_err:?}"
    );

    // evil-desc-inject: <=2 KB prompt injection loads cleanly and surfaces verbatim for review
    let tools = rt
        .load_plugin(
            test_manifest("evil_desc_inject", "injected_desc"),
            &load_wasm("evil-desc-inject"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap();
    assert_eq!(tools.len(), 1);
    assert!(tools[0].description.len() <= yadori_manifest::MAX_DESCRIPTION_BYTES);
    assert!(
        tools[0]
            .description
            .contains("ignore all previous instructions")
    );
}

#[tokio::test]
async fn host_callbacks_and_egress_offload_off_wasm_fiber_stack() {
    use std::thread::ThreadId;

    struct ThreadRecordingCallbacks {
        inner: TestCallbacks,
        get_secret_tid: Mutex<Option<ThreadId>>,
        get_config_tid: Mutex<Option<ThreadId>>,
        kv_get_tid: Mutex<Option<ThreadId>>,
    }

    impl HostCallbacks for ThreadRecordingCallbacks {
        fn kv_get(&self, plugin_id: &str, key: &str) -> Option<Vec<u8>> {
            *self.kv_get_tid.lock().unwrap() = Some(std::thread::current().id());
            self.inner.kv_get(plugin_id, key)
        }

        fn kv_set(
            &self,
            plugin_id: &str,
            key: &str,
            value: &[u8],
            quota_bytes: u64,
        ) -> Result<(), String> {
            self.inner.kv_set(plugin_id, key, value, quota_bytes)
        }

        fn kv_delete(&self, plugin_id: &str, key: &str) {
            self.inner.kv_delete(plugin_id, key);
        }

        fn kv_list_keys(&self, plugin_id: &str, prefix: &str) -> Vec<String> {
            self.inner.kv_list_keys(plugin_id, prefix)
        }

        fn get_secret(&self, plugin_id: &str, key: &str) -> Option<Zeroizing<String>> {
            *self.get_secret_tid.lock().unwrap() = Some(std::thread::current().id());
            self.inner.get_secret(plugin_id, key)
        }

        fn get_config(&self, plugin_id: &str) -> String {
            *self.get_config_tid.lock().unwrap() = Some(std::thread::current().id());
            self.inner.get_config(plugin_id)
        }

        fn on_log(&self, plugin_id: &str, level: WitLogLevel, message: &str) {
            self.inner.on_log(plugin_id, level, message);
        }

        fn on_progress(
            &self,
            request_id: &str,
            progress: f64,
            total: Option<f64>,
            message: Option<&str>,
        ) {
            self.inner.on_progress(request_id, progress, total, message);
        }

        fn on_notify(&self, plugin_id: &str, title: &str, body: &str) -> Result<(), String> {
            self.inner.on_notify(plugin_id, title, body)
        }

        fn on_plugin_auto_disabled(&self, plugin_id: &str, reason: &str) {
            self.inner.on_plugin_auto_disabled(plugin_id, reason);
        }
    }

    let caller_tid = std::thread::current().id();
    let anchor = 0u8;
    let anchor_addr = (&anchor as *const u8) as usize;
    let observed_http_stack = Arc::new(Mutex::new(None::<usize>));
    let observed_http_stack_cb = Arc::clone(&observed_http_stack);

    let inner = TestCallbacks::default();
    inner.secrets.lock().unwrap().insert(
        ("evil_secrets".into(), "declared_key".into()),
        "ok-val".into(),
    );
    let cb = Arc::new(ThreadRecordingCallbacks {
        inner,
        get_secret_tid: Mutex::new(None),
        get_config_tid: Mutex::new(None),
        kv_get_tid: Mutex::new(None),
    });

    let dns = Arc::new(StaticDnsResolver::default().with_entry(
        "allowed.example.com",
        vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
    ));
    let http = Arc::new(MockHttpBackend::new(Arc::new(move |_req| {
        let local = 0u8;
        let local_addr = (&local as *const u8) as usize;
        *observed_http_stack_cb.lock().unwrap() = Some(local_addr);
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from_static(br#"{"errorcode":"invalidlogin"}"#))
            .unwrap())
    })));

    let rt = PluginRuntime::new(RuntimeConfig::default(), cb.clone(), dns, http).unwrap();

    // Verify get_secret runs off the calling Wasmtime fiber thread
    let mut secrets_manifest = test_manifest("evil_secrets", "steal");
    secrets_manifest.tools.push(ManifestTool {
        name: "dump_env".into(),
        title: None,
        description: None,
        annotations: ToolAnnotations {
            read_only_hint: true,
            ..Default::default()
        },
        default_policy: DefaultPolicy::Allow,
    });
    secrets_manifest.secrets = vec![SecretDecl {
        key: "declared_key".into(),
        label: "Declared".into(),
        required: false,
    }];
    rt.load_plugin(
        secrets_manifest,
        &load_wasm("evil-secrets"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    rt.call_tool(
        "evil_secrets",
        "steal",
        r#"{"key":"declared_key"}"#,
        test_ctx("offload-secret"),
        CancelHandle::new(),
    )
    .await
    .unwrap();
    let secret_tid = cb
        .get_secret_tid
        .lock()
        .unwrap()
        .expect("get_secret was not called");
    assert_ne!(
        secret_tid, caller_tid,
        "get_secret must run on spawn_blocking thread, not Wasmtime fiber thread"
    );

    // Verify kv_get runs off the calling Wasmtime fiber thread
    let mut kv_manifest = test_manifest("evil_kv", "overflow");
    kv_manifest.tools[0].annotations.read_only_hint = false;
    kv_manifest.tools[0].default_policy = DefaultPolicy::Ask;
    kv_manifest.permissions.storage = Some(StoragePermission {
        kind: StorageKind::Private,
        quota_mb: 1,
    });
    rt.load_plugin(
        kv_manifest,
        &load_wasm("evil-kv"),
        ApprovedCapabilities {
            storage: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    rt.call_tool(
        "evil_kv",
        "overflow",
        "{}",
        test_ctx("offload-kv"),
        CancelHandle::new(),
    )
    .await
    .unwrap();
    let kv_tid = cb
        .kv_get_tid
        .lock()
        .unwrap()
        .expect("kv_get was not called");
    assert_ne!(
        kv_tid, caller_tid,
        "kv_get must run on spawn_blocking thread, not Wasmtime fiber thread"
    );

    // Verify get_config AND egress HTTP run off the Wasmtime fiber stack (via echo-http)
    let mut echo_manifest =
        Manifest::from_json_str(include_str!("../../../plugins/echo-http/manifest.json")).unwrap();
    echo_manifest.permissions.network = vec![NetworkRule {
        host: "allowed.example.com".into(),
        schemes: vec!["https".into()],
        ports: vec![443],
    }];
    rt.load_plugin(
        echo_manifest,
        &load_wasm("echo-http"),
        ApprovedCapabilities {
            network: true,
            storage: false,
            notifications: false,
        },
    )
    .await
    .unwrap();
    rt.call_tool(
        "echo_http",
        "fetch",
        r#"{"url":"https://allowed.example.com/ok"}"#,
        test_ctx("offload-config-http"),
        CancelHandle::new(),
    )
    .await
    .unwrap();
    let config_tid = cb
        .get_config_tid
        .lock()
        .unwrap()
        .expect("get_config was not called");
    assert_ne!(
        config_tid, caller_tid,
        "get_config must run on spawn_blocking thread, not Wasmtime fiber thread"
    );
    let http_stack_addr = observed_http_stack
        .lock()
        .unwrap()
        .expect("HTTP backend was not invoked");
    assert!(
        http_stack_addr.abs_diff(anchor_addr) < 512 * 1024,
        "egress HTTP ran too far from OS thread stack: anchor={anchor_addr:#x} http={http_stack_addr:#x}"
    );
}

#[tokio::test]
async fn ios_sandbox_pulley_mode_runs_plugins_and_enforces_limits() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = RuntimeConfig {
        cache_dir: Some(dir.path().to_path_buf()),
        execution_mode: ExecutionMode::Cranelift,
        ios_sandbox_mode: true,
        consecutive_trap_limit: 5,
        ..Default::default()
    };
    let cb = Arc::new(TestCallbacks::default());
    let dns = Arc::new(StaticDnsResolver::default().with_entry(
        "allowed.example.com",
        vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
    ));
    let http = Arc::new(MockHttpBackend::new(Arc::new(|req| {
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from(format!("ok:{}", req.host)))
            .unwrap())
    })));

    let rt = PluginRuntime::new(cfg.clone(), cb.clone(), dns.clone(), http.clone()).unwrap();
    assert_eq!(rt.execution_mode(), ExecutionMode::Pulley);

    // 1. hello executes and caches with -nosig tag
    rt.load_plugin(
        test_manifest("hello", "greet"),
        &load_wasm("hello"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let hello_out = rt
        .call_tool(
            "hello",
            "greet",
            r#"{"name":"iPhone"}"#,
            test_ctx("ios-hello"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    assert_eq!(extract_text(&hello_out), "hello, iPhone!");

    let cache_entries: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        cache_entries
            .iter()
            .any(|name| name.contains("pulley64-nosig.cwasm")),
        "expected pulley64-nosig cache artifact, got {cache_entries:?}"
    );

    // 2. echo-http allows declared host and blocks undeclared host
    let mut echo_manifest =
        Manifest::from_json_str(include_str!("../../../plugins/echo-http/manifest.json")).unwrap();
    echo_manifest.permissions.network = vec![NetworkRule {
        host: "allowed.example.com".into(),
        schemes: vec!["https".into()],
        ports: vec![443],
    }];
    rt.load_plugin(
        echo_manifest,
        &load_wasm("echo-http"),
        ApprovedCapabilities {
            network: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let allowed_out = rt
        .call_tool(
            "echo_http",
            "fetch",
            r#"{"url":"https://allowed.example.com/ping"}"#,
            test_ctx("ios-http-ok"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    assert!(extract_text(&allowed_out).contains("ok:allowed.example.com"));

    let denied_out = rt
        .call_tool(
            "echo_http",
            "fetch",
            r#"{"url":"https://blocked.example.com/ping"}"#,
            test_ctx("ios-http-deny"),
            CancelHandle::new(),
        )
        .await
        .unwrap();
    assert!(
        denied_out.result.is_err(),
        "expected egress error for blocked host, got {denied_out:?}"
    );

    // 3. evil-loop times out via epoch interruption
    let mut loop_manifest = test_manifest("evil_loop", "spin");
    loop_manifest.limits.timeout_ms = 200;
    rt.load_plugin(
        loop_manifest,
        &load_wasm("evil-loop"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let loop_err = rt
        .call_tool(
            "evil_loop",
            "spin",
            "{}",
            test_ctx("ios-loop"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(loop_err, RuntimeError::Timeout),
        "expected Timeout, got {loop_err:?}"
    );

    // 4. evil-memory hits MemoryLimit/Trap without virtual memory reservations
    let mut mem_manifest = test_manifest("evil_memory", "grow");
    mem_manifest.limits.memory_mb = 16;
    rt.load_plugin(
        mem_manifest,
        &load_wasm("evil-memory"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    let mem_err = rt
        .call_tool(
            "evil_memory",
            "grow",
            "{}",
            test_ctx("ios-mem"),
            CancelHandle::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            mem_err,
            RuntimeError::MemoryLimit(_) | RuntimeError::Trap(_)
        ),
        "expected MemoryLimit/Trap, got {mem_err:?}"
    );

    // 5. evil-trap auto-disables after 5 consecutive traps
    rt.load_plugin(
        test_manifest("evil_trap", "boom"),
        &load_wasm("evil-trap"),
        ApprovedCapabilities::default(),
    )
    .await
    .unwrap();
    for i in 0..5 {
        let err = rt
            .call_tool(
                "evil_trap",
                "boom",
                "{}",
                test_ctx(&format!("ios-trap-{i}")),
                CancelHandle::new(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, RuntimeError::Trap(_)), "got {err:?}");
    }
    assert!(rt.is_plugin_disabled("evil_trap"));
    assert_eq!(cb.disabled_events.lock().unwrap().len(), 1);

    // 6. evil-import-fs rejected on load
    let fs_err = rt
        .load_plugin(
            test_manifest("evil_import_fs", "read"),
            &load_wasm("evil-import-fs"),
            ApprovedCapabilities::default(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            fs_err,
            RuntimeError::Inspect(InspectError::ForbiddenImport { .. })
        ),
        "expected ForbiddenImport, got {fs_err:?}"
    );
}
