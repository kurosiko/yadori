mod rate_limit;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use rate_limit::{DEFAULT_RATE_LIMIT_MAX, DEFAULT_RATE_LIMIT_WINDOW_SECS, RateLimiter};

pub type Timestamp = i64;

pub const MAX_ALLOW_UNTIL_SECS: i64 = 86_400;
pub const DEFAULT_ASK_TIMEOUT_SECS: u64 = 45;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("allow-until duration {0}s must be between 1 and {MAX_ALLOW_UNTIL_SECS}s")]
    InvalidAllowUntilDuration(i64),
    #[error("timestamp overflow computing allow-until expiry")]
    TimestampOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GrantScope {
    #[serde(rename = "tools:read")]
    ToolsRead,
    #[serde(rename = "tools:write")]
    ToolsWrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantState {
    pub id: String,
    pub client_id: String,
    pub profile_id: String,
    pub scopes: BTreeSet<GrantScope>,
    pub expires_at: Timestamp,
    pub revoked: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolAnnotations {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ToolKey {
    pub plugin_id: String,
    pub tool: String,
}

impl ToolKey {
    pub fn new(plugin_id: impl Into<String>, tool: impl Into<String>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            tool: tool.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FallbackPolicy {
    #[default]
    Ask,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyRule {
    Allow,
    Ask,
    Deny,
    AllowUntil {
        expires_at: Timestamp,
        #[serde(default)]
        fallback: FallbackPolicy,
    },
}

impl PolicyRule {
    pub fn allow_until(
        now: Timestamp,
        duration_secs: i64,
        fallback: FallbackPolicy,
    ) -> Result<Self, PolicyError> {
        if !(1..=MAX_ALLOW_UNTIL_SECS).contains(&duration_secs) {
            return Err(PolicyError::InvalidAllowUntilDuration(duration_secs));
        }
        let expires_at = now
            .checked_add(duration_secs)
            .ok_or(PolicyError::TimestampOverflow)?;
        Ok(Self::AllowUntil {
            expires_at,
            fallback,
        })
    }

    fn resolve(self, now: Timestamp) -> (ResolvedRule, bool) {
        match self {
            Self::Allow => (ResolvedRule::Allow, false),
            Self::Ask => (ResolvedRule::Ask, false),
            Self::Deny => (ResolvedRule::Deny, false),
            Self::AllowUntil {
                expires_at,
                fallback,
            } => {
                if now < expires_at {
                    (ResolvedRule::Allow, false)
                } else {
                    let rule = match fallback {
                        FallbackPolicy::Ask => ResolvedRule::Ask,
                        FallbackPolicy::Deny => ResolvedRule::Deny,
                    };
                    (rule, true)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedRule {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionInput {
    pub client_id: String,
    pub grant_id: String,
    pub profile_id: String,
    pub plugin_id: String,
    pub tool: String,
    pub annotations: ToolAnnotations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyState {
    pub grants: BTreeMap<String, GrantState>,
    pub enabled_plugins: BTreeSet<String>,
    pub profile_plugins: BTreeMap<String, BTreeSet<String>>,
    pub client_overrides: BTreeMap<(String, ToolKey), PolicyRule>,
    pub profile_overrides: BTreeMap<(String, ToolKey), PolicyRule>,
    pub user_policies: BTreeMap<ToolKey, PolicyRule>,
    pub manifest_defaults: BTreeMap<ToolKey, PolicyRule>,
    pub ask_timeout: Duration,
}

impl Default for PolicyState {
    fn default() -> Self {
        Self {
            grants: BTreeMap::new(),
            enabled_plugins: BTreeSet::new(),
            profile_plugins: BTreeMap::new(),
            client_overrides: BTreeMap::new(),
            profile_overrides: BTreeMap::new(),
            user_policies: BTreeMap::new(),
            manifest_defaults: BTreeMap::new(),
            ask_timeout: Duration::from_secs(DEFAULT_ASK_TIMEOUT_SECS),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    GrantMissing,
    GrantRevoked,
    GrantExpired,
    GrantMismatch,
    PluginDisabled,
    NotInProfile,
    ScopeMissing,
    ClientDenied,
    ProfileDenied,
    UserDenied,
    ManifestDenied,
    ClientAllowed,
    ProfileAllowed,
    UserAllowed,
    ManifestAllowed,
    ClientAsk,
    ProfileAsk,
    UserAsk,
    ManifestAsk,
    WriteRequiresAsk,
    AllowUntilExpired,
    DefaultFallback,
    RateLimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow { reason: Reason },
    Ask { reason: Reason, timeout: Duration },
    Deny { reason: Reason },
}

/// Evaluates whether a tool call is allowed, needs confirmation, or is denied.
///
/// Pure function with no I/O. Invariant: **deny always wins** across all layers.
pub fn decide(input: &DecisionInput, state: &PolicyState, now: Timestamp) -> Decision {
    // 1. Grant validity
    let Some(grant) = state.grants.get(&input.grant_id) else {
        return Decision::Deny {
            reason: Reason::GrantMissing,
        };
    };
    if grant.revoked {
        return Decision::Deny {
            reason: Reason::GrantRevoked,
        };
    }
    if now >= grant.expires_at {
        return Decision::Deny {
            reason: Reason::GrantExpired,
        };
    }
    if grant.client_id != input.client_id || grant.profile_id != input.profile_id {
        return Decision::Deny {
            reason: Reason::GrantMismatch,
        };
    }

    // 2. Plugin enabled and assigned to profile
    if !state.enabled_plugins.contains(&input.plugin_id) {
        return Decision::Deny {
            reason: Reason::PluginDisabled,
        };
    }
    let in_profile = state
        .profile_plugins
        .get(&input.profile_id)
        .is_some_and(|set| set.contains(&input.plugin_id));
    if !in_profile {
        return Decision::Deny {
            reason: Reason::NotInProfile,
        };
    }

    // 3. Grant scope check
    let needed_scope = if input.annotations.read_only {
        GrantScope::ToolsRead
    } else {
        GrantScope::ToolsWrite
    };
    if !grant.scopes.contains(&needed_scope) {
        return Decision::Deny {
            reason: Reason::ScopeMissing,
        };
    }

    let key = ToolKey::new(&input.plugin_id, &input.tool);
    let client = state
        .client_overrides
        .get(&(input.client_id.clone(), key.clone()))
        .copied()
        .map(|r| r.resolve(now));
    let profile = state
        .profile_overrides
        .get(&(input.profile_id.clone(), key.clone()))
        .copied()
        .map(|r| r.resolve(now));
    let user = state
        .user_policies
        .get(&key)
        .copied()
        .map(|r| r.resolve(now));
    let manifest = state
        .manifest_defaults
        .get(&key)
        .copied()
        .map(|r| r.resolve(now));

    // Deny always wins across layers 4–7.
    if let Some((ResolvedRule::Deny, _)) = client {
        return Decision::Deny {
            reason: Reason::ClientDenied,
        };
    }
    if let Some((ResolvedRule::Deny, _)) = profile {
        return Decision::Deny {
            reason: Reason::ProfileDenied,
        };
    }
    if let Some((ResolvedRule::Deny, _)) = user {
        return Decision::Deny {
            reason: Reason::UserDenied,
        };
    }
    if let Some((ResolvedRule::Deny, _)) = manifest {
        return Decision::Deny {
            reason: Reason::ManifestDenied,
        };
    }

    // 4. Client override
    if let Some((rule, expired)) = client {
        return match rule {
            ResolvedRule::Allow => Decision::Allow {
                reason: Reason::ClientAllowed,
            },
            ResolvedRule::Ask => Decision::Ask {
                reason: if expired {
                    Reason::AllowUntilExpired
                } else {
                    Reason::ClientAsk
                },
                timeout: state.ask_timeout,
            },
            ResolvedRule::Deny => unreachable!("deny handled above"),
        };
    }

    // 5. Profile override
    if let Some((rule, expired)) = profile {
        return match rule {
            ResolvedRule::Allow => Decision::Allow {
                reason: Reason::ProfileAllowed,
            },
            ResolvedRule::Ask => Decision::Ask {
                reason: if expired {
                    Reason::AllowUntilExpired
                } else {
                    Reason::ProfileAsk
                },
                timeout: state.ask_timeout,
            },
            ResolvedRule::Deny => unreachable!("deny handled above"),
        };
    }

    // 6. User policy
    if let Some((rule, expired)) = user {
        return match rule {
            ResolvedRule::Allow => Decision::Allow {
                reason: Reason::UserAllowed,
            },
            ResolvedRule::Ask => Decision::Ask {
                reason: if expired {
                    Reason::AllowUntilExpired
                } else {
                    Reason::UserAsk
                },
                timeout: state.ask_timeout,
            },
            ResolvedRule::Deny => unreachable!("deny handled above"),
        };
    }

    // 7. Manifest default (write tools cannot be auto-allowed by manifest alone)
    if let Some((rule, expired)) = manifest {
        return match rule {
            ResolvedRule::Allow if input.annotations.read_only => Decision::Allow {
                reason: Reason::ManifestAllowed,
            },
            ResolvedRule::Allow => Decision::Ask {
                reason: Reason::WriteRequiresAsk,
                timeout: state.ask_timeout,
            },
            ResolvedRule::Ask => Decision::Ask {
                reason: if expired {
                    Reason::AllowUntilExpired
                } else {
                    Reason::ManifestAsk
                },
                timeout: state.ask_timeout,
            },
            ResolvedRule::Deny => unreachable!("deny handled above"),
        };
    }

    // 8. Default fallback
    Decision::Ask {
        reason: Reason::DefaultFallback,
        timeout: state.ask_timeout,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const NOW: Timestamp = 1_766_400_000;

    fn base_state(read_scope: bool, write_scope: bool) -> PolicyState {
        let mut scopes = BTreeSet::new();
        if read_scope {
            scopes.insert(GrantScope::ToolsRead);
        }
        if write_scope {
            scopes.insert(GrantScope::ToolsWrite);
        }
        let mut state = PolicyState::default();
        state.grants.insert(
            "g1".into(),
            GrantState {
                id: "g1".into(),
                client_id: "c1".into(),
                profile_id: "p1".into(),
                scopes,
                expires_at: NOW + 3600,
                revoked: false,
            },
        );
        state.enabled_plugins.insert("modile".into());
        state
            .profile_plugins
            .insert("p1".into(), BTreeSet::from(["modile".to_string()]));
        state
    }

    fn base_input(read_only: bool) -> DecisionInput {
        DecisionInput {
            client_id: "c1".into(),
            grant_id: "g1".into(),
            profile_id: "p1".into(),
            plugin_id: "modile".into(),
            tool: "op".into(),
            annotations: ToolAnnotations {
                read_only,
                ..Default::default()
            },
        }
    }

    struct Case {
        name: &'static str,
        read_only: bool,
        client: Option<PolicyRule>,
        profile: Option<PolicyRule>,
        user: Option<PolicyRule>,
        manifest: Option<PolicyRule>,
        expected: Decision,
    }

    #[test]
    fn table_driven_layer_and_deny_wins_matrix() {
        let t = Duration::from_secs(DEFAULT_ASK_TIMEOUT_SECS);
        let allow_active = PolicyRule::AllowUntil {
            expires_at: NOW + 1,
            fallback: FallbackPolicy::Ask,
        };
        let allow_expired_ask = PolicyRule::AllowUntil {
            expires_at: NOW,
            fallback: FallbackPolicy::Ask,
        };
        let allow_expired_deny = PolicyRule::AllowUntil {
            expires_at: NOW,
            fallback: FallbackPolicy::Deny,
        };
        let allow = PolicyRule::Allow;
        let ask = PolicyRule::Ask;
        let deny = PolicyRule::Deny;

        let cases = vec![
            // Default fallback
            Case {
                name: "read_none",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: None,
                expected: Decision::Ask {
                    reason: Reason::DefaultFallback,
                    timeout: t,
                },
            },
            Case {
                name: "write_none",
                read_only: false,
                client: None,
                profile: None,
                user: None,
                manifest: None,
                expected: Decision::Ask {
                    reason: Reason::DefaultFallback,
                    timeout: t,
                },
            },
            // Manifest defaults
            Case {
                name: "read_manifest_allow",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow),
                expected: Decision::Allow {
                    reason: Reason::ManifestAllowed,
                },
            },
            Case {
                name: "write_manifest_allow_clamped",
                read_only: false,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::WriteRequiresAsk,
                    timeout: t,
                },
            },
            Case {
                name: "read_manifest_ask",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(ask),
                expected: Decision::Ask {
                    reason: Reason::ManifestAsk,
                    timeout: t,
                },
            },
            Case {
                name: "read_manifest_deny",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "write_manifest_deny",
                read_only: false,
                client: None,
                profile: None,
                user: None,
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            // User policy
            Case {
                name: "read_user_allow",
                read_only: true,
                client: None,
                profile: None,
                user: Some(allow),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::UserAllowed,
                },
            },
            Case {
                name: "write_user_allow",
                read_only: false,
                client: None,
                profile: None,
                user: Some(allow),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::UserAllowed,
                },
            },
            Case {
                name: "read_user_ask_over_manifest_allow",
                read_only: true,
                client: None,
                profile: None,
                user: Some(ask),
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::UserAsk,
                    timeout: t,
                },
            },
            Case {
                name: "user_deny_over_manifest_allow",
                read_only: true,
                client: None,
                profile: None,
                user: Some(deny),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            Case {
                name: "user_allow_until_active",
                read_only: false,
                client: None,
                profile: None,
                user: Some(allow_active),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::UserAllowed,
                },
            },
            Case {
                name: "user_allow_until_expired_ask",
                read_only: false,
                client: None,
                profile: None,
                user: Some(allow_expired_ask),
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::AllowUntilExpired,
                    timeout: t,
                },
            },
            Case {
                name: "user_allow_until_expired_deny",
                read_only: false,
                client: None,
                profile: None,
                user: Some(allow_expired_deny),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            // Profile override
            Case {
                name: "profile_allow_over_user_ask",
                read_only: true,
                client: None,
                profile: Some(allow),
                user: Some(ask),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::ProfileAllowed,
                },
            },
            Case {
                name: "profile_ask_over_user_allow",
                read_only: true,
                client: None,
                profile: Some(ask),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::ProfileAsk,
                    timeout: t,
                },
            },
            Case {
                name: "profile_deny_over_user_allow",
                read_only: true,
                client: None,
                profile: Some(deny),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::ProfileDenied,
                },
            },
            Case {
                name: "profile_allow_until_active",
                read_only: false,
                client: None,
                profile: Some(allow_active),
                user: Some(ask),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::ProfileAllowed,
                },
            },
            Case {
                name: "profile_allow_until_expired_ask",
                read_only: false,
                client: None,
                profile: Some(allow_expired_ask),
                user: Some(allow),
                manifest: None,
                expected: Decision::Ask {
                    reason: Reason::AllowUntilExpired,
                    timeout: t,
                },
            },
            Case {
                name: "profile_allow_until_expired_deny",
                read_only: true,
                client: None,
                profile: Some(allow_expired_deny),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::ProfileDenied,
                },
            },
            // Client override
            Case {
                name: "client_allow_over_profile_ask",
                read_only: true,
                client: Some(allow),
                profile: Some(ask),
                user: Some(ask),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::ClientAllowed,
                },
            },
            Case {
                name: "client_ask_over_profile_allow",
                read_only: true,
                client: Some(ask),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::ClientAsk,
                    timeout: t,
                },
            },
            Case {
                name: "client_deny_over_all_allow",
                read_only: true,
                client: Some(deny),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::ClientDenied,
                },
            },
            Case {
                name: "client_allow_until_active",
                read_only: false,
                client: Some(allow_active),
                profile: Some(ask),
                user: Some(ask),
                manifest: Some(ask),
                expected: Decision::Allow {
                    reason: Reason::ClientAllowed,
                },
            },
            Case {
                name: "client_allow_until_expired_ask",
                read_only: false,
                client: Some(allow_expired_ask),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Ask {
                    reason: Reason::AllowUntilExpired,
                    timeout: t,
                },
            },
            Case {
                name: "client_allow_until_expired_deny",
                read_only: true,
                client: Some(allow_expired_deny),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::ClientDenied,
                },
            },
            // Deny wins across every lower layer
            Case {
                name: "client_allow_vs_profile_deny",
                read_only: true,
                client: Some(allow),
                profile: Some(deny),
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::ProfileDenied,
                },
            },
            Case {
                name: "client_allow_vs_user_deny",
                read_only: true,
                client: Some(allow),
                profile: Some(allow),
                user: Some(deny),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            Case {
                name: "client_allow_vs_manifest_deny",
                read_only: true,
                client: Some(allow),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "profile_allow_vs_user_deny",
                read_only: true,
                client: None,
                profile: Some(allow),
                user: Some(deny),
                manifest: Some(allow),
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            Case {
                name: "profile_allow_vs_manifest_deny",
                read_only: true,
                client: None,
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "user_allow_vs_manifest_deny",
                read_only: true,
                client: None,
                profile: None,
                user: Some(allow),
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "client_ask_vs_user_deny",
                read_only: true,
                client: Some(ask),
                profile: None,
                user: Some(deny),
                manifest: None,
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            Case {
                name: "client_ask_vs_manifest_deny",
                read_only: false,
                client: Some(ask),
                profile: Some(ask),
                user: Some(ask),
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "client_allow_until_active_vs_user_deny",
                read_only: false,
                client: Some(allow_active),
                profile: None,
                user: Some(deny),
                manifest: None,
                expected: Decision::Deny {
                    reason: Reason::UserDenied,
                },
            },
            Case {
                name: "client_allow_until_active_vs_manifest_deny",
                read_only: true,
                client: Some(allow_active),
                profile: None,
                user: None,
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "both_client_and_user_deny_reports_client",
                read_only: true,
                client: Some(deny),
                profile: None,
                user: Some(deny),
                manifest: None,
                expected: Decision::Deny {
                    reason: Reason::ClientDenied,
                },
            },
            Case {
                name: "both_profile_and_manifest_deny_reports_profile",
                read_only: true,
                client: None,
                profile: Some(deny),
                user: None,
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ProfileDenied,
                },
            },
            Case {
                name: "write_client_allow_no_manifest",
                read_only: false,
                client: Some(allow),
                profile: None,
                user: None,
                manifest: None,
                expected: Decision::Allow {
                    reason: Reason::ClientAllowed,
                },
            },
            Case {
                name: "write_profile_allow_over_manifest_allow",
                read_only: false,
                client: None,
                profile: Some(allow),
                user: None,
                manifest: Some(allow),
                expected: Decision::Allow {
                    reason: Reason::ProfileAllowed,
                },
            },
            Case {
                name: "write_user_allow_over_manifest_allow",
                read_only: false,
                client: None,
                profile: None,
                user: Some(allow),
                manifest: Some(allow),
                expected: Decision::Allow {
                    reason: Reason::UserAllowed,
                },
            },
            Case {
                name: "write_manifest_allow_until_active_still_clamped",
                read_only: false,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow_active),
                expected: Decision::Ask {
                    reason: Reason::WriteRequiresAsk,
                    timeout: t,
                },
            },
            Case {
                name: "read_manifest_allow_until_active",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow_active),
                expected: Decision::Allow {
                    reason: Reason::ManifestAllowed,
                },
            },
            Case {
                name: "read_manifest_allow_until_expired_ask",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow_expired_ask),
                expected: Decision::Ask {
                    reason: Reason::AllowUntilExpired,
                    timeout: t,
                },
            },
            Case {
                name: "read_manifest_allow_until_expired_deny",
                read_only: true,
                client: None,
                profile: None,
                user: None,
                manifest: Some(allow_expired_deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "write_manifest_ask",
                read_only: false,
                client: None,
                profile: None,
                user: None,
                manifest: Some(ask),
                expected: Decision::Ask {
                    reason: Reason::ManifestAsk,
                    timeout: t,
                },
            },
            Case {
                name: "profile_allow_until_active_vs_manifest_deny",
                read_only: true,
                client: None,
                profile: Some(allow_active),
                user: None,
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
            Case {
                name: "user_allow_until_active_vs_profile_deny",
                read_only: true,
                client: None,
                profile: Some(deny),
                user: Some(allow_active),
                manifest: None,
                expected: Decision::Deny {
                    reason: Reason::ProfileDenied,
                },
            },
            Case {
                name: "client_expired_ask_vs_manifest_deny",
                read_only: true,
                client: Some(allow_expired_ask),
                profile: Some(allow),
                user: Some(allow),
                manifest: Some(deny),
                expected: Decision::Deny {
                    reason: Reason::ManifestDenied,
                },
            },
        ];

        assert!(cases.len() >= 48);
        let key = ToolKey::new("modile", "op");
        for case in cases {
            let mut state = base_state(true, true);
            if let Some(r) = case.client {
                state.client_overrides.insert(("c1".into(), key.clone()), r);
            }
            if let Some(r) = case.profile {
                state
                    .profile_overrides
                    .insert(("p1".into(), key.clone()), r);
            }
            if let Some(r) = case.user {
                state.user_policies.insert(key.clone(), r);
            }
            if let Some(r) = case.manifest {
                state.manifest_defaults.insert(key.clone(), r);
            }
            let got = decide(&base_input(case.read_only), &state, NOW);
            assert_eq!(got, case.expected, "case '{}' failed", case.name);
        }
    }

    #[test]
    fn grant_plugin_profile_and_scope_checks() {
        let key = ToolKey::new("modile", "op");

        // 1. Missing grant
        let empty = PolicyState::default();
        assert_eq!(
            decide(&base_input(true), &empty, NOW),
            Decision::Deny {
                reason: Reason::GrantMissing
            }
        );

        // 2. Revoked grant
        let mut s = base_state(true, true);
        s.client_overrides
            .insert(("c1".into(), key.clone()), PolicyRule::Allow);
        s.grants.get_mut("g1").unwrap().revoked = true;
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::GrantRevoked
            }
        );

        // 3. Expired grant boundary: now == expires_at denies, now == expires_at - 1 allows
        let mut s = base_state(true, true);
        s.user_policies.insert(key.clone(), PolicyRule::Allow);
        let exp = s.grants["g1"].expires_at;
        assert_eq!(
            decide(&base_input(true), &s, exp - 1),
            Decision::Allow {
                reason: Reason::UserAllowed
            }
        );
        assert_eq!(
            decide(&base_input(true), &s, exp),
            Decision::Deny {
                reason: Reason::GrantExpired
            }
        );

        // 4. Client mismatch
        let mut s = base_state(true, true);
        s.grants.get_mut("g1").unwrap().client_id = "other".into();
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::GrantMismatch
            }
        );

        // 5. Profile mismatch
        let mut s = base_state(true, true);
        s.grants.get_mut("g1").unwrap().profile_id = "other".into();
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::GrantMismatch
            }
        );

        // 6. Plugin disabled
        let mut s = base_state(true, true);
        s.enabled_plugins.clear();
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::PluginDisabled
            }
        );

        // 7. Plugin not in profile
        let mut s = base_state(true, true);
        s.profile_plugins.get_mut("p1").unwrap().clear();
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::NotInProfile
            }
        );

        // 8. Missing read scope
        let s = base_state(false, true);
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Deny {
                reason: Reason::ScopeMissing
            }
        );

        // 9. Missing write scope
        let s = base_state(true, false);
        assert_eq!(
            decide(&base_input(false), &s, NOW),
            Decision::Deny {
                reason: Reason::ScopeMissing
            }
        );

        // 10. Different client's override does not leak
        let mut s = base_state(true, true);
        s.client_overrides
            .insert(("other_client".into(), key.clone()), PolicyRule::Allow);
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Ask {
                reason: Reason::DefaultFallback,
                timeout: Duration::from_secs(DEFAULT_ASK_TIMEOUT_SECS)
            }
        );

        // 11. Different profile's override does not leak
        let mut s = base_state(true, true);
        s.profile_overrides
            .insert(("other_profile".into(), key), PolicyRule::Allow);
        assert_eq!(
            decide(&base_input(true), &s, NOW),
            Decision::Ask {
                reason: Reason::DefaultFallback,
                timeout: Duration::from_secs(DEFAULT_ASK_TIMEOUT_SECS)
            }
        );
    }

    #[test]
    fn allow_until_enforces_24h_cap() {
        assert!(PolicyRule::allow_until(NOW, 0, FallbackPolicy::Ask).is_err());
        assert!(PolicyRule::allow_until(NOW, -1, FallbackPolicy::Ask).is_err());
        assert!(PolicyRule::allow_until(NOW, 86_401, FallbackPolicy::Ask).is_err());
        let ok = PolicyRule::allow_until(NOW, 86_400, FallbackPolicy::Deny).unwrap();
        assert_eq!(
            ok,
            PolicyRule::AllowUntil {
                expires_at: NOW + 86_400,
                fallback: FallbackPolicy::Deny
            }
        );
        assert!(PolicyRule::allow_until(i64::MAX, 1, FallbackPolicy::Ask).is_err());
    }

    #[test]
    fn rate_limiter_sliding_window_and_isolation() {
        let mut rl = RateLimiter::new(2, 60);
        assert!(rl.check_and_record("c1", "modile", "list", 100).is_ok());
        assert!(rl.check_and_record("c1", "modile", "list", 110).is_ok());
        assert_eq!(
            rl.check_and_record("c1", "modile", "list", 120),
            Err(Reason::RateLimited)
        );
        assert_eq!(rl.remaining("c1", "modile", "list", 120), 0);
        // Different client / tool unaffected
        assert!(rl.check_and_record("c2", "modile", "list", 120).is_ok());
        assert!(rl.check_and_record("c1", "modile", "other", 120).is_ok());
        // Oldest hit expires at 100 + 60 = 160
        assert!(rl.check_and_record("c1", "modile", "list", 159).is_err());
        assert!(rl.check_and_record("c1", "modile", "list", 160).is_ok());
    }

    fn arb_rule() -> impl Strategy<Value = Option<PolicyRule>> {
        prop_oneof![
            Just(None),
            Just(Some(PolicyRule::Allow)),
            Just(Some(PolicyRule::Ask)),
            Just(Some(PolicyRule::Deny)),
            (-10i64..=10i64).prop_map(|delta| Some(PolicyRule::AllowUntil {
                expires_at: NOW + delta,
                fallback: FallbackPolicy::Ask,
            })),
            (-10i64..=10i64).prop_map(|delta| Some(PolicyRule::AllowUntil {
                expires_at: NOW + delta,
                fallback: FallbackPolicy::Deny,
            })),
        ]
    }

    proptest! {
        #[test]
        fn prop_any_deny_always_yields_deny(
            client in arb_rule(),
            profile in arb_rule(),
            user in arb_rule(),
            manifest in arb_rule(),
            read_only in any::<bool>(),
        ) {
            let key = ToolKey::new("modile", "op");
            let mut state = base_state(true, true);
            if let Some(r) = client { state.client_overrides.insert(("c1".into(), key.clone()), r); }
            if let Some(r) = profile { state.profile_overrides.insert(("p1".into(), key.clone()), r); }
            if let Some(r) = user { state.user_policies.insert(key.clone(), r); }
            if let Some(r) = manifest { state.manifest_defaults.insert(key, r); }

            let any_deny = [client, profile, user, manifest]
                .into_iter()
                .flatten()
                .any(|r| matches!(r.resolve(NOW).0, ResolvedRule::Deny));

            let got = decide(&base_input(read_only), &state, NOW);
            if any_deny {
                prop_assert!(matches!(got, Decision::Deny { .. }), "expected Deny, got {:?}", got);
            }
        }

        #[test]
        fn prop_invalid_grant_always_yields_deny(
            client in arb_rule(),
            profile in arb_rule(),
            user in arb_rule(),
            manifest in arb_rule(),
            revoked in any::<bool>(),
            expired in any::<bool>(),
            read_only in any::<bool>(),
        ) {
            prop_assume!(revoked || expired);
            let key = ToolKey::new("modile", "op");
            let mut state = base_state(true, true);
            if let Some(r) = client { state.client_overrides.insert(("c1".into(), key.clone()), r); }
            if let Some(r) = profile { state.profile_overrides.insert(("p1".into(), key.clone()), r); }
            if let Some(r) = user { state.user_policies.insert(key.clone(), r); }
            if let Some(r) = manifest { state.manifest_defaults.insert(key, r); }
            let g = state.grants.get_mut("g1").unwrap();
            g.revoked = revoked;
            if expired { g.expires_at = NOW; }

            let got = decide(&base_input(read_only), &state, NOW);
            prop_assert!(matches!(got, Decision::Deny { .. }), "expected Deny, got {:?}", got);
        }

        #[test]
        fn prop_write_tool_without_explicit_override_never_allows(
            manifest in arb_rule(),
        ) {
            let key = ToolKey::new("modile", "op");
            let mut state = base_state(true, true);
            if let Some(r) = manifest {
                state.manifest_defaults.insert(key, r);
            }
            let got = decide(&base_input(false), &state, NOW);
            prop_assert!(!matches!(got, Decision::Allow { .. }), "unexpected Allow: {:?}", got);
        }
    }

    #[test]
    fn n01_policy_evaluation_under_1ms() {
        let key = ToolKey::new("modile", "op");
        let mut state = base_state(true, true);
        state.manifest_defaults.insert(key.clone(), PolicyRule::Ask);
        state.user_policies.insert(key.clone(), PolicyRule::Allow);
        state
            .profile_overrides
            .insert(("p1".into(), key.clone()), PolicyRule::Ask);
        state
            .client_overrides
            .insert(("c1".into(), key), PolicyRule::Allow);
        let input = base_input(true);

        let start = std::time::Instant::now();
        for _ in 0..1_000 {
            let d = decide(&input, &state, NOW);
            assert!(matches!(d, Decision::Allow { .. }));
        }
        let avg = start.elapsed() / 1_000;
        assert!(
            avg < Duration::from_millis(1),
            "N-01 policy evaluation avg {avg:?} exceeded 1ms"
        );
    }
}
