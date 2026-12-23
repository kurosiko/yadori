use std::collections::BTreeSet;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures::stream::Stream;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::{BroadcastStream, ReceiverStream};

use crate::dispatcher::{McpDispatcher, SessionInfo};
use crate::protocol::{JSONRPC_PARSE_ERROR, jsonrpc_error};

pub const SESSION_HEADER: &str = "mcp-session-id";

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub bind_addr: SocketAddr,
    pub bearer_token: String,
    pub default_session: SessionInfo,
}

struct HttpState {
    dispatcher: Arc<McpDispatcher>,
    bearer_token: String,
    default_session: SessionInfo,
    sessions: Mutex<BTreeSet<String>>,
    next_session: Mutex<u64>,
}

impl HttpState {
    fn authorize(&self, headers: &HeaderMap) -> Result<(), StatusCode> {
        if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
            && !is_localhost_origin(origin)
        {
            return Err(StatusCode::FORBIDDEN);
        }
        let Some(auth) = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        else {
            return Err(StatusCode::UNAUTHORIZED);
        };
        let Some(provided) = auth.strip_prefix("Bearer ") else {
            return Err(StatusCode::UNAUTHORIZED);
        };
        if !constant_time_eq(provided.as_bytes(), self.bearer_token.as_bytes()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(())
    }

    fn create_session(&self) -> String {
        let mut seq = self.next_session.lock().unwrap_or_else(|e| e.into_inner());
        *seq += 1;
        let mut hasher = Sha256::new();
        hasher.update(seq.to_le_bytes());
        hasher.update(self.bearer_token.as_bytes());
        let id = hex::encode(&hasher.finalize()[..16]);
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone());
        id
    }

    fn has_session(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    fn remove_session(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
    }
}

pub fn build_router(config: HttpConfig, dispatcher: Arc<McpDispatcher>) -> Router {
    let state = Arc::new(HttpState {
        dispatcher,
        bearer_token: config.bearer_token,
        default_session: config.default_session,
        sessions: Mutex::new(BTreeSet::new()),
        next_session: Mutex::new(0),
    });

    Router::new()
        .route(
            "/mcp",
            post(handle_post).get(handle_get).delete(handle_delete),
        )
        .with_state(state)
}

pub async fn serve_listener(
    listener: TcpListener,
    config: HttpConfig,
    dispatcher: Arc<McpDispatcher>,
) -> std::io::Result<()> {
    let app = build_router(config, dispatcher);
    axum::serve(listener, app).await
}

pub async fn serve_http(config: HttpConfig, dispatcher: Arc<McpDispatcher>) -> std::io::Result<()> {
    let listener = TcpListener::bind(config.bind_addr).await?;
    serve_listener(listener, config, dispatcher).await
}

async fn handle_post(
    State(state): State<Arc<HttpState>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Err(code) = state.authorize(&headers) {
        return code.into_response();
    }

    let msg: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    format!("parse error: {e}"),
                    None,
                )),
            )
                .into_response();
        }
    };

    let method = msg.get("method").and_then(Value::as_str);
    let session_id = if method == Some("initialize") {
        state.create_session()
    } else {
        let Some(sid) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) else {
            return (StatusCode::BAD_REQUEST, "missing Mcp-Session-Id").into_response();
        };
        if !state.has_session(sid) {
            return (StatusCode::NOT_FOUND, "unknown Mcp-Session-Id").into_response();
        }
        sid.to_string()
    };

    let wants_sse = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("text/event-stream"));

    if wants_sse && method == Some("tools/call") {
        let (tx, rx) = mpsc::channel::<Value>(32);
        let disp = Arc::clone(&state.dispatcher);
        let sess = state.default_session.clone();
        tokio::spawn(async move {
            if let Some(resp) = disp.handle_message(&msg, &sess, Some(tx.clone())).await {
                let _ = tx.send(resp).await;
            }
        });
        let stream = ReceiverStream::new(rx).map(|val| {
            let data = serde_json::to_string(&val).unwrap_or_default();
            Ok::<Event, Infallible>(Event::default().data(data))
        });
        let mut resp = Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
            .into_response();
        if let Ok(hv) = HeaderValue::from_str(&session_id) {
            resp.headers_mut().insert(SESSION_HEADER, hv);
        }
        return resp;
    }

    let result = state
        .dispatcher
        .handle_message(&msg, &state.default_session, None)
        .await;
    let mut resp = match result {
        Some(val) => (StatusCode::OK, Json(val)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    };
    if let Ok(hv) = HeaderValue::from_str(&session_id) {
        resp.headers_mut().insert(SESSION_HEADER, hv);
    }
    resp
}

async fn handle_get(
    State(state): State<Arc<HttpState>>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    state.authorize(&headers)?;
    let Some(sid) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    if !state.has_session(sid) {
        return Err(StatusCode::NOT_FOUND);
    }
    let rx = state.dispatcher.subscribe_list_changed();
    let profile_filter = state.default_session.profile.clone();
    let stream = BroadcastStream::new(rx).filter_map(move |item| {
        let changed = item.ok()?;
        if changed != "*" && changed != profile_filter {
            return None;
        }
        let payload = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/tools/list_changed",
        });
        Some(Ok(Event::default().data(payload.to_string())))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

async fn handle_delete(State(state): State<Arc<HttpState>>, headers: HeaderMap) -> StatusCode {
    if let Err(code) = state.authorize(&headers) {
        return code;
    }
    let Some(sid) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) else {
        return StatusCode::BAD_REQUEST;
    };
    if state.remove_session(sid) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

fn is_localhost_origin(origin: &str) -> bool {
    let without_scheme = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin);
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
