use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use ulid::Ulid;
use yadori_mcp::{AppErrorCode, CallDispatchError, McpBackend, McpDispatcher, SessionInfo};
use yadori_proto::{
    Frame, FrameBody, GRANT_DEFAULT_TTL_SECS, GrantClaims, sign_grant_jws, verify_grant_jws,
};
use yadori_store::{GrantRecord, NewAuditEntry};
use yadori_tunnel::{
    ApnsEnvironment, BoxFuture, TunnelConfig, TunnelHandle, TunnelHandler, TunnelSender,
    TunnelState, register_device, relay_origin, start_tunnel, update_apns_push_token,
    update_push_token,
};

use crate::{ConsentRequest, CoreError, CoreEvent, YadoriCore, now_unix_secs};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceMeta {
    pub device_id: String,
    pub relay_url: String,
}

pub(crate) struct ActiveTunnel {
    pub handle: TunnelHandle,
    pub list_changed_task: JoinHandle<()>,
}

pub(crate) fn device_meta_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("device.json")
}

pub(crate) fn load_device_meta(data_dir: &std::path::Path) -> Option<DeviceMeta> {
    let raw = std::fs::read_to_string(device_meta_path(data_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub(crate) fn save_device_meta(
    data_dir: &std::path::Path,
    meta: &DeviceMeta,
) -> Result<(), CoreError> {
    let path = device_meta_path(data_dir);
    let content =
        serde_json::to_string_pretty(meta).map_err(|e| CoreError::Invalid(e.to_string()))?;
    std::fs::write(path, content)?;
    Ok(())
}

impl YadoriCore {
    pub fn device_id(&self) -> Option<String> {
        self.device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|m| m.device_id.clone())
    }

    pub fn relay_url(&self) -> Option<String> {
        self.device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|m| m.relay_url.clone())
    }

    /// Sets device metadata directly (used by unit tests or pre-provisioned installs).
    pub fn set_device_meta(&self, device_id: String, relay_url: String) -> Result<(), CoreError> {
        let meta = DeviceMeta {
            device_id,
            relay_url,
        };
        save_device_meta(&self.config.data_dir, &meta)?;
        *self.device_meta.lock().unwrap_or_else(|e| e.into_inner()) = Some(meta);
        Ok(())
    }

    pub fn endpoint_url(&self, profile_slug: &str) -> Result<String, CoreError> {
        let meta = self
            .device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| CoreError::Invalid("device is not registered with a relay".into()))?;
        let origin =
            relay_origin(&meta.relay_url).map_err(|e| CoreError::Invalid(e.to_string()))?;
        Ok(format!(
            "{origin}/d/{}/p/{profile_slug}/mcp",
            meta.device_id
        ))
    }

    pub fn set_frame_recorder(&self, path: PathBuf, record_bodies: bool) -> Result<(), CoreError> {
        let recorder = crate::recorder::FrameRecorder::open(&path, record_bodies)?;
        *self
            .frame_recorder
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(recorder));
        Ok(())
    }

    pub async fn ensure_device_registered(
        &self,
        relay_url: &str,
        fcm_token: Option<&str>,
        app_version: &str,
    ) -> Result<String, CoreError> {
        let normalized = relay_origin(relay_url).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let existing = self
            .device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(meta) = existing
            && meta.relay_url == normalized
        {
            if let Some(tok) = fcm_token {
                let platform = Arc::clone(&self.shared.platform);
                let _ =
                    update_push_token(&normalized, &meta.device_id, tok, now_unix_secs(), |d| {
                        platform.sign(d)
                    })
                    .await;
            }
            return Ok(meta.device_id);
        }

        let pubkey = self.shared.platform.device_public_key();
        let device_id = register_device(&normalized, &pubkey, fcm_token, app_version)
            .await
            .map_err(|e| CoreError::Platform(e.to_string()))?;
        let meta = DeviceMeta {
            device_id: device_id.clone(),
            relay_url: normalized,
        };
        save_device_meta(&self.config.data_dir, &meta)?;
        *self.device_meta.lock().unwrap_or_else(|e| e.into_inner()) = Some(meta);
        Ok(device_id)
    }

    pub async fn update_fcm_token(&self, fcm_token: &str) -> Result<(), CoreError> {
        let meta = self
            .device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| CoreError::Invalid("device is not registered".into()))?;
        let platform = Arc::clone(&self.shared.platform);
        update_push_token(
            &meta.relay_url,
            &meta.device_id,
            fcm_token,
            now_unix_secs(),
            |d| platform.sign(d),
        )
        .await
        .map_err(|e| CoreError::Platform(e.to_string()))
    }

    pub async fn update_apns_token(
        &self,
        apns_token: &str,
        sandbox: bool,
    ) -> Result<(), CoreError> {
        let meta = self
            .device_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| CoreError::Invalid("device is not registered".into()))?;
        let environment = if sandbox {
            ApnsEnvironment::Sandbox
        } else {
            ApnsEnvironment::Production
        };
        let platform = Arc::clone(&self.shared.platform);
        update_apns_push_token(
            &meta.relay_url,
            &meta.device_id,
            apns_token,
            environment,
            now_unix_secs(),
            |d| platform.sign(d),
        )
        .await
        .map_err(|e| CoreError::Platform(e.to_string()))
    }

    /// Verifies a device-signed grant JWS on EVERY forwarded request (§7.8).
    /// This check is authoritative on the device even if the relay skips verification.
    pub fn verify_forwarded_grant(
        &self,
        grant_jws: &str,
        client_id: &str,
        expected_profile: Option<&str>,
        request_id: &str,
    ) -> Result<GrantClaims, CallDispatchError> {
        let now = now_unix_secs();
        let fail = |reason: &str| {
            self.record_audit(NewAuditEntry {
                ts: now,
                request_id: request_id.to_string(),
                client_id: Some(client_id.to_string()),
                profile_id: expected_profile.map(str::to_string),
                decision: "deny".into(),
                reason: Some(reason.to_string()),
                status: Some("grant_invalid".into()),
                ..Default::default()
            });
            CallDispatchError::app(
                AppErrorCode::GrantInvalid,
                format!("grant invalid: {reason}"),
            )
        };

        let Some(expected_iss) = self.device_id() else {
            return Err(fail("device_not_registered"));
        };
        let pubkey = self.shared.platform.device_public_key();
        let claims = match verify_grant_jws(grant_jws, &pubkey, &expected_iss, now) {
            Ok(c) => c,
            Err(err) => return Err(fail(&err.to_string())),
        };
        if claims.cid != client_id {
            return Err(fail("client_id_mismatch"));
        }
        let target_profile = expected_profile.unwrap_or(&claims.prof);
        let resolved_profile_id = self
            .resolve_profile_id(target_profile)
            .unwrap_or_else(|_| target_profile.to_string());
        let claims_profile_id = self
            .resolve_profile_id(&claims.prof)
            .unwrap_or_else(|_| claims.prof.clone());
        if claims_profile_id != resolved_profile_id {
            return Err(fail("profile_mismatch"));
        }

        let stored = self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_grant(&claims.gid)
            .map_err(|e| fail(&format!("store_error: {e}")))?;
        let Some(record) = stored else {
            return Err(fail("grant_not_found"));
        };
        if record.revoked_at.is_some() {
            return Err(fail("grant_revoked"));
        }
        if record.expires_at <= now {
            return Err(fail("grant_expired"));
        }
        if record.client_id != client_id {
            return Err(fail("stored_client_mismatch"));
        }
        let stored_profile_id = self
            .resolve_profile_id(&record.profile_id)
            .unwrap_or_else(|_| record.profile_id.clone());
        if stored_profile_id != resolved_profile_id {
            return Err(fail("stored_profile_mismatch"));
        }
        Ok(claims)
    }

    pub async fn connect_tunnel(self: &Arc<Self>, relay_url: &str) -> Result<String, CoreError> {
        let _op_guard = self.tunnel_op_lock.lock().await;
        self.disconnect_tunnel_locked().await;
        let device_id = self
            .ensure_device_registered(relay_url, None, env!("CARGO_PKG_VERSION"))
            .await?;
        let origin = relay_origin(relay_url).map_err(|e| CoreError::Invalid(e.to_string()))?;

        let dispatcher = Arc::new(McpDispatcher::new(Arc::clone(self) as Arc<dyn McpBackend>));
        let handler = Arc::new(CoreTunnelHandler {
            core: Arc::clone(self),
            dispatcher,
        });
        let handle = start_tunnel(TunnelConfig::new(origin, device_id.clone()), handler);
        let sender = handle.sender();
        let mut rx = self.shared.list_changed_tx.subscribe();
        let core_weak = Arc::downgrade(self);
        let list_changed_task = tokio::spawn(async move {
            while let Ok(target) = rx.recv().await {
                let Some(core) = core_weak.upgrade() else {
                    break;
                };
                core.push_catalogs_and_notify(&sender, &target).await;
            }
        });

        *self.active_tunnel.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveTunnel {
            handle,
            list_changed_task,
        });
        Ok(device_id)
    }

    pub async fn disconnect_tunnel(&self) {
        let _op_guard = self.tunnel_op_lock.lock().await;
        self.disconnect_tunnel_locked().await;
    }

    async fn disconnect_tunnel_locked(&self) {
        let prev = self
            .active_tunnel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(active) = prev {
            active.list_changed_task.abort();
            active.handle.shutdown().await;
        }
    }

    pub fn trigger_reconnect(&self) {
        if let Some(active) = self
            .active_tunnel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            active.handle.trigger_reconnect();
        }
    }

    pub fn tunnel_state(&self) -> TunnelState {
        self.active_tunnel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map_or(TunnelState::Disconnected, |a| a.handle.state())
    }

    pub(crate) fn active_tunnel_sender(&self) -> Option<TunnelSender> {
        self.active_tunnel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|a| a.handle.sender())
    }

    pub(crate) async fn push_all_catalogs(&self, sender: &TunnelSender) {
        let Ok(profiles) = self.list_profiles() else {
            return;
        };
        for p in profiles {
            if let Ok(catalog) = self.build_profile_catalog(&p.slug) {
                let tools = catalog
                    .tools
                    .into_iter()
                    .filter_map(|t| serde_json::to_value(t).ok())
                    .collect();
                let frame = Frame::new(FrameBody::Catalog {
                    profile: p.slug,
                    etag: catalog.etag,
                    tools,
                });
                self.record_frame("out", &frame);
                let _ = sender.send(frame).await;
            }
        }
    }

    pub(crate) async fn push_catalogs_and_notify(&self, sender: &TunnelSender, target: &str) {
        let Ok(profiles) = self.list_profiles() else {
            return;
        };
        for p in profiles {
            if target != "*" && target != p.slug && target != p.id {
                continue;
            }
            if let Ok(catalog) = self.build_profile_catalog(&p.slug) {
                let tools = catalog
                    .tools
                    .into_iter()
                    .filter_map(|t| serde_json::to_value(t).ok())
                    .collect();
                let cat_frame = Frame::new(FrameBody::Catalog {
                    profile: p.slug.clone(),
                    etag: catalog.etag,
                    tools,
                });
                self.record_frame("out", &cat_frame);
                let _ = sender.send(cat_frame).await;

                let notify_frame = Frame::new(FrameBody::Notify {
                    profile: p.slug,
                    body: json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/tools/list_changed"
                    }),
                });
                self.record_frame("out", &notify_frame);
                let _ = sender.send(notify_frame).await;
            }
        }
    }

    pub(crate) fn record_frame(&self, dir: &str, frame: &Frame) {
        let rec = self
            .frame_recorder
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(r) = rec {
            r.record(dir, frame);
        }
    }

    pub(crate) async fn handle_consent_frame(&self, frame: Frame) -> Option<Frame> {
        let FrameBody::ConsentReq {
            cid,
            client,
            profile,
            scopes,
            match_code,
            expires_at,
        } = frame.body
        else {
            return None;
        };
        let now = now_unix_secs();
        if expires_at <= now {
            return Some(Frame::new(FrameBody::ConsentRes {
                cid,
                approved: false,
                grant: None,
            }));
        }

        let (tx, rx) = oneshot::channel();
        self.shared
            .pending_consents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cid.clone(), tx);

        self.shared.platform.request_consent(ConsentRequest {
            id: cid.clone(),
            client_id: client.id.clone(),
            client_name: client.name.clone(),
            redirect_host: client.redirect_host,
            profile_slug: profile.clone(),
            scopes: scopes.clone(),
            match_code,
            expires_at,
        });

        let wait_secs = (expires_at - now).clamp(1, 300) as u64;
        let approved = matches!(
            tokio::time::timeout(Duration::from_secs(wait_secs), rx).await,
            Ok(Ok(true))
        );
        self.shared
            .pending_consents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&cid);

        if !approved {
            return Some(Frame::new(FrameBody::ConsentRes {
                cid,
                approved: false,
                grant: None,
            }));
        }

        let Some(device_id) = self.device_id() else {
            return Some(Frame::new(FrameBody::ConsentRes {
                cid,
                approved: false,
                grant: None,
            }));
        };
        let profile_id = self
            .resolve_profile_id(&profile)
            .unwrap_or_else(|_| profile.clone());
        let grant_id = format!("g_{}", Ulid::generate());
        let iat = now_unix_secs();
        let exp = iat.saturating_add(GRANT_DEFAULT_TTL_SECS);
        let rec = GrantRecord {
            id: grant_id.clone(),
            client_id: client.id.clone(),
            client_name: client.name,
            profile_id,
            scopes: scopes.clone(),
            created_at: iat,
            expires_at: exp,
            revoked_at: None,
        };
        if self
            .shared
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upsert_grant(&rec)
            .is_err()
        {
            return Some(Frame::new(FrameBody::ConsentRes {
                cid,
                approved: false,
                grant: None,
            }));
        }

        let claims = GrantClaims {
            iss: device_id,
            gid: grant_id,
            cid: client.id,
            prof: profile,
            scp: scopes,
            iat,
            exp,
        };
        let platform = Arc::clone(&self.shared.platform);
        let grant_jws = sign_grant_jws(&claims, |d| platform.sign(d)).ok();
        Some(Frame::new(FrameBody::ConsentRes {
            cid,
            approved: grant_jws.is_some(),
            grant: grant_jws,
        }))
    }
}

struct CoreTunnelHandler {
    core: Arc<YadoriCore>,
    dispatcher: Arc<McpDispatcher>,
}

impl TunnelHandler for CoreTunnelHandler {
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        self.core.shared.platform.sign(data)
    }

    fn on_connected(&self, sender: TunnelSender) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.core.push_all_catalogs(&sender).await;
        })
    }

    fn on_state_change(&self, state: TunnelState) {
        self.core
            .shared
            .platform
            .on_event(CoreEvent::TunnelStateChanged {
                state: format!("{state:?}"),
            });
    }

    fn on_inbound_frame(&self, frame: &Frame) {
        self.core.record_frame("in", frame);
    }

    fn on_outbound_frame(&self, frame: &Frame) {
        self.core.record_frame("out", frame);
    }

    fn on_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let FrameBody::Req {
                id,
                profile,
                client,
                grant,
                body,
                ..
            } = req.body
            else {
                return;
            };

            let claims =
                match self
                    .core
                    .verify_forwarded_grant(&grant, &client.id, profile.as_deref(), &id)
                {
                    Ok(c) => c,
                    Err(CallDispatchError::App { code, message }) => {
                        let err_body = yadori_mcp::jsonrpc_result(
                            body.get("id").cloned().unwrap_or(serde_json::Value::Null),
                            yadori_mcp::tool_error_result(code, message),
                        );
                        let _ = sender
                            .send(Frame::new(FrameBody::Res { id, body: err_body }))
                            .await;
                        return;
                    }
                    Err(CallDispatchError::UnknownTool(name)) => {
                        let err_body = yadori_mcp::jsonrpc_error(
                            body.get("id").cloned().unwrap_or(serde_json::Value::Null),
                            yadori_mcp::JSONRPC_INVALID_PARAMS,
                            format!("unknown tool: {name}"),
                            None,
                        );
                        let _ = sender
                            .send(Frame::new(FrameBody::Res { id, body: err_body }))
                            .await;
                        return;
                    }
                };

            let (prog_tx, mut prog_rx) = tokio::sync::mpsc::channel(32);
            let evt_sender = sender.clone();
            let evt_id = id.clone();
            let evt_core = Arc::clone(&self.core);
            let evt_task = tokio::spawn(async move {
                while let Some(evt_body) = prog_rx.recv().await {
                    let frame = Frame::new(FrameBody::Evt {
                        id: evt_id.clone(),
                        body: evt_body,
                    });
                    evt_core.record_frame("out", &frame);
                    if evt_sender.send(frame).await.is_err() {
                        break;
                    }
                }
            });

            let session = SessionInfo {
                client_id: claims.cid,
                grant_id: claims.gid,
                profile: claims.prof,
                locale: "en".into(),
            };
            let res_opt = self
                .dispatcher
                .handle_message_with_request_id(&body, &session, Some(id.clone()), Some(prog_tx))
                .await;
            let _ = evt_task.await;

            if let Some(res_body) = res_opt {
                let frame = Frame::new(FrameBody::Res { id, body: res_body });
                self.core.record_frame("out", &frame);
                let _ = sender.send(frame).await;
            }
        })
    }

    fn on_cancel(&self, id: String, _reason: String) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.dispatcher.cancel_request(&id);
        })
    }

    fn on_consent_request(&self, req: Frame, sender: TunnelSender) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(res) = self.core.handle_consent_frame(req).await {
                self.core.record_frame("out", &res);
                let _ = sender.send(res).await;
            }
        })
    }
}
