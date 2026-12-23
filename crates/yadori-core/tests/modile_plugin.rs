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
    Platform, PolicyScope, UserNotification, YadoriCore, now_unix_secs,
};
use yadori_manifest::Manifest;
use yadori_mcp::{McpDispatcher, SessionInfo};
use yadori_package::{MANIFEST_FILE, SigningKeyPair, VerificationMode, pack_package};
use yadori_policy::{FallbackPolicy, PolicyRule};
use yadori_runtime::{MockHttpBackend, StaticDnsResolver};
use zeroize::Zeroizing;

static MODILE_WASM: OnceLock<Vec<u8>> = OnceLock::new();

const SENTINEL_TOKEN: &str = "MOODLE_SECRET_SENTINEL_ZYX987";

fn load_modile_wasm() -> Vec<u8> {
    MODILE_WASM
        .get_or_init(|| {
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
                .args(["-p", "modile"])
                .status()
                .unwrap();
            assert!(status.success(), "failed to build modile wasm component");
            std::fs::read(
                target_dir
                    .join("wasm32-wasip2")
                    .join("release")
                    .join("modile.wasm"),
            )
            .unwrap()
        })
        .clone()
}

struct ModileTestPlatform {
    core: Mutex<Option<Arc<YadoriCore>>>,
    next_decision: Mutex<Option<ApprovalDecision>>,
    approvals: Mutex<Vec<ApprovalRequest>>,
    xor_key: u8,
}

impl ModileTestPlatform {
    fn new(next_decision: Option<ApprovalDecision>) -> Self {
        Self {
            core: Mutex::new(None),
            next_decision: Mutex::new(next_decision),
            approvals: Mutex::new(Vec::new()),
            xor_key: 0x5A,
        }
    }
}

impl Platform for ModileTestPlatform {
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
        if let Some(decision) = *self.next_decision.lock().unwrap()
            && let Some(core) = self.core.lock().unwrap().clone()
        {
            core.resolve_approval(&id, decision);
        }
    }

    fn request_consent(&self, _req: ConsentRequest) {}
    fn on_event(&self, _ev: CoreEvent) {}
}

fn pack_signed_modile() -> Vec<u8> {
    let manifest_json = include_str!("../../../plugins/modile/manifest.json");
    let kp = SigningKeyPair::generate();
    let files = BTreeMap::from([
        (MANIFEST_FILE.into(), manifest_json.as_bytes().to_vec()),
        ("plugin.wasm".into(), load_modile_wasm()),
    ]);
    pack_package(&files, Some(&kp)).unwrap()
}

fn fixture_response(wsfn: &str) -> serde_json::Value {
    match wsfn {
        "core_webservice_get_site_info" => {
            json!({ "userid": 42, "username": "student", "sitename": "Example Moodle" })
        }
        "core_enrol_get_users_courses" => {
            json!([{ "id": 101, "shortname": "CS101", "fullname": "Intro CS" }])
        }
        "core_course_get_enrolled_courses_by_timeline" => {
            json!({ "courses": [{ "id": 101, "shortname": "CS101" }], "nextoffset": 0 })
        }
        "core_course_get_contents" => json!([{
            "id": 1,
            "name": "Week 1",
            "modules": [
                { "id": 10, "name": "Lecture Slides", "modname": "resource", "url": "https://moodle.example.edu/mod/resource/view.php?id=10", "contents": [] },
                { "id": 11, "name": "Homework 1", "modname": "assign" }
            ]
        }]),
        "mod_assign_get_assignments" => {
            json!({ "courses": [{ "id": 101, "assignments": [{ "id": 201, "name": "HW1" }] }] })
        }
        "mod_assign_get_submission_status" => {
            json!({ "lastattempt": { "submission": { "status": "draft" } } })
        }
        "core_grades_get_grades" => json!({ "items": [{ "name": "HW1", "grade": 95 }] }),
        "mod_quiz_get_quizzes_by_courses" => {
            json!({ "quizzes": [{ "id": 301, "name": "Quiz 1" }] })
        }
        "mod_quiz_get_quiz_access_information" => {
            json!({ "canattempt": true, "preventaccessreasons": [] })
        }
        "mod_quiz_get_user_attempts" => json!({ "attempts": [{ "id": 401, "state": "finished" }] }),
        "mod_quiz_get_attempt_review" => json!({ "grade": "10.00", "questions": [] }),
        "mod_feedback_get_feedbacks_by_courses" => {
            json!({ "feedbacks": [{ "id": 601, "name": "Course Survey" }] })
        }
        "mod_choice_get_choices_by_courses" => {
            json!({ "choices": [{ "id": 501, "name": "Office Hour Poll" }] })
        }
        "mod_choice_get_choice_options" => json!({ "options": [{ "id": 1, "text": "Monday" }] }),
        "mod_assign_submit_for_grading" => json!({ "warnings": [] }),
        "mod_quiz_process_attempt" => json!({ "state": "finished", "warnings": [] }),
        "mod_choice_submit_choice_response" => {
            json!({ "answers": [{ "optionid": 1 }], "warnings": [] })
        }
        other => json!({ "wsfunction": other, "ok": true }),
    }
}

fn parse_form_field(body: &[u8], key: &str) -> Option<String> {
    let s = std::str::from_utf8(body).ok()?;
    for pair in s.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            return Some(v.to_string());
        }
    }
    None
}

#[tokio::test]
async fn modile_15_read_tools_egress_guard_policies_and_secret_redaction() {
    // 0. Manifest validates with zero warnings
    let manifest_json = include_str!("../../../plugins/modile/manifest.json");
    let (_, warnings) = Manifest::parse_and_validate(manifest_json).unwrap();
    assert!(warnings.is_empty(), "expected 0 warnings, got {warnings:?}");

    let dir = tempfile::tempdir().unwrap();
    let platform = Arc::new(ModileTestPlatform::new(None));
    let http_calls = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let http_calls_ref = Arc::clone(&http_calls);
    let dns = Arc::new(
        StaticDnsResolver::default()
            .with_entry(
                "moodle.example.edu",
                vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
            )
            .with_entry(
                "evil.example",
                vec!["93.184.216.35".parse::<IpAddr>().unwrap()],
            ),
    );
    let http = Arc::new(MockHttpBackend::new(Arc::new(move |req| {
        assert_eq!(req.host, "moodle.example.edu");
        assert_eq!(req.port, 443);
        assert_eq!(
            req.uri,
            "https://moodle.example.edu/webservice/rest/server.php"
        );
        let wsfn = parse_form_field(&req.body, "wsfunction").unwrap_or_default();
        assert_eq!(
            parse_form_field(&req.body, "wstoken").as_deref(),
            Some(SENTINEL_TOKEN)
        );
        http_calls_ref
            .lock()
            .unwrap()
            .push((req.host.clone(), wsfn.clone()));
        let body = serde_json::to_vec(&fixture_response(&wsfn)).unwrap();
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from(body))
            .unwrap())
    })));

    let cfg = CoreConfig {
        data_dir: dir.path().to_path_buf(),
        verification_mode: VerificationMode::RequireSignature,
        ask_timeout: Duration::from_millis(300),
        rate_limit_per_min: 100,
        ..Default::default()
    };
    let core = YadoriCore::new_with_backends(cfg, platform.clone(), dns, http).unwrap();
    *platform.core.lock().unwrap() = Some(Arc::clone(&core));
    core.start().await.unwrap();

    let pkg = pack_signed_modile();
    let preview = core.inspect_package(&pkg).unwrap();
    assert_eq!(preview.plugin_id, "modile");
    assert_eq!(preview.required_network_hosts, vec!["moodle.example.edu"]);
    assert!(!preview.requests_notifications);
    assert!(preview.warnings.is_empty());

    core.install_package(
        &preview.preview_id,
        PermissionDecisions {
            network: true,
            storage: true,
            notifications: false,
        },
    )
    .await
    .unwrap();
    core.set_plugin_config("modile", r#"{"base_url":"https://moodle.example.edu"}"#)
        .unwrap();
    core.set_plugin_secret("modile", "moodle_token", SENTINEL_TOKEN)
        .unwrap();
    core.set_profile_plugins("default", &["modile".into()])
        .unwrap();

    let read_grant = core
        .create_grant(
            "client-read",
            Some("Read Only".into()),
            "default",
            vec!["tools:read".into()],
            3600,
        )
        .unwrap();
    let rw_grant = core
        .create_grant(
            "client-rw",
            Some("Read Write".into()),
            "default",
            vec!["tools:read".into(), "tools:write".into()],
            3600,
        )
        .unwrap();
    let read_session = SessionInfo {
        client_id: "client-read".into(),
        grant_id: read_grant.id,
        profile: "default".into(),
        locale: "en".into(),
    };
    let rw_session = SessionInfo {
        client_id: "client-rw".into(),
        grant_id: rw_grant.id,
        profile: "default".into(),
        locale: "en".into(),
    };
    let disp = McpDispatcher::new(Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>);

    // 1. tools/list exposes all 23 modile__* tools to rw client
    let list = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    let tool_names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(tool_names.len(), 23);
    assert!(tool_names.iter().all(|n| n.starts_with("modile__")));

    // 2. All 15 read tools succeed with tools:read grant
    let read_cases = vec![
        ("modile__get_site_info", json!({})),
        ("modile__list_courses", json!({"user_id": 42})),
        (
            "modile__get_timeline_courses",
            json!({"classification": "inprogress", "offset": 0}),
        ),
        ("modile__get_course_contents", json!({"course_id": 101})),
        ("modile__list_course_materials", json!({"course_id": 101})),
        ("modile__list_assignments", json!({"course_ids": [101]})),
        (
            "modile__get_assignment_status",
            json!({"assignment_id": 201}),
        ),
        (
            "modile__get_grades",
            json!({"course_id": 101, "user_ids": [42]}),
        ),
        ("modile__list_quizzes", json!({"course_ids": [101]})),
        ("modile__get_quiz_access_info", json!({"quiz_id": 301})),
        (
            "modile__list_quiz_attempts",
            json!({"quiz_id": 301, "user_id": 42}),
        ),
        (
            "modile__get_quiz_attempt_review",
            json!({"attempt_id": 401}),
        ),
        ("modile__list_feedbacks", json!({"course_ids": [101]})),
        ("modile__list_choices", json!({"course_ids": [101]})),
        ("modile__get_choice_options", json!({"choice_id": 501})),
    ];
    assert_eq!(read_cases.len(), 15);
    for (idx, (tool, args)) in read_cases.iter().enumerate() {
        let res = disp
            .handle_message(
                &json!({"jsonrpc":"2.0","id":100 + idx,"method":"tools/call","params":{"name":tool,"arguments":args}}),
                &read_session,
                None,
            )
            .await
            .unwrap();
        assert_ne!(
            res["result"]["isError"], true,
            "read tool {tool} failed: {res}"
        );
    }
    assert_eq!(http_calls.lock().unwrap().len(), 15);

    // 3. Write tools denied for tools:read-only grant
    let denied_scope = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":200,"method":"tools/call","params":{"name":"modile__submit_assignment","arguments":{"assignment_id":201}}}),
            &read_session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(denied_scope["result"]["isError"], true);
    assert_eq!(
        denied_scope["result"]["structuredContent"]["error"]["code"],
        "policy_denied"
    );
    assert_eq!(http_calls.lock().unwrap().len(), 15);

    // 4. Write tool triggers ask: timeout -> approval_timeout, 0 HTTP calls
    let timed_out = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":201,"method":"tools/call","params":{"name":"modile__submit_assignment","arguments":{"assignment_id":201}}}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        timed_out["result"]["structuredContent"]["error"]["code"],
        "approval_timeout"
    );
    assert_eq!(http_calls.lock().unwrap().len(), 15);

    // 5. Write tool ask: Deny -> approval_rejected, 0 HTTP calls
    *platform.next_decision.lock().unwrap() = Some(ApprovalDecision::Deny);
    let rejected = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":202,"method":"tools/call","params":{"name":"modile__finish_quiz_attempt","arguments":{"attempt_id":401}}}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        rejected["result"]["structuredContent"]["error"]["code"],
        "approval_rejected"
    );
    assert_eq!(http_calls.lock().unwrap().len(), 15);

    // 6. Write tool ask: AllowOnce -> succeeds once, next call asks again
    *platform.next_decision.lock().unwrap() = Some(ApprovalDecision::AllowOnce);
    let approvals_before = platform.approvals.lock().unwrap().len();
    let approved = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":203,"method":"tools/call","params":{"name":"modile__submit_assignment","arguments":{"assignment_id":201}}}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    assert_ne!(approved["result"]["isError"], true);
    assert_eq!(
        platform.approvals.lock().unwrap().len(),
        approvals_before + 1
    );
    assert_eq!(http_calls.lock().unwrap().len(), 16);

    // 7. allow-until bypasses ask while active, returns to ask after reset
    let rule = PolicyRule::allow_until(now_unix_secs(), 3600, FallbackPolicy::Ask).unwrap();
    core.set_tool_policy(PolicyScope::Global, "modile", "submit_choice", rule)
        .unwrap();
    *platform.next_decision.lock().unwrap() = None;
    let approvals_before = platform.approvals.lock().unwrap().len();
    let temp_allowed = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":204,"method":"tools/call","params":{"name":"modile__submit_choice","arguments":{"choice_id":501,"option_ids":[1]}}}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    assert_ne!(temp_allowed["result"]["isError"], true);
    assert_eq!(platform.approvals.lock().unwrap().len(), approvals_before);
    assert_eq!(http_calls.lock().unwrap().len(), 17);

    core.delete_tool_policy(PolicyScope::Global, "modile", "submit_choice")
        .unwrap();
    let back_to_ask = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":205,"method":"tools/call","params":{"name":"modile__submit_choice","arguments":{"choice_id":501,"option_ids":[1]}}}),
            &rw_session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        back_to_ask["result"]["structuredContent"]["error"]["code"],
        "approval_timeout"
    );

    // 8. Disallowed host blocked by Egress Guard with 0 backend calls
    let calls_before = http_calls.lock().unwrap().len();
    core.set_plugin_config("modile", r#"{"base_url":"https://evil.example"}"#)
        .unwrap();
    let egress_blocked = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":206,"method":"tools/call","params":{"name":"modile__get_site_info","arguments":{}}}),
            &read_session,
            None,
        )
        .await
        .unwrap();
    assert_eq!(egress_blocked["result"]["isError"], true);
    assert_eq!(
        egress_blocked["result"]["structuredContent"]["error"]["code"],
        "egress_denied"
    );
    assert_eq!(http_calls.lock().unwrap().len(), calls_before);

    // 9. Audit log contains only moodle.example.edu and NEVER contains SENTINEL_TOKEN or paths/queries
    let jsonl = core.export_audit_jsonl(&Default::default()).unwrap();
    assert!(!jsonl.contains(SENTINEL_TOKEN));
    assert!(!jsonl.contains("webservice/rest/server.php"));
    assert!(!jsonl.contains("wstoken"));
    let entries = core.query_audit(&Default::default()).unwrap();
    let allowed_egress = entries
        .iter()
        .filter_map(|e| e.egress_json.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(allowed_egress.len(), 17);
    assert!(
        allowed_egress
            .iter()
            .all(|e| e.contains("moodle.example.edu"))
    );
}

#[tokio::test]
async fn modile_recovers_expired_token_via_password_and_redacts_secrets() {
    const STALE_TOK: &str = "STALE_MOODLE_TOK_111";
    const FRESH_TOK: &str = "FRESH_MOODLE_TOK_222";
    const USERNAME: &str = "moodle_user_sentinel_333";
    const PASSWORD: &str = "moodle_pass_sentinel_444";

    let dir = tempfile::tempdir().unwrap();
    let platform = Arc::new(ModileTestPlatform::new(None));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_ref = Arc::clone(&seen);
    let dns = Arc::new(StaticDnsResolver::default().with_entry(
        "moodle.example.edu",
        vec!["93.184.216.34".parse::<IpAddr>().unwrap()],
    ));
    let http = Arc::new(MockHttpBackend::new(Arc::new(move |req| {
        seen_ref.lock().unwrap().push(req.uri.to_string());
        if req.uri == "https://moodle.example.edu/login/token.php" {
            let body = serde_json::to_vec(&json!({ "token": FRESH_TOK })).unwrap();
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .body(Bytes::from(body))
                .unwrap());
        }
        assert_eq!(
            req.uri,
            "https://moodle.example.edu/webservice/rest/server.php"
        );
        let tok = parse_form_field(&req.body, "wstoken").unwrap_or_default();
        let body = if tok == STALE_TOK {
            serde_json::to_vec(&json!({
                "exception": "webservice_access_exception",
                "errorcode": "invalidtoken",
                "message": "Invalid token"
            }))
            .unwrap()
        } else {
            assert_eq!(tok, FRESH_TOK);
            serde_json::to_vec(&json!({ "userid": 42, "sitename": "Example Moodle" })).unwrap()
        };
        Ok(Response::builder()
            .status(StatusCode::OK)
            .body(Bytes::from(body))
            .unwrap())
    })));

    let cfg = CoreConfig {
        data_dir: dir.path().to_path_buf(),
        verification_mode: VerificationMode::RequireSignature,
        rate_limit_per_min: 100,
        ..Default::default()
    };
    let core = YadoriCore::new_with_backends(cfg, platform.clone(), dns, http).unwrap();
    *platform.core.lock().unwrap() = Some(Arc::clone(&core));
    core.start().await.unwrap();

    let pkg = pack_signed_modile();
    let preview = core.inspect_package(&pkg).unwrap();
    core.install_package(
        &preview.preview_id,
        PermissionDecisions {
            network: true,
            storage: true,
            notifications: false,
        },
    )
    .await
    .unwrap();
    core.set_plugin_config("modile", r#"{"base_url":"https://moodle.example.edu"}"#)
        .unwrap();
    core.set_plugin_secret("modile", "moodle_token", STALE_TOK)
        .unwrap();
    core.set_plugin_secret("modile", "moodle_username", USERNAME)
        .unwrap();
    core.set_plugin_secret("modile", "moodle_password", PASSWORD)
        .unwrap();
    core.set_profile_plugins("default", &["modile".into()])
        .unwrap();

    let grant = core
        .create_grant(
            "client-recover",
            Some("Recover".into()),
            "default",
            vec!["tools:read".into()],
            3600,
        )
        .unwrap();
    let session = SessionInfo {
        client_id: "client-recover".into(),
        grant_id: grant.id,
        profile: "default".into(),
        locale: "en".into(),
    };
    let disp = McpDispatcher::new(Arc::clone(&core) as Arc<dyn yadori_mcp::McpBackend>);
    let res = disp
        .handle_message(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"modile__get_site_info","arguments":{}}}),
            &session,
            None,
        )
        .await
        .unwrap();
    assert_ne!(res["result"]["isError"], true, "recovery failed: {res}");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            "https://moodle.example.edu/webservice/rest/server.php",
            "https://moodle.example.edu/login/token.php",
            "https://moodle.example.edu/webservice/rest/server.php",
        ]
    );

    let jsonl = core.export_audit_jsonl(&Default::default()).unwrap();
    for secret in [STALE_TOK, FRESH_TOK, USERNAME, PASSWORD] {
        assert!(!jsonl.contains(secret));
    }
}
