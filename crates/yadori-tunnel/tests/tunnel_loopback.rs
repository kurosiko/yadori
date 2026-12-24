use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt as _, StreamExt as _};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use yadori_proto::{
    ClientRef, Frame, FrameBody, PING_FRAME_TEXT, PONG_FRAME_TEXT, encode_frame, parse_frame,
    verify_device_jwt,
};
use yadori_tunnel::{
    BoxFuture, TunnelConfig, TunnelHandler, TunnelSender, TunnelState, backoff_delay_ms,
    start_tunnel, tunnel_ws_url,
};

struct MockHandler {
    signing_key: SigningKey,
    connected_tx: Mutex<Option<oneshot::Sender<()>>>,
    cancelled: Mutex<Vec<(String, String)>>,
    connections: AtomicUsize,
}

impl TunnelHandler for MockHandler {
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        let sig: Signature = self.signing_key.sign(data);
        Ok(sig.to_bytes().to_vec())
    }

    fn on_connected(&self, sender: TunnelSender) -> BoxFuture<'_, ()> {
        self.connections.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let _ = sender
                .send(Frame::new(FrameBody::Catalog {
                    profile: "default".into(),
                    etag: "e1".into(),
                    tools: vec![json!({ "name": "hello__greet" })],
                }))
                .await;
            if let Some(tx) = self.connected_tx.lock().await.take() {
                let _ = tx.send(());
            }
        })
    }

    fn on_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let FrameBody::Req { id, .. } = req.body {
                let _ = sender
                    .send(Frame::new(FrameBody::Evt {
                        id: id.clone(),
                        body: json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progress": 1 } }),
                    }))
                    .await;
                let _ = sender
                    .send(Frame::new(FrameBody::Res {
                        id,
                        body: json!({ "jsonrpc": "2.0", "id": 1, "result": { "ok": true } }),
                    }))
                    .await;
            }
        })
    }

    fn on_cancel(&self, id: String, reason: String) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.cancelled.lock().await.push((id, reason));
        })
    }

    fn on_consent_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let FrameBody::ConsentReq { cid, .. } = req.body {
                let _ = sender
                    .send(Frame::new(FrameBody::ConsentRes {
                        cid,
                        approved: false,
                        grant: None,
                    }))
                    .await;
            }
        })
    }
}

#[test]
fn backoff_and_ws_url_helpers() {
    assert_eq!(backoff_delay_ms(0, 1000, 60_000, 0.0), 1000);
    assert_eq!(backoff_delay_ms(0, 1000, 60_000, -1.0), 800);
    assert_eq!(backoff_delay_ms(0, 1000, 60_000, 1.0), 1200);
    assert_eq!(backoff_delay_ms(10, 1000, 60_000, 0.0), 60_000);
    assert_eq!(
        tunnel_ws_url("https://relay.example.com", "dev_1").unwrap(),
        "wss://relay.example.com/v1/devices/dev_1/tunnel"
    );
    assert_eq!(
        tunnel_ws_url("http://127.0.0.1:8787", "dev_1").unwrap(),
        "ws://127.0.0.1:8787/v1/devices/dev_1/tunnel"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tunnel_multiplexes_req_evt_res_cancel_ping_and_reconnects_after_bye() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let relay_url = format!("http://{addr}");

    let sk = SigningKey::from_bytes((&[0x33u8; 32]).into()).unwrap();
    let pub_sec1 = sk.verifying_key().to_sec1_point(false).as_bytes().to_vec();
    let device_id = "dev_loopback".to_string();

    let (conn_tx, conn_rx) = oneshot::channel();
    let handler = Arc::new(MockHandler {
        signing_key: sk,
        connected_tx: Mutex::new(Some(conn_tx)),
        cancelled: Mutex::new(Vec::new()),
        connections: AtomicUsize::new(0),
    });

    let got_evt = Arc::new(AtomicBool::new(false));
    let got_res = Arc::new(AtomicBool::new(false));
    let got_pong = Arc::new(AtomicBool::new(false));
    let got_catalog = Arc::new(AtomicBool::new(false));

    let server_pub = pub_sec1.clone();
    let server_aud = relay_url.clone();
    let evt_flag = Arc::clone(&got_evt);
    let res_flag = Arc::clone(&got_res);
    let pong_flag = Arc::clone(&got_pong);
    let cat_flag = Arc::clone(&got_catalog);

    let server = tokio::spawn(async move {
        // Connection 1
        let (stream1, _) = listener.accept().await.unwrap();
        let auth_ok = Arc::new(AtomicBool::new(false));
        let auth_flag = Arc::clone(&auth_ok);
        let pub_copy = server_pub.clone();
        let aud_copy = server_aud.clone();
        let ws1 = accept_hdr_async(stream1, move |req: &Request, resp: Response| {
            let auth = req
                .headers()
                .get("authorization")
                .unwrap()
                .to_str()
                .unwrap();
            let jwt = auth.strip_prefix("Bearer ").unwrap();
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            let claims = verify_device_jwt(jwt, &pub_copy, &aud_copy, now).unwrap();
            assert_eq!(claims.sub, "dev_loopback");
            auth_flag.store(true, Ordering::SeqCst);
            Ok(resp)
        })
        .await
        .unwrap();
        assert!(auth_ok.load(Ordering::SeqCst));
        let (mut sink, mut src) = ws1.split();

        // Send req, cancel, and ping
        sink.send(Message::Text(
            encode_frame(&Frame::new(FrameBody::Req {
                id: "r1".into(),
                sid: "s1".into(),
                proto: "2025-11-25".into(),
                profile: Some("default".into()),
                client: ClientRef {
                    id: "c1".into(),
                    name: None,
                },
                grant: "jws".into(),
                body: json!({ "method": "tools/call" }),
            }))
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();
        sink.send(Message::Text(
            encode_frame(&Frame::new(FrameBody::Cancel {
                id: "r2".into(),
                reason: "client_disconnected".into(),
            }))
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();
        sink.send(Message::Text(PING_FRAME_TEXT.into()))
            .await
            .unwrap();

        while let Some(Ok(msg)) = src.next().await {
            if let Message::Text(utf8) = msg {
                if utf8.as_str() == PONG_FRAME_TEXT {
                    pong_flag.store(true, Ordering::SeqCst);
                }
                if let Ok(f) = parse_frame(utf8.as_str()) {
                    match f.body {
                        FrameBody::Catalog { .. } => cat_flag.store(true, Ordering::SeqCst),
                        FrameBody::Evt { .. } => evt_flag.store(true, Ordering::SeqCst),
                        FrameBody::Res { .. } => res_flag.store(true, Ordering::SeqCst),
                        _ => {}
                    }
                }
                if cat_flag.load(Ordering::SeqCst)
                    && evt_flag.load(Ordering::SeqCst)
                    && res_flag.load(Ordering::SeqCst)
                    && pong_flag.load(Ordering::SeqCst)
                {
                    break;
                }
            }
        }

        // Send bye with short retry_after_ms and wait for reconnect (connection 2)
        sink.send(Message::Text(
            encode_frame(&Frame::new(FrameBody::Bye {
                reason: "restart".into(),
                retry_after_ms: Some(50),
            }))
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();
        let (stream2, _) = listener.accept().await.unwrap();
        let _ws2 = accept_hdr_async(stream2, |_: &Request, resp: Response| Ok(resp))
            .await
            .unwrap();
    });

    let mut cfg = TunnelConfig::new(relay_url, device_id);
    cfg.initial_backoff_ms = 50;
    cfg.max_backoff_ms = 200;
    cfg.ping_interval = Duration::from_secs(60);

    let handle = start_tunnel(cfg, Arc::clone(&handler) as Arc<dyn TunnelHandler>);
    tokio::time::timeout(Duration::from_secs(5), conn_rx)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();

    // Allow reconnect callback & cancel handler to finish
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(handler.connections.load(Ordering::SeqCst) >= 2);
    assert_eq!(
        *handler.cancelled.lock().await,
        vec![("r2".to_string(), "client_disconnected".to_string())]
    );
    assert!(matches!(
        handle.state(),
        TunnelState::Connected | TunnelState::Reconnecting { .. }
    ));

    let state_rx = handle.subscribe_state();
    handle.shutdown().await;
    assert_eq!(*state_rx.borrow(), TunnelState::Disconnected);
}
