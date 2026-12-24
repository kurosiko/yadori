use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::sync::mpsc;

use crate::dispatcher::{McpDispatcher, SessionInfo};
use crate::protocol::{JSONRPC_PARSE_ERROR, jsonrpc_error};

/// Serves line-delimited JSON-RPC 2.0 MCP traffic over arbitrary async streams.
/// Supports concurrent `tools/call` execution, `notifications/cancelled`, and
/// `notifications/progress` / `notifications/tools/list_changed`.
pub async fn serve_stdio_streams<R, W>(
    reader: R,
    mut writer: W,
    dispatcher: Arc<McpDispatcher>,
    session: SessionInfo,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (out_tx, mut out_rx) = mpsc::channel::<Value>(128);
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if let Ok(line) = serde_json::to_string(&msg) {
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if writer.write_all(b"\n").await.is_err() {
                    break;
                }
                if writer.flush().await.is_err() {
                    break;
                }
            }
        }
    });

    let mut list_changed_rx = dispatcher.subscribe_list_changed();
    let list_tx = out_tx.clone();
    let profile_filter = session.profile.clone();
    let list_task = tokio::spawn(async move {
        while let Ok(changed_profile) = list_changed_rx.recv().await {
            if changed_profile == "*" || changed_profile == profile_filter {
                let notif = serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/tools/list_changed",
                });
                if list_tx.send(notif).await.is_err() {
                    break;
                }
            }
        }
    });

    let mut lines = reader.lines();
    let mut active_tasks = Vec::new();
    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    format!("parse error: {e}"),
                    None,
                );
                let _ = out_tx.send(err).await;
                continue;
            }
        };

        // Handle cancel notifications immediately without queuing behind tool calls
        if parsed.get("method").and_then(Value::as_str) == Some("notifications/cancelled") {
            let _ = dispatcher.handle_message(&parsed, &session, None).await;
            continue;
        }

        let disp = Arc::clone(&dispatcher);
        let sess = session.clone();
        let tx = out_tx.clone();
        active_tasks.push(tokio::spawn(async move {
            let resp = disp.handle_message(&parsed, &sess, Some(tx.clone())).await;
            if let Some(msg) = resp {
                let _ = tx.send(msg).await;
            }
        }));
    }

    for task in active_tasks {
        let _ = task.await;
    }
    list_task.abort();
    drop(out_tx);
    let _ = writer_task.await;
    Ok(())
}

pub async fn serve_stdio(
    dispatcher: Arc<McpDispatcher>,
    session: SessionInfo,
) -> std::io::Result<()> {
    serve_stdio_streams(
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        dispatcher,
        session,
    )
    .await
}
