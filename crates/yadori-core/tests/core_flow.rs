use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use http::{Response, StatusCode};
use serde_json::json;
use yadori_core::{
    ApprovalDecision, ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, PermissionDecisions,
    Platform, PolicyScope, UserNotification, YadoriCore,
};
use yadori_mcp::{McpDispatcher, SessionInfo};
use yadori_package::{MANIFEST_FILE, SigningKeyPair, VerificationMode, pack_package};
use yadori_policy::PolicyRule;
use yadori_runtime::{MockHttpBackend, StaticDnsResolver};
use zeroize::Zeroizing;

static WASM_DIR: OnceLock<PathBuf> = OnceLock::new();

fn load_plugin_wasm(crate_name: &str) -> Vec<u8> {
    let dir = WASM_DIR.get_or_init(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let target_dir = root.join("target").join("wasm-plugins");
        let status = Command::new("cargo")
            .current_dir(&root)
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--target-dir",
            ])
            .arg(&target_dir)
            .args(["-p", "hello", "-p", "echo-http"])
            .status()
            .unwrap();
        assert!(status.success());
        target_dir.join("wasm32-wasip2").join("release")
    });
    std::fs::read(dir.join(format!("{}.wasm", crate_name.replace('-', "_")))).unwrap()
}

struct FakePlatform {
    core: Mutex<Option<Arc<YadoriCore>>>,
    next_decision: Mutex<ApprovalDecision>,
    approvals: Mutex<Vec<ApprovalRequest>>,
    events: Mutex<Vec<CoreEvent>>,
    xor_key: u8,
}

impl FakePlatform {
    fn new(decision: ApprovalDecision) -> Self {
        Self {
            core: Mutex::new(None),
            next_decision: Mutex::new(decision),
            approvals: Mutex::new(Vec::new()),
            events: Mutex::new(Vec::new()),
            xor_key: 0x3C,
        }
    }
}

impl Platform for FakePlatform {
    fn device_public_key(&self) -> Vec<u8> {
        vec![0u8; 33]
    }

    fn sign(&self, _data: &[u8]) -> Result<Vec<u8>, String> {
        Ok(vec![0u8; 64])
    }

    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Ok(plaintext.iter().map(|b| b ^ self.xor_key).collect())
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Ok(Zeroizing::new(
            sealed.iter().map(|b| b ^ self.xor_key).collect(),
        ))
    }

    fn notify(&self, _n: UserNotification) -> Result<(), String> {
        Ok(())
    }

    fn request_approval(&self, req: ApprovalRequest) {
        let id = req.id.clone();
        self.approvals.lock().unwrap().push(req);
        let decision = *self.next_decision.lock().unwrap();
        if let Some(core) = self.core.lock().unwrap().clone() {
            core.resolve_approval(&id, decision);
        }
    }

    fn request_consent(&self, _req: ConsentRequest) {}

    fn on_event(&self, ev: CoreEvent) {
        self.events.lock().unwrap().push(ev);
    }
}

fn pack_signed(manifest_json: &str, wasm: Vec<u8>) -> Vec<u8> {
    let kp = SigningKeyPair::generate();
    let files = BTreeMap::from([
        (MANIFEST_FILE.into(), manifest_json.as_bytes().to_vec()),
        ("plugin.wasm".into(), wasm),
    ]);
    pack_package(&files, Some(&kp)).unwrap()
}

#[tokio::test]
async fn end_to_end_core_install_policy_ask_deny_and_audit() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Arc::new(FakePlatform::new(ApprovalDecision::AllowOnce));
    let dns = Arc::new(StaticDnsResolver::default().with_entry(
        "api.example.com",
        vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
    ));
    let http = Arc::new(MockHttpBackend::new(Arc::new(|req| {
        assert_eq!(req.host, "api.example.com");
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from_static(b"mock-ok"))
            .unwrap())
    })));
    let cfg = CoreConfig {
        data_dir: dir.path().to_path_buf(),
        verification_mode: VerificationMode::RequireSignature,
        ask_timeout: Duration::from_secs(2),
        ..Default::default()
    };
    let core = YadoriCore::new_with_backends(cfg, platform.clone(), dns, http).unwrap();
    *platform.core.lock().unwrap() = Some(Arc::clone(&core));
    core.start().await.unwrap();

    // Pack & install signed hello and echo-http via inspect -> install flow
    let hello_manifest = include_str!("../../../plugins/hello/manifest.json");
    let echo_manifest = include_str!("../../../plugins/echo-http/manifest.json");
    let hello_pkg = pack_signed(hello_manifest, load_plugin_wasm("hello"));
    let echo_pkg = pack_signed(echo_manifest, load_plugin_wasm("echo-http"));

    let p_hello = core.inspect_package(&hello_pkg).unwrap();
    assert_eq!(p_hello.plugin_id, "hello");
    core.install_package(&p_hello.preview_id, PermissionDecisions::default())
        .await
        .unwrap();

    let p_echo = core.inspect_package(&echo_pkg).unwrap();
    core.install_package(
        &p_echo.preview_id,
        PermissionDecisions {
            network: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    core.set_profile_plugins("default", &["hello".into(), "echo_http".into()])
        .unwrap();
    let grant = core
        .create_grant(
            "c1",
            Some("Test Client".into()),
            "default",
            vec!["tools:read".into(), "tools:write".into()],
            3600,
        )
        .unwrap();

    let session = SessionInfo {
        client_id: "c1".into(),
        grant_id: grant.id.clone(),
        profile: "default".into(),
        locale: "en".into(),
    };
    let disp = McpDispatcher::new(Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>);

    // tools/list returns both tools
    let list = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            &session,
            None,
        )
        .await
        .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["echo_http__fetch", "hello__greet"]);

    // Call hello__greet
    let res = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"hello__greet","arguments":{"name":"Core"}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(res["result"]["content"][0]["text"], "hello, Core!");

    // Call echo_http__fetch
    let res = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo_http__fetch","arguments":{"url":"https://api.example.com/x"}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert!(
        res["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("mock-ok")
    );

    // Ask policy: Approve once succeeds
    core.set_tool_policy(PolicyScope::Global, "hello", "greet", PolicyRule::Ask)
        .unwrap();
    let res = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"hello__greet","arguments":{"name":"AskOK"}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(res["result"]["content"][0]["text"], "hello, AskOK!");
    assert_eq!(platform.approvals.lock().unwrap().len(), 1);

    // Ask policy: Deny returns approval_rejected
    *platform.next_decision.lock().unwrap() = ApprovalDecision::Deny;
    let res = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"hello__greet","arguments":{"name":"AskNo"}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(res["result"]["isError"], true);
    assert_eq!(
        res["result"]["structuredContent"]["error"]["code"],
        "approval_rejected"
    );

    // Deny policy hides tool from catalog and blocks calls
    core.set_tool_policy(PolicyScope::Global, "hello", "greet", PolicyRule::Deny)
        .unwrap();
    let list_after = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/list"}),
            &session,
            None,
        )
        .await
        .unwrap();
    let names_after: Vec<&str> = list_after["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names_after, vec!["echo_http__fetch"]);

    let denied = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"hello__greet","arguments":{}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "policy_denied"
    );

    // Audit log recorded all 5 tool calls with args_preview=None
    let audit = core.query_audit(&Default::default()).unwrap();
    assert_eq!(audit.len(), 5);
    assert!(audit.iter().all(|e| e.args_preview.is_none()));
}

#[tokio::test]
async fn catalog_enforces_global_deny_precedence_and_n01_latency() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Arc::new(FakePlatform::new(ApprovalDecision::Deny));
    let dns = Arc::new(StaticDnsResolver::default());
    let http = Arc::new(MockHttpBackend::new(Arc::new(|_| unreachable!())));
    let cfg = CoreConfig {
        data_dir: dir.path().to_path_buf(),
        verification_mode: VerificationMode::RequireSignature,
        ..Default::default()
    };
    let core = YadoriCore::new_with_backends(cfg, platform.clone(), dns, http).unwrap();
    *platform.core.lock().unwrap() = Some(Arc::clone(&core));
    core.start().await.unwrap();

    let hello_manifest = include_str!("../../../plugins/hello/manifest.json");
    let hello_pkg = pack_signed(hello_manifest, load_plugin_wasm("hello"));
    core.install_package_direct(&hello_pkg, PermissionDecisions::default())
        .await
        .unwrap();
    core.set_profile_plugins("default", &["hello".into()])
        .unwrap();

    let grant = core
        .create_grant(
            "c1",
            Some("Client".into()),
            "default",
            vec!["tools:read".into(), "tools:write".into()],
            3600,
        )
        .unwrap();
    let session = SessionInfo {
        client_id: "c1".into(),
        grant_id: grant.id.clone(),
        profile: "default".into(),
        locale: "en".into(),
    };
    let disp = McpDispatcher::new(Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>);

    // Global Deny + Profile Allow -> deny must win in both catalog and call_tool
    core.set_tool_policy(PolicyScope::Global, "hello", "greet", PolicyRule::Deny)
        .unwrap();
    core.set_tool_policy(
        PolicyScope::Profile("default".into()),
        "hello",
        "greet",
        PolicyRule::Allow,
    )
    .unwrap();
    let t0 = std::time::Instant::now();
    let catalog = core.build_profile_catalog("default").unwrap();
    let elapsed = t0.elapsed();
    assert!(
        catalog.tools.is_empty(),
        "globally denied tool must not appear in profile catalog even with profile allow"
    );
    assert!(
        elapsed < Duration::from_millis(50),
        "N-01 catalog generation exceeded 50ms: {elapsed:?}"
    );

    let denied = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"hello__greet","arguments":{}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "policy_denied"
    );

    // Expired Global AllowUntil(fallback=Deny) + Profile Allow -> must also be excluded from catalog
    core.set_tool_policy(
        PolicyScope::Global,
        "hello",
        "greet",
        PolicyRule::AllowUntil {
            expires_at: yadori_core::now_unix_secs() - 10,
            fallback: yadori_policy::FallbackPolicy::Deny,
        },
    )
    .unwrap();
    let catalog_expired = core.build_profile_catalog("default").unwrap();
    assert!(
        catalog_expired.tools.is_empty(),
        "expired global allow-until(fallback=deny) must exclude tool even with profile allow"
    );
}
