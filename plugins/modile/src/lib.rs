pub mod moodle;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiMoodleHttp;

#[cfg(target_arch = "wasm32")]
impl moodle::MoodleHttp for WasiMoodleHttp {
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<(u16, Vec<u8>), String> {
        let encoded = moodle::encode_form(form);
        let headers = [("content-type", "application/x-www-form-urlencoded")];
        let resp =
            yadori_plugin_sdk::http::request("POST", url, &headers, Some(encoded.as_bytes()))?;
        Ok((resp.status, resp.body))
    }
}

pub struct ModilePlugin;

impl ToolHandler for ModilePlugin {
    fn list_tools() -> Vec<ToolDef> {
        tools::list_tools()
    }

    fn call_tool(
        name: String,
        arguments: String,
        _ctx: CallContext,
    ) -> Result<CallResult, ToolError> {
        #[cfg(target_arch = "wasm32")]
        {
            let raw_cfg = yadori_plugin_sdk::config::get();
            let config: moodle::ModileConfig = serde_json::from_str(&raw_cfg).map_err(|_| {
                ToolError::NotConfigured("config.base_url must be configured".into())
            })?;
            let creds = moodle::MoodleCredentials {
                token: yadori_plugin_sdk::secrets::get("moodle_token"),
                username: yadori_plugin_sdk::secrets::get("moodle_username"),
                password: yadori_plugin_sdk::secrets::get("moodle_password"),
            };
            let http = WasiMoodleHttp;
            tools::dispatch_tool_with_recovery(&name, &arguments, &config, &creds, &http)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (name, arguments);
            Err(ToolError::Internal(
                "host stub: use modile::tools::dispatch_tool in native unit tests".into(),
            ))
        }
    }
}

export_plugin!(ModilePlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use serde_json::{Value, json};

    use super::moodle::{
        ModileConfig, MoodleCredentials, MoodleError, MoodleHttp, call_function, encode_form,
        resolve_token,
    };
    use super::tools::{dispatch_tool, dispatch_tool_with_recovery, list_tools};

    type FormPairs = Vec<(String, String)>;
    type MockResponder = Box<dyn Fn(&str, &[(String, String)]) -> Result<(u16, Vec<u8>), String>>;

    struct MockHttp {
        calls: RefCell<Vec<(String, FormPairs)>>,
        responder: MockResponder,
    }

    impl MockHttp {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&str, &[(String, String)]) -> Result<(u16, Vec<u8>), String> + 'static,
        {
            Self {
                calls: RefCell::new(Vec::new()),
                responder: Box::new(f),
            }
        }
    }

    impl MoodleHttp for MockHttp {
        fn post_form(
            &self,
            url: &str,
            form: &[(String, String)],
        ) -> Result<(u16, Vec<u8>), String> {
            self.calls
                .borrow_mut()
                .push((url.to_string(), form.to_vec()));
            (self.responder)(url, form)
        }
    }

    fn cfg() -> ModileConfig {
        ModileConfig {
            base_url: "https://moodle.example.edu/".into(),
            service: None,
        }
    }

    #[test]
    fn manifest_matches_runtime_tools_and_enforces_write_ask_defaults() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(runtime_tools.len(), 23);
        assert_eq!(manifest_tools.len(), 23);

        let manifest_names: BTreeSet<&str> = manifest_tools
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        let runtime_names: BTreeSet<&str> = runtime_tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(manifest_names, runtime_names);

        let read_count = runtime_tools
            .iter()
            .filter(|t| t.annotations.read_only)
            .count();
        let write_count = runtime_tools
            .iter()
            .filter(|t| !t.annotations.read_only)
            .count();
        assert_eq!(read_count, 15);
        assert_eq!(write_count, 8);

        assert_eq!(manifest["permissions"]["notifications"], false);
        for t in manifest_tools {
            let is_read = t["annotations"]["readOnlyHint"].as_bool().unwrap();
            let expected = if is_read { "allow" } else { "ask" };
            assert_eq!(t["default_policy"].as_str().unwrap(), expected);
        }
    }

    #[test]
    fn form_encoding_and_url_validation() {
        let encoded = encode_form(&[
            ("a[0]".into(), "hello world".into()),
            ("b".into(), "x+y/z=1".into()),
        ]);
        assert_eq!(encoded, "a%5B0%5D=hello%20world&b=x%2By%2Fz%3D1");

        assert!(
            ModileConfig {
                base_url: "http://moodle.example.edu".into(),
                service: None
            }
            .normalized_base_url()
            .is_err()
        );
        assert!(
            ModileConfig {
                base_url: "https://user:pass@moodle.example.edu".into(),
                service: None
            }
            .normalized_base_url()
            .is_err()
        );
        assert!(
            ModileConfig {
                base_url: "https://moodle.example.edu?foo=bar".into(),
                service: None
            }
            .normalized_base_url()
            .is_err()
        );
        assert_eq!(
            cfg().normalized_base_url().unwrap(),
            "https://moodle.example.edu"
        );
    }

    #[test]
    fn errors_and_exceptions_never_leak_secrets() {
        let secret = "SECRET_MOODLE_TOKEN_98765";
        let http_err = MockHttp::new(|_, _| {
            Err("connection failed while sending SECRET_MOODLE_TOKEN_98765".into())
        });
        let err = call_function(
            &cfg(),
            secret,
            "core_webservice_get_site_info",
            vec![],
            &http_err,
        )
        .unwrap_err();
        assert!(!err.to_string().contains(secret));

        let moodle_err = MockHttp::new(|_, _| {
            Ok((
                200,
                json!({
                    "exception": "webservice_access_exception",
                    "errorcode": "invalidtoken",
                    "message": "Invalid token SECRET_MOODLE_TOKEN_98765"
                })
                .to_string()
                .into_bytes(),
            ))
        });
        let err = call_function(
            &cfg(),
            secret,
            "core_webservice_get_site_info",
            vec![],
            &moodle_err,
        )
        .unwrap_err();
        assert!(
            matches!(err, MoodleError::Moodle { ref code, ref exception } if code == "invalidtoken" && exception.as_deref() == Some("webservice_access_exception"))
        );
        assert!(!err.to_string().contains(secret));
    }

    #[test]
    fn login_token_exchange_is_memory_only() {
        let http = MockHttp::new(|url, form| {
            assert_eq!(url, "https://moodle.example.edu/login/token.php");
            assert!(
                form.iter()
                    .any(|(k, v)| k == "service" && v == "moodle_mobile_app")
            );
            Ok((
                200,
                json!({ "token": "ephemeral-tok" }).to_string().into_bytes(),
            ))
        });
        let creds = MoodleCredentials {
            token: None,
            username: Some("student".into()),
            password: Some("pw".into()),
        };
        assert_eq!(
            resolve_token(&cfg(), &creds, &http).unwrap(),
            "ephemeral-tok"
        );
        assert_eq!(http.calls.borrow().len(), 1);
    }

    #[test]
    fn all_23_tools_dispatch_expected_wsfunctions() {
        let http = MockHttp::new(|url, form| {
            assert_eq!(url, "https://moodle.example.edu/webservice/rest/server.php");
            let wsfn = form
                .iter()
                .find(|(k, _)| k == "wsfunction")
                .map(|(_, v)| v.as_str())
                .unwrap();
            let payload = match wsfn {
                "core_course_get_contents" => json!([
                    {
                        "name": "Week 1",
                        "modules": [
                            { "id": 10, "name": "Slides", "modname": "resource", "url": "https://moodle.example.edu/mod/resource/10", "contents": [] },
                            { "id": 11, "name": "Quiz 1", "modname": "quiz" }
                        ]
                    }
                ]),
                _ => json!({ "wsfunction": wsfn, "ok": true }),
            };
            Ok((200, payload.to_string().into_bytes()))
        });

        let cases = vec![
            ("get_site_info", "{}"),
            ("list_courses", r#"{"user_id":7}"#),
            (
                "get_timeline_courses",
                r#"{"classification":"inprogress","offset":0}"#,
            ),
            ("get_course_contents", r#"{"course_id":101}"#),
            ("list_course_materials", r#"{"course_id":101}"#),
            ("list_assignments", r#"{"course_ids":[101]}"#),
            ("get_assignment_status", r#"{"assignment_id":201}"#),
            ("get_grades", r#"{"course_id":101,"user_ids":[7]}"#),
            ("list_quizzes", r#"{"course_ids":[101]}"#),
            ("get_quiz_access_info", r#"{"quiz_id":301}"#),
            ("list_quiz_attempts", r#"{"quiz_id":301,"user_id":7}"#),
            ("get_quiz_attempt_review", r#"{"attempt_id":401}"#),
            ("list_feedbacks", r#"{"course_ids":[101]}"#),
            ("list_choices", r#"{"course_ids":[101]}"#),
            ("get_choice_options", r#"{"choice_id":501}"#),
            (
                "save_assignment_draft",
                r#"{"assignment_id":201,"online_text":"draft"}"#,
            ),
            (
                "submit_assignment",
                r#"{"assignment_id":201,"accept_submission_statement":true}"#,
            ),
            (
                "upload_assignment_file",
                r#"{"filename":"a.txt","filecontent_base64":"aGVsbG8="}"#,
            ),
            ("start_quiz_attempt", r#"{"quiz_id":301}"#),
            (
                "save_quiz_answers",
                r#"{"attempt_id":401,"data":[{"name":"q1","value":"A"}]}"#,
            ),
            (
                "finish_quiz_attempt",
                r#"{"attempt_id":401,"finish_attempt":true}"#,
            ),
            ("submit_choice", r#"{"choice_id":501,"option_ids":[1]}"#),
            (
                "submit_feedback_page",
                r#"{"feedback_id":601,"course_id":101,"page":0,"responses":[{"name":"r1","value":"yes"}]}"#,
            ),
        ];
        assert_eq!(cases.len(), 23);

        for (tool, args) in cases {
            let res = dispatch_tool(tool, args, &cfg(), "tok-1", &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);
        }
        assert_eq!(http.calls.borrow().len(), 23);
    }

    #[test]
    fn expired_static_token_falls_back_to_login_token_and_retries_once() {
        let stale = "STALE_SENTINEL_TOK";
        let fresh = "FRESH_SENTINEL_TOK";
        let pass = "SECRET_PW_SENTINEL";
        let http = MockHttp::new(move |url, form| {
            if url.ends_with("/login/token.php") {
                return Ok((200, json!({ "token": fresh }).to_string().into_bytes()));
            }
            let tok = form
                .iter()
                .find(|(k, _)| k == "wstoken")
                .map(|(_, v)| v.as_str());
            if tok == Some(stale) {
                Ok((
                    200,
                    json!({
                        "exception": "webservice_access_exception",
                        "errorcode": "invalidtoken",
                        "message": "Invalid token STALE_SENTINEL_TOK"
                    })
                    .to_string()
                    .into_bytes(),
                ))
            } else {
                assert_eq!(tok, Some(fresh));
                Ok((200, json!({ "userid": 42 }).to_string().into_bytes()))
            }
        });
        let creds = MoodleCredentials {
            token: Some(stale.into()),
            username: Some("student".into()),
            password: Some(pass.into()),
        };
        let res = dispatch_tool_with_recovery("get_site_info", "{}", &cfg(), &creds, &http)
            .expect("should recover via login/token.php");
        assert!(!res.is_error);
        let calls = http.calls.borrow();
        assert_eq!(calls.len(), 3);
        assert!(calls[0].0.ends_with("/webservice/rest/server.php"));
        assert!(calls[1].0.ends_with("/login/token.php"));
        assert!(calls[2].0.ends_with("/webservice/rest/server.php"));
    }

    #[test]
    fn write_tool_retries_only_on_pre_dispatch_token_rejection() {
        let stale = "STALE_WRITE_TOK";
        let fresh = "FRESH_WRITE_TOK";
        let pass = "SECRET_WRITE_PW";
        let pre_dispatch_http = MockHttp::new(move |url, form| {
            if url.ends_with("/login/token.php") {
                return Ok((200, json!({ "token": fresh }).to_string().into_bytes()));
            }
            let tok = form
                .iter()
                .find(|(k, _)| k == "wstoken")
                .map(|(_, v)| v.as_str());
            if tok == Some(stale) {
                Ok((
                    200,
                    json!({
                        "exception": "webservice_access_exception",
                        "errorcode": "expiredtoken",
                        "message": "Expired"
                    })
                    .to_string()
                    .into_bytes(),
                ))
            } else {
                assert_eq!(tok, Some(fresh));
                Ok((200, json!({ "warnings": [] }).to_string().into_bytes()))
            }
        });
        let creds = MoodleCredentials {
            token: Some(stale.into()),
            username: Some("student".into()),
            password: Some(pass.into()),
        };
        let ok = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"assignment_id":201}"#,
            &cfg(),
            &creds,
            &pre_dispatch_http,
        )
        .expect("pre-dispatch expiredtoken should recover for write tool");
        assert!(!ok.is_error);
        assert_eq!(pre_dispatch_http.calls.borrow().len(), 3);

        // Activity-level exception must NEVER retry a write tool even with invalidtoken code.
        let activity_http = MockHttp::new(|_, _| {
            Ok((
                200,
                json!({
                    "exception": "moodle_exception",
                    "errorcode": "invalidtoken",
                    "message": "activity error STALE_WRITE_TOK SECRET_WRITE_PW"
                })
                .to_string()
                .into_bytes(),
            ))
        });
        let err = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"assignment_id":201}"#,
            &cfg(),
            &creds,
            &activity_http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains(stale));
        assert!(!err_str.contains(pass));
        assert_eq!(activity_http.calls.borrow().len(), 1);
    }

    #[test]
    fn no_retry_without_password_credentials_or_when_same_token_returned() {
        let stale = "STALE_ONLY_TOK";
        let pass = "SECRET_PW_SAME";
        let no_pw_http = MockHttp::new(|_, _| {
            Ok((
                200,
                json!({
                    "exception": "webservice_access_exception",
                    "errorcode": "invalidtoken",
                    "message": "Invalid STALE_ONLY_TOK"
                })
                .to_string()
                .into_bytes(),
            ))
        });
        let no_pw_creds = MoodleCredentials {
            token: Some(stale.into()),
            username: None,
            password: None,
        };
        let err =
            dispatch_tool_with_recovery("get_site_info", "{}", &cfg(), &no_pw_creds, &no_pw_http)
                .unwrap_err();
        assert!(!format!("{err:?}").contains(stale));
        assert_eq!(no_pw_http.calls.borrow().len(), 1);

        let same_tok_http = MockHttp::new(move |url, _| {
            if url.ends_with("/login/token.php") {
                Ok((200, json!({ "token": stale }).to_string().into_bytes()))
            } else {
                Ok((
                    200,
                    json!({
                        "exception": "webservice_access_exception",
                        "errorcode": "invalidtoken",
                        "message": "Invalid STALE_ONLY_TOK SECRET_PW_SAME"
                    })
                    .to_string()
                    .into_bytes(),
                ))
            }
        });
        let pw_creds = MoodleCredentials {
            token: Some(stale.into()),
            username: Some("student".into()),
            password: Some(pass.into()),
        };
        let err =
            dispatch_tool_with_recovery("get_site_info", "{}", &cfg(), &pw_creds, &same_tok_http)
                .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains(stale));
        assert!(!err_str.contains(pass));
        assert_eq!(same_tok_http.calls.borrow().len(), 2);
    }
}
