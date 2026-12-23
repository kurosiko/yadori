//! Reusable token-fallback and secret-redaction helpers for Yadori plugins.
//!
//! Host `secrets` are already encrypted at rest via `Platform::seal`/`open`
//! (Android Keystore AES-256-GCM / StrongBox on Android). This module lets any
//! plugin try a stored access token first and fall back once to re-authenticating
//! with stored fallback credentials without persisting credentials in plugin KV.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthFailureKind {
    NotAuth,
    TokenRejected,
    PreDispatchTokenRejected,
}

#[derive(Debug, Clone, Default)]
pub struct TokenCredentials {
    pub token: Option<String>,
    pub has_fallback: bool,
}

impl TokenCredentials {
    pub fn new(token: Option<String>, has_fallback: bool) -> Self {
        Self {
            token,
            has_fallback,
        }
    }

    pub fn static_token(&self) -> Option<&str> {
        self.token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    #[cfg(target_arch = "wasm32")]
    pub fn from_host_secrets(token_key: &str, required_fallback_keys: &[&str]) -> Self {
        let token = crate::secrets::get(token_key);
        let has_fallback = !required_fallback_keys.is_empty()
            && required_fallback_keys.iter().all(|key| {
                crate::secrets::get(key)
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty())
            });
        Self::new(token, has_fallback)
    }
}

/// Executes `call` with `creds.static_token()` when present, falling back to
/// `relogin()` at most once when authentication fails and fallback credentials
/// are configured.
///
/// For non-read-only (`read_only == false`) operations, retries occur strictly
/// on `AuthFailureKind::PreDispatchTokenRejected` so activity-level failures
/// never double-submit non-idempotent writes.
pub fn call_with_token_recovery<T, E, FCall, FClassify, FRelogin>(
    creds: &TokenCredentials,
    read_only: bool,
    mut call: FCall,
    classify: FClassify,
    relogin: FRelogin,
) -> Result<T, E>
where
    FCall: FnMut(&str) -> Result<T, E>,
    FClassify: Fn(&E) -> AuthFailureKind,
    FRelogin: FnOnce() -> Result<String, E>,
{
    if let Some(static_tok) = creds.static_token() {
        match call(static_tok) {
            Ok(val) => Ok(val),
            Err(err) => {
                let kind = classify(&err);
                let can_retry = if read_only {
                    matches!(
                        kind,
                        AuthFailureKind::TokenRejected | AuthFailureKind::PreDispatchTokenRejected
                    )
                } else {
                    kind == AuthFailureKind::PreDispatchTokenRejected
                };
                if can_retry && creds.has_fallback {
                    let fresh_tok = relogin()?;
                    let trimmed = fresh_tok.trim();
                    if trimmed.is_empty() || trimmed == static_tok {
                        return Err(err);
                    }
                    call(trimmed)
                } else {
                    Err(err)
                }
            }
        }
    } else {
        let fresh_tok = relogin()?;
        call(fresh_tok.trim())
    }
}

pub fn redact_secrets(message: &str, secrets: &[&str]) -> String {
    let mut out = message.to_string();
    for secret in secrets {
        if !secret.is_empty() && out.contains(secret) {
            out = out.replace(secret, "[REDACTED]");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{AuthFailureKind, TokenCredentials, call_with_token_recovery, redact_secrets};

    #[test]
    fn read_only_retries_once_on_token_rejected() {
        let creds = TokenCredentials::new(Some("stale".into()), true);
        let calls = Cell::new(0);
        let relogins = Cell::new(0);

        let res = call_with_token_recovery(
            &creds,
            true,
            |tok| {
                calls.set(calls.get() + 1);
                if tok == "stale" {
                    Err(AuthFailureKind::TokenRejected)
                } else {
                    assert_eq!(tok, "fresh");
                    Ok("ok")
                }
            },
            |e| *e,
            || {
                relogins.set(relogins.get() + 1);
                Ok("fresh".into())
            },
        );
        assert_eq!(res, Ok("ok"));
        assert_eq!(calls.get(), 2);
        assert_eq!(relogins.get(), 1);
    }

    #[test]
    fn write_retries_only_on_pre_dispatch_rejection() {
        let creds = TokenCredentials::new(Some("stale".into()), true);
        let relogins = Cell::new(0);
        let calls = Cell::new(0);

        let res = call_with_token_recovery(
            &creds,
            false,
            |tok| {
                calls.set(calls.get() + 1);
                if tok == "stale" {
                    Err(AuthFailureKind::PreDispatchTokenRejected)
                } else {
                    Ok("submitted")
                }
            },
            |e| *e,
            || {
                relogins.set(relogins.get() + 1);
                Ok("fresh".into())
            },
        );
        assert_eq!(res, Ok("submitted"));
        assert_eq!(calls.get(), 2);
        assert_eq!(relogins.get(), 1);

        let relogins_non_pre = Cell::new(0);
        let calls_non_pre = Cell::new(0);
        let err: Result<&str, AuthFailureKind> = call_with_token_recovery(
            &creds,
            false,
            |_| {
                calls_non_pre.set(calls_non_pre.get() + 1);
                Err(AuthFailureKind::TokenRejected)
            },
            |e| *e,
            || {
                relogins_non_pre.set(relogins_non_pre.get() + 1);
                Ok("fresh".into())
            },
        );
        assert_eq!(err, Err(AuthFailureKind::TokenRejected));
        assert_eq!(calls_non_pre.get(), 1);
        assert_eq!(relogins_non_pre.get(), 0);

        let relogins_other = Cell::new(0);
        let err2: Result<&str, AuthFailureKind> = call_with_token_recovery(
            &creds,
            true,
            |_| Err(AuthFailureKind::NotAuth),
            |e| *e,
            || {
                relogins_other.set(relogins_other.get() + 1);
                Ok("fresh".into())
            },
        );
        assert_eq!(err2, Err(AuthFailureKind::NotAuth));
        assert_eq!(relogins_other.get(), 0);
    }

    #[test]
    fn no_retry_without_fallback_or_when_same_or_empty_token_returned() {
        let no_fb = TokenCredentials::new(Some("stale".into()), false);
        let relogins = Cell::new(0);
        let err: Result<(), AuthFailureKind> = call_with_token_recovery(
            &no_fb,
            true,
            |_| Err(AuthFailureKind::TokenRejected),
            |e| *e,
            || {
                relogins.set(relogins.get() + 1);
                Ok("fresh".into())
            },
        );
        assert_eq!(err, Err(AuthFailureKind::TokenRejected));
        assert_eq!(relogins.get(), 0);

        for returned in ["stale", "   "] {
            let with_fb = TokenCredentials::new(Some("stale".into()), true);
            let calls = Cell::new(0);
            let err: Result<(), AuthFailureKind> = call_with_token_recovery(
                &with_fb,
                true,
                |_| {
                    calls.set(calls.get() + 1);
                    Err(AuthFailureKind::TokenRejected)
                },
                |e| *e,
                || Ok(returned.into()),
            );
            assert_eq!(err, Err(AuthFailureKind::TokenRejected));
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn missing_static_token_relogins_then_calls_once() {
        let creds = TokenCredentials::new(None, true);
        let calls = Cell::new(0);
        let res: Result<&str, ()> = call_with_token_recovery(
            &creds,
            true,
            |tok| {
                calls.set(calls.get() + 1);
                assert_eq!(tok, "fresh");
                Ok("done")
            },
            |_| AuthFailureKind::NotAuth,
            || Ok("  fresh  ".into()),
        );
        assert_eq!(res, Ok("done"));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn redact_secrets_masks_multiple_values() {
        let out = redact_secrets("err tokA and pwB", &["tokA", "", "pwB"]);
        assert_eq!(out, "err [REDACTED] and [REDACTED]");
    }
}
