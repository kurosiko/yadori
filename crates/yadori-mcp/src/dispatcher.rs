use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use yadori_manifest::split_public_tool_name;

use crate::protocol::{
    AppErrorCode, Catalog, JSONRPC_INVALID_PARAMS, JSONRPC_INVALID_REQUEST,
    JSONRPC_METHOD_NOT_FOUND, ToolCallOutcome, jsonrpc_error, jsonrpc_result,
    negotiate_protocol_version, tool_error_result,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct ProgressEvent {
    pub progress: f64,
    pub total: Option<f64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub client_id: String,
    pub grant_id: String,
    pub profile: String,
    pub locale: String,
}

#[derive(Debug, Clone)]
pub struct ToolCallRequest {
    pub request_id: String,
    pub client_id: String,
    pub grant_id: String,
    pub profile: String,
    pub plugin_id: String,
    pub tool_name: String,
    pub arguments: String,
    pub locale: String,
    pub cancel: Arc<AtomicBool>,
    pub progress_tx: Option<mpsc::Sender<ProgressEvent>>,
}

#[derive(Debug, Clone)]
pub enum CallDispatchError {
    UnknownTool(String),
    App { code: AppErrorCode, message: String },
}

impl CallDispatchError {
    pub fn app(code: AppErrorCode, message: impl Into<String>) -> Self {
        Self::App {
            code,
            message: message.into(),
        }
    }
}

pub trait McpBackend: Send + Sync {
    fn list_catalog<'a>(
        &'a self,
        profile: &'a str,
        client_id: &'a str,
        grant_id: &'a str,
    ) -> BoxFuture<'a, Result<Catalog, CallDispatchError>>;

    fn call_tool<'a>(
        &'a self,
        req: ToolCallRequest,
    ) -> BoxFuture<'a, Result<ToolCallOutcome, CallDispatchError>>;

    fn subscribe_list_changed(&self) -> broadcast::Receiver<String>;
}

pub struct McpDispatcher {
    backend: Arc<dyn McpBackend>,
    server_name: String,
    server_version: String,
    active_requests: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
}

impl McpDispatcher {
    pub fn new(backend: Arc<dyn McpBackend>) -> Self {
        Self {
            backend,
            server_name: "yadori".to_string(),
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            active_requests: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn subscribe_list_changed(&self) -> broadcast::Receiver<String> {
        self.backend.subscribe_list_changed()
    }

    pub fn cancel_request(&self, request_key: &str) {
        if let Some(flag) = self
            .active_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(request_key)
        {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub async fn list_catalog(
        &self,
        profile: &str,
        client_id: &str,
        grant_id: &str,
    ) -> Result<Catalog, CallDispatchError> {
        self.backend
            .list_catalog(profile, client_id, grant_id)
            .await
    }

    /// Dispatches one JSON-RPC 2.0 request/notification. Returns `None` for notifications.
    pub async fn handle_message(
        &self,
        msg: &Value,
        session: &SessionInfo,
        progress_tx: Option<mpsc::Sender<Value>>,
    ) -> Option<Value> {
        self.handle_message_with_request_id(msg, session, None, progress_tx)
            .await
    }

    /// Dispatches one JSON-RPC 2.0 request/notification, optionally binding a caller-supplied
    /// `request_id` (e.g. relay ULID) for tracing, audit logs, progress routing, and cancellation.
    pub async fn handle_message_with_request_id(
        &self,
        msg: &Value,
        session: &SessionInfo,
        request_id_override: Option<String>,
        progress_tx: Option<mpsc::Sender<Value>>,
    ) -> Option<Value> {
        let Some(obj) = msg.as_object() else {
            return Some(jsonrpc_error(
                Value::Null,
                JSONRPC_INVALID_REQUEST,
                "JSON-RPC message must be an object",
                None,
            ));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return id.map(|req_id| {
                jsonrpc_error(req_id, JSONRPC_INVALID_REQUEST, "missing 'method'", None)
            });
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "notifications/initialized" => None,
            "notifications/cancelled" => {
                if let Some(req_id) = params.get("requestId") {
                    self.cancel_request(&request_key_from_id(req_id));
                }
                None
            }
            "initialize" => {
                let req_id = id?;
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let proto = negotiate_protocol_version(requested);
                Some(jsonrpc_result(
                    req_id,
                    json!({
                        "protocolVersion": proto,
                        "capabilities": {
                            "tools": { "listChanged": true }
                        },
                        "serverInfo": {
                            "name": self.server_name,
                            "version": self.server_version,
                        }
                    }),
                ))
            }
            "ping" => id.map(|req_id| jsonrpc_result(req_id, json!({}))),
            "tools/list" => {
                let req_id = id?;
                match self
                    .backend
                    .list_catalog(&session.profile, &session.client_id, &session.grant_id)
                    .await
                {
                    Ok(catalog) => Some(jsonrpc_result(
                        req_id,
                        json!({
                            "tools": catalog.tools,
                        }),
                    )),
                    Err(CallDispatchError::App { code, message }) => Some(jsonrpc_error(
                        req_id,
                        JSONRPC_INVALID_REQUEST,
                        message,
                        Some(json!({ "code": code.as_str() })),
                    )),
                    Err(CallDispatchError::UnknownTool(name)) => Some(jsonrpc_error(
                        req_id,
                        JSONRPC_INVALID_PARAMS,
                        format!("unknown tool: {name}"),
                        None,
                    )),
                }
            }
            "tools/call" => {
                let req_id = id?;
                let req_key = request_id_override.unwrap_or_else(|| request_key_from_id(&req_id));
                let Some(public_name) = params.get("name").and_then(Value::as_str) else {
                    return Some(jsonrpc_error(
                        req_id,
                        JSONRPC_INVALID_PARAMS,
                        "missing tool 'name'",
                        None,
                    ));
                };
                let Some((plugin_id, tool_name)) = split_public_tool_name(public_name) else {
                    return Some(jsonrpc_error(
                        req_id,
                        JSONRPC_INVALID_PARAMS,
                        format!("invalid tool name '{public_name}'"),
                        None,
                    ));
                };
                let arguments_val = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let arguments = match serde_json::to_string(&arguments_val) {
                    Ok(s) => s,
                    Err(e) => {
                        return Some(jsonrpc_error(
                            req_id,
                            JSONRPC_INVALID_PARAMS,
                            format!("invalid arguments: {e}"),
                            None,
                        ));
                    }
                };
                let progress_token = params
                    .get("_meta")
                    .and_then(|m| m.get("progressToken"))
                    .cloned();

                let (prog_tx, prog_forwarder) =
                    if let (Some(token), Some(out_tx)) = (progress_token, progress_tx) {
                        let (tx, mut rx) = mpsc::channel::<ProgressEvent>(32);
                        let handle = tokio::spawn(async move {
                            while let Some(ev) = rx.recv().await {
                                let mut notif_params = json!({
                                    "progressToken": token,
                                    "progress": ev.progress,
                                });
                                if let Some(total) = ev.total {
                                    notif_params["total"] = json!(total);
                                }
                                if let Some(msg) = ev.message {
                                    notif_params["message"] = json!(msg);
                                }
                                let notif = json!({
                                    "jsonrpc": "2.0",
                                    "method": "notifications/progress",
                                    "params": notif_params,
                                });
                                if out_tx.send(notif).await.is_err() {
                                    break;
                                }
                            }
                        });
                        (Some(tx), Some(handle))
                    } else {
                        (None, None)
                    };

                let cancel_flag = Arc::new(AtomicBool::new(false));
                self.active_requests
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(req_key.clone(), Arc::clone(&cancel_flag));

                let call_req = ToolCallRequest {
                    request_id: req_key.clone(),
                    client_id: session.client_id.clone(),
                    grant_id: session.grant_id.clone(),
                    profile: session.profile.clone(),
                    plugin_id: plugin_id.to_string(),
                    tool_name: tool_name.to_string(),
                    arguments,
                    locale: session.locale.clone(),
                    cancel: cancel_flag,
                    progress_tx: prog_tx,
                };

                let result = self.backend.call_tool(call_req).await;

                self.active_requests
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&req_key);
                if let Some(handle) = prog_forwarder {
                    let _ = handle.await;
                }

                let response = match result {
                    Ok(outcome) => jsonrpc_result(req_id, outcome.to_mcp_json()),
                    Err(CallDispatchError::UnknownTool(name)) => jsonrpc_error(
                        req_id,
                        JSONRPC_INVALID_PARAMS,
                        format!("unknown tool: {name}"),
                        None,
                    ),
                    Err(CallDispatchError::App { code, message }) => {
                        jsonrpc_result(req_id, tool_error_result(code, message))
                    }
                };
                Some(response)
            }
            other => id.map(|req_id| {
                jsonrpc_error(
                    req_id,
                    JSONRPC_METHOD_NOT_FOUND,
                    format!("method not found: {other}"),
                    None,
                )
            }),
        }
    }
}

pub fn request_key_from_id(id: &Value) -> String {
    match id {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}
