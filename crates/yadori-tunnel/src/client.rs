use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt as _, StreamExt as _};
use http::HeaderValue;
use http::header::AUTHORIZATION;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use yadori_proto::{Frame, FrameBody, encode_frame, parse_frame};

use crate::TunnelError;
use crate::http::{build_device_jwt, tunnel_ws_url};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct TunnelConfig {
    pub relay_url: String,
    pub device_id: String,
    pub initial_backoff_ms: u64,
    pub max_backoff_ms: u64,
    pub ping_interval: Duration,
}

impl TunnelConfig {
    pub fn new(relay_url: impl Into<String>, device_id: impl Into<String>) -> Self {
        Self {
            relay_url: relay_url.into(),
            device_id: device_id.into(),
            initial_backoff_ms: 1_000,
            max_backoff_ms: 60_000,
            ping_interval: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32, delay_ms: u64 },
}

#[derive(Clone)]
pub struct TunnelSender {
    tx: mpsc::Sender<Frame>,
}

impl TunnelSender {
    pub async fn send(&self, frame: Frame) -> Result<(), TunnelError> {
        self.tx
            .send(frame)
            .await
            .map_err(|_| TunnelError::Closed("tunnel outbound channel closed".into()))
    }

    pub fn try_send(&self, frame: Frame) -> Result<(), TunnelError> {
        self.tx
            .try_send(frame)
            .map_err(|e| TunnelError::Closed(format!("tunnel send failed: {e}")))
    }
}

pub trait TunnelHandler: Send + Sync + 'static {
    /// Signs arbitrary bytes using the device's P-256 key (ES256 raw or DER).
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String>;

    /// Called whenever a tunnel connection is established.
    fn on_connected(&self, sender: TunnelSender) -> BoxFuture<'_, ()>;

    /// Called whenever the tunnel state transitions.
    fn on_state_change(&self, _state: TunnelState) {}

    /// Called for every valid inbound frame (useful for frame recording/diagnostics).
    fn on_inbound_frame(&self, _frame: &Frame) {}

    /// Called for every outbound frame sent over the socket.
    fn on_outbound_frame(&self, _frame: &Frame) {}

    /// Handles a forwarded `req` frame on a spawned task (concurrent multiplexing).
    fn on_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()>;

    /// Handles a `cancel` frame for an in-flight request.
    fn on_cancel(&self, id: String, reason: String) -> BoxFuture<'_, ()>;

    /// Handles a `consent_req` frame from the relay.
    fn on_consent_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()>;
}

pub struct TunnelHandle {
    out_tx: mpsc::Sender<Frame>,
    state_rx: watch::Receiver<TunnelState>,
    reconnect_notify: Arc<Notify>,
    shutdown_notify: Arc<Notify>,
    shutdown_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl TunnelHandle {
    pub fn sender(&self) -> TunnelSender {
        TunnelSender {
            tx: self.out_tx.clone(),
        }
    }

    pub fn state(&self) -> TunnelState {
        self.state_rx.borrow().clone()
    }

    pub fn subscribe_state(&self) -> watch::Receiver<TunnelState> {
        self.state_rx.clone()
    }

    /// Interrupts backoff sleep and triggers an immediate reconnection attempt.
    pub fn trigger_reconnect(&self) {
        self.reconnect_notify.notify_waiters();
    }

    /// Gracefully sends `bye`, stops the reconnection loop, and awaits task exit.
    pub async fn shutdown(self) {
        let _ = self.out_tx.try_send(Frame::new(FrameBody::Bye {
            reason: "shutdown".into(),
            retry_after_ms: None,
        }));
        let _ = self.shutdown_tx.send(true);
        self.shutdown_notify.notify_waiters();
        self.reconnect_notify.notify_waiters();
        let _ = tokio::time::timeout(Duration::from_secs(3), self.task).await;
    }
}

/// Computes exponential backoff with ±20% jitter clamped to `[0, max_ms * 1.2]`.
/// `jitter_unit` must be in `[-1.0, 1.0]`.
pub fn backoff_delay_ms(attempt: u32, initial_ms: u64, max_ms: u64, jitter_unit: f64) -> u64 {
    let shift = attempt.min(20);
    let base = initial_ms
        .saturating_mul(1u64.checked_shl(shift).unwrap_or(u64::MAX))
        .min(max_ms);
    let clamped = jitter_unit.clamp(-1.0, 1.0);
    let factor = 1.0 + clamped * 0.2;
    ((base as f64) * factor).round().max(1.0) as u64
}

fn random_jitter_unit() -> f64 {
    let mut b = [0u8; 8];
    rand::fill(&mut b);
    let u = u64::from_le_bytes(b) as f64 / (u64::MAX as f64);
    u * 2.0 - 1.0
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Starts the reconnecting WebSocket tunnel loop in the background.
pub fn start_tunnel(config: TunnelConfig, handler: Arc<dyn TunnelHandler>) -> TunnelHandle {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (out_tx, mut out_rx) = mpsc::channel::<Frame>(128);
    let (state_tx, state_rx) = watch::channel(TunnelState::Disconnected);
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let reconnect_notify = Arc::new(Notify::new());
    let shutdown_notify = Arc::new(Notify::new());

    let sender = TunnelSender { tx: out_tx.clone() };
    let task_reconnect = Arc::clone(&reconnect_notify);
    let task_shutdown = Arc::clone(&shutdown_notify);

    let task = tokio::spawn(async move {
        let mut attempt: u32 = 0;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            set_state(&state_tx, &handler, TunnelState::Connecting);

            let retry_after_hint = match run_single_connection(
                &config,
                &handler,
                &sender,
                &mut out_rx,
                &mut shutdown_rx,
                &state_tx,
                &mut attempt,
            )
            .await
            {
                Ok(hint) => hint,
                Err(err) => {
                    tracing::warn!(error = %err, "tunnel connection ended with error");
                    None
                }
            };

            if *shutdown_rx.borrow() {
                break;
            }

            let delay_ms = retry_after_hint.unwrap_or_else(|| {
                backoff_delay_ms(
                    attempt,
                    config.initial_backoff_ms,
                    config.max_backoff_ms,
                    random_jitter_unit(),
                )
            });
            attempt = attempt.saturating_add(1);
            set_state(
                &state_tx,
                &handler,
                TunnelState::Reconnecting { attempt, delay_ms },
            );

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                _ = task_reconnect.notified() => {
                    attempt = 0;
                }
                _ = task_shutdown.notified() => {
                    break;
                }
            }
        }

        set_state(&state_tx, &handler, TunnelState::Disconnected);
    });

    TunnelHandle {
        out_tx,
        state_rx,
        reconnect_notify,
        shutdown_notify,
        shutdown_tx,
        task,
    }
}

fn set_state(
    tx: &watch::Sender<TunnelState>,
    handler: &Arc<dyn TunnelHandler>,
    state: TunnelState,
) {
    let _ = tx.send(state.clone());
    handler.on_state_change(state);
}

async fn run_single_connection(
    config: &TunnelConfig,
    handler: &Arc<dyn TunnelHandler>,
    sender: &TunnelSender,
    out_rx: &mut mpsc::Receiver<Frame>,
    shutdown_rx: &mut watch::Receiver<bool>,
    state_tx: &watch::Sender<TunnelState>,
    attempt: &mut u32,
) -> Result<Option<u64>, TunnelError> {
    let ws_url = tunnel_ws_url(&config.relay_url, &config.device_id)?;
    let jwt = build_device_jwt(&config.device_id, &config.relay_url, now_unix_secs(), |d| {
        handler.sign(d)
    })?;
    let mut req = ws_url
        .into_client_request()
        .map_err(|e| TunnelError::InvalidUrl(e.to_string()))?;
    let header_val = HeaderValue::from_str(&format!("Bearer {jwt}"))
        .map_err(|e| TunnelError::InvalidUrl(e.to_string()))?;
    req.headers_mut().insert(AUTHORIZATION, header_val);

    let (ws_stream, _) = connect_async(req)
        .await
        .map_err(|e| TunnelError::Connect(e.to_string()))?;
    let (mut ws_sink, mut ws_source) = ws_stream.split();

    *attempt = 0;
    set_state(state_tx, handler, TunnelState::Connected);
    handler.on_connected(sender.clone()).await;

    let mut ping_ticker = tokio::time::interval(config.ping_interval);
    ping_ticker.tick().await; // consume immediate first tick
    let mut retry_after_hint: Option<u64> = None;

    loop {
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    if let Ok(bye_txt) = encode_frame(&Frame::new(FrameBody::Bye {
                        reason: "shutdown".into(),
                        retry_after_ms: None,
                    })) {
                        let _ = ws_sink.send(Message::Text(bye_txt.into())).await;
                    }
                    let _ = ws_sink.close().await;
                    break;
                }
            }
            _ = ping_ticker.tick() => {
                let ping = Frame::ping(None);
                handler.on_outbound_frame(&ping);
                let txt = encode_frame(&ping)?;
                if ws_sink.send(Message::Text(txt.into())).await.is_err() {
                    break;
                }
            }
            outbound = out_rx.recv() => {
                let Some(frame) = outbound else {
                    break;
                };
                handler.on_outbound_frame(&frame);
                let txt = encode_frame(&frame)?;
                if ws_sink.send(Message::Text(txt.into())).await.is_err() {
                    break;
                }
            }
            inbound = ws_source.next() => {
                let Some(msg) = inbound else {
                    break;
                };
                let msg = match msg {
                    Ok(m) => m,
                    Err(e) => return Err(TunnelError::Io(e.to_string())),
                };
                match msg {
                    Message::Text(utf8) => {
                        let frame = match parse_frame(utf8.as_str()) {
                            Ok(f) => f,
                            Err(e) => {
                                tracing::warn!(error = %e, "dropping invalid inbound frame");
                                continue;
                            }
                        };
                        handler.on_inbound_frame(&frame);
                        match &frame.body {
                            FrameBody::Ping { ts } => {
                                let pong = Frame::pong(*ts);
                                handler.on_outbound_frame(&pong);
                                let txt = encode_frame(&pong)?;
                                if ws_sink.send(Message::Text(txt.into())).await.is_err() {
                                    break;
                                }
                            }
                            FrameBody::Pong { .. } => {}
                            FrameBody::Bye { retry_after_ms, .. } => {
                                retry_after_hint = *retry_after_ms;
                                let _ = ws_sink.close().await;
                                break;
                            }
                            FrameBody::Req { .. } => {
                                let h = Arc::clone(handler);
                                let s = sender.clone();
                                tokio::spawn(async move {
                                    h.on_request(frame, s).await;
                                });
                            }
                            FrameBody::Cancel { id, reason } => {
                                let h = Arc::clone(handler);
                                let id = id.clone();
                                let reason = reason.clone();
                                tokio::spawn(async move {
                                    h.on_cancel(id, reason).await;
                                });
                            }
                            FrameBody::ConsentReq { .. } => {
                                let h = Arc::clone(handler);
                                let s = sender.clone();
                                tokio::spawn(async move {
                                    h.on_consent_request(frame, s).await;
                                });
                            }
                            _ => {}
                        }
                    }
                    Message::Ping(data) => {
                        if ws_sink.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    Message::Pong(_) | Message::Binary(_) | Message::Frame(_) => {}
                }
            }
        }
    }

    Ok(retry_after_hint)
}
