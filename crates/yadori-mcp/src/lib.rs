pub mod dispatcher;
pub mod http;
pub mod protocol;
pub mod stdio;

pub use dispatcher::{
    BoxFuture, CallDispatchError, McpBackend, McpDispatcher, ProgressEvent, SessionInfo,
    ToolCallRequest, request_key_from_id,
};
pub use http::{HttpConfig, SESSION_HEADER, build_router, serve_http, serve_listener};
pub use protocol::{
    AppErrorCode, Catalog, JSONRPC_INTERNAL_ERROR, JSONRPC_INVALID_PARAMS, JSONRPC_INVALID_REQUEST,
    JSONRPC_METHOD_NOT_FOUND, JSONRPC_PARSE_ERROR, LATEST_PROTOCOL_VERSION, PublicTool,
    PublicToolAnnotations, SUPPORTED_PROTOCOL_VERSIONS, ToolCallOutcome, ToolContent,
    jsonrpc_error, jsonrpc_result, negotiate_protocol_version, tool_error_result,
};
pub use stdio::{serve_stdio, serve_stdio_streams};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::TcpListener;
    use tokio::sync::{broadcast, mpsc};

    use super::*;

    struct FakeBackend {
        changed_tx: broadcast::Sender<String>,
    }

    impl FakeBackend {
        fn new() -> Self {
            let (changed_tx, _) = broadcast::channel(8);
            Self { changed_tx }
        }
    }

    impl McpBackend for FakeBackend {
        fn list_catalog<'a>(
            &'a self,
            _profile: &'a str,
            _client_id: &'a str,
            _grant_id: &'a str,
        ) -> BoxFuture<'a, Result<Catalog, CallDispatchError>> {
            Box::pin(async {
                Ok(Catalog::from_tools(vec![PublicTool {
                    name: "hello__greet".into(),
                    title: Some("Greet".into()),
                    description: "Greets".into(),
                    input_schema: json!({"type":"object"}),
                    output_schema: None,
                    annotations: PublicToolAnnotations {
                        read_only_hint: true,
                        ..Default::default()
                    },
                }]))
            })
        }

        fn call_tool<'a>(
            &'a self,
            req: ToolCallRequest,
        ) -> BoxFuture<'a, Result<ToolCallOutcome, CallDispatchError>> {
            Box::pin(async move {
                match (req.plugin_id.as_str(), req.tool_name.as_str()) {
                    ("hello", "greet") => {
                        if let Some(tx) = req.progress_tx {
                            let _ = tx
                                .send(ProgressEvent {
                                    progress: 0.5,
                                    total: Some(1.0),
                                    message: Some("halfway".into()),
                                })
                                .await;
                        }
                        Ok(ToolCallOutcome {
                            content: vec![ToolContent::Text("hello!".into())],
                            structured: None,
                            is_error: false,
                        })
                    }
                    ("hello", "wait") => {
                        for _ in 0..50 {
                            if req.cancel.load(Ordering::Relaxed) {
                                return Err(CallDispatchError::app(
                                    AppErrorCode::Timeout,
                                    "cancelled",
                                ));
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                        }
                        Ok(ToolCallOutcome {
                            content: vec![ToolContent::Text("finished".into())],
                            structured: None,
                            is_error: false,
                        })
                    }
                    ("hello", "denied") => Err(CallDispatchError::app(
                        AppErrorCode::PolicyDenied,
                        "blocked by policy",
                    )),
                    _ => Err(CallDispatchError::UnknownTool(format!(
                        "{}__{}",
                        req.plugin_id, req.tool_name
                    ))),
                }
            })
        }

        fn subscribe_list_changed(&self) -> broadcast::Receiver<String> {
            self.changed_tx.subscribe()
        }
    }

    fn test_session() -> SessionInfo {
        SessionInfo {
            client_id: "c1".into(),
            grant_id: "g1".into(),
            profile: "default".into(),
            locale: "en".into(),
        }
    }

    #[tokio::test]
    async fn negotiate_catalog_call_error_and_progress() {
        assert_eq!(negotiate_protocol_version(Some("2025-06-18")), "2025-06-18");
        assert_eq!(negotiate_protocol_version(Some("2025-11-25")), "2025-11-25");
        assert_eq!(negotiate_protocol_version(Some("2099-01-01")), "2025-11-25");

        let disp = Arc::new(McpDispatcher::new(Arc::new(FakeBackend::new())));
        let init = disp
            .handle_message(
                &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
                &test_session(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");

        assert!(
            disp.handle_message(
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                &test_session(),
                None
            )
            .await
            .is_none()
        );

        let list = disp
            .handle_message(
                &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
                &test_session(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(list["result"]["tools"][0]["name"], "hello__greet");

        let (tx, mut rx) = mpsc::channel(8);
        let call = disp
            .handle_message(
                &json!({
                    "jsonrpc":"2.0","id":3,"method":"tools/call",
                    "params":{"name":"hello__greet","arguments":{},"_meta":{"progressToken":"tok1"}}
                }),
                &test_session(),
                Some(tx),
            )
            .await
            .unwrap();
        assert_eq!(call["result"]["content"][0]["text"], "hello!");
        let prog = rx.recv().await.unwrap();
        assert_eq!(prog["method"], "notifications/progress");
        assert_eq!(prog["params"]["progressToken"], "tok1");

        // Policy denial becomes isError: true with structuredContent.error.code
        let denied = disp
            .handle_message(
                &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"hello__denied","arguments":{}}}),
                &test_session(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(denied["result"]["isError"], true);
        assert_eq!(
            denied["result"]["structuredContent"]["error"]["code"],
            "policy_denied"
        );

        // Unknown tool becomes JSON-RPC -32602
        let unknown = disp
            .handle_message(
                &json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"hello__nope","arguments":{}}}),
                &test_session(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(unknown["error"]["code"], JSONRPC_INVALID_PARAMS);
    }

    #[tokio::test]
    async fn stdio_roundtrip_and_cancellation() {
        let disp = Arc::new(McpDispatcher::new(Arc::new(FakeBackend::new())));
        let (c_read, s_write) = tokio::io::duplex(8192);
        let (s_read, mut c_write) = tokio::io::duplex(8192);
        let server = tokio::spawn(serve_stdio_streams(
            BufReader::new(s_read),
            s_write,
            disp,
            test_session(),
        ));

        c_write
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/call\",\"params\":{\"name\":\"hello__wait\",\"arguments\":{}}}\n")
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        c_write
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":10}}\n")
            .await
            .unwrap();
        drop(c_write);

        let mut lines = BufReader::new(c_read).lines();
        let line = lines.next_line().await.unwrap().unwrap();
        let val: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(val["id"], 10);
        assert_eq!(val["result"]["isError"], true);
        server.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn localhost_http_auth_origin_session_and_delete() {
        let disp = Arc::new(McpDispatcher::new(Arc::new(FakeBackend::new())));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cfg = HttpConfig {
            bind_addr: addr,
            bearer_token: "test-token".into(),
            default_session: test_session(),
        };
        let server = tokio::spawn(serve_listener(listener, cfg, disp));

        let url = format!("http://{addr}/mcp");
        let client = reqwest::Client::new();

        // Missing auth -> 401
        let r = client.post(&url).body("{}").send().await.unwrap();
        assert_eq!(r.status(), 401);

        // Non-localhost origin -> 403
        let r = client
            .post(&url)
            .bearer_auth("test-token")
            .header("Origin", "https://evil.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);

        // Initialize -> session header
        let r = client
            .post(&url)
            .bearer_auth("test-token")
            .header("Origin", format!("http://localhost:{}", addr.port()))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let sid = r
            .headers()
            .get(SESSION_HEADER)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        // tools/call works with session
        let r = client
            .post(&url)
            .bearer_auth("test-token")
            .header(SESSION_HEADER, &sid)
            .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"hello__greet","arguments":{}}}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["result"]["content"][0]["text"], "hello!");

        // DELETE closes session
        let r = client
            .delete(&url)
            .bearer_auth("test-token")
            .header(SESSION_HEADER, &sid)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 204);

        let r = client
            .post(&url)
            .bearer_auth("test-token")
            .header(SESSION_HEADER, &sid)
            .json(&json!({"jsonrpc":"2.0","id":3,"method":"ping"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);

        server.abort();
    }
}
