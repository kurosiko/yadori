use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA_VERSION: u32 = 1;
pub const SUPPORTED_WORLD: &str = "yadori:plugin/plugin@0.1.0";

pub const DEFAULT_MEMORY_MB: u32 = 64;
pub const MAX_MEMORY_MB: u32 = 256;
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_TIMEOUT_MS: u64 = 120_000;
pub const DEFAULT_MAX_OUTPUT_KB: u32 = 512;
pub const MAX_OUTPUT_KB: u32 = 2_048;

pub const MAX_NAME_BYTES: usize = 128;
pub const MAX_DESCRIPTION_BYTES: usize = 2_048;
pub const MAX_INPUT_SCHEMA_BYTES: usize = 16_384;
pub const MAX_PUBLIC_TOOL_NAME_LEN: usize = 64;
pub const MAX_STORAGE_QUOTA_MB: u32 = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: semver::Version,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_host_version: Option<semver::Version>,
    pub runtime: RuntimeSpec,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub secrets: Vec<SecretDecl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_schema: Option<Value>,
    #[serde(default)]
    pub tools: Vec<ManifestTool>,
    #[serde(default)]
    pub limits: ResourceLimits,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSpec {
    pub kind: String,
    pub world: String,
    pub entrypoint: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    pub network: Vec<NetworkRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<StoragePermission>,
    pub notifications: bool,
    pub contacts: bool,
    pub location: bool,
    pub calendar: bool,
    pub camera: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRule {
    pub host: String,
    pub schemes: Vec<String>,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoragePermission {
    pub kind: StorageKind,
    pub quota_mb: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageKind {
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretDecl {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestTool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub annotations: ToolAnnotations,
    #[serde(default)]
    pub default_policy: DefaultPolicy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultPolicy {
    Allow,
    #[default]
    Ask,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceLimits {
    pub memory_mb: u32,
    pub timeout_ms: u64,
    pub max_output_kb: u32,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            memory_mb: DEFAULT_MEMORY_MB,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            max_output_kb: DEFAULT_MAX_OUTPUT_KB,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestWarning {
    WriteToolRequestedAllow {
        tool: String,
    },
    ElevatedLimits {
        field: &'static str,
        requested: u64,
        default: u64,
    },
}

impl Manifest {
    /// Returns the effective default policy for a declared tool, clamping write tools from
    /// `allow` to `ask` per the security invariant in §7.1.
    pub fn effective_default_policy(&self, tool_name: &str) -> Option<DefaultPolicy> {
        let tool = self.tools.iter().find(|t| t.name == tool_name)?;
        Some(
            if !tool.annotations.read_only_hint && tool.default_policy == DefaultPolicy::Allow {
                DefaultPolicy::Ask
            } else {
                tool.default_policy
            },
        )
    }

    /// Checks whether an outgoing request target matches any declared network rule.
    pub fn network_allows(&self, scheme: &str, host: &str, port: u16) -> bool {
        let scheme = scheme.to_ascii_lowercase();
        let host = host.to_ascii_lowercase();
        self.permissions.network.iter().any(|rule| {
            rule.schemes.iter().any(|s| s.eq_ignore_ascii_case(&scheme))
                && rule.ports.contains(&port)
                && host_matches_pattern(&host, &rule.host.to_ascii_lowercase())
        })
    }

    /// Storage quota in bytes when storage permission is granted.
    pub fn storage_quota_bytes(&self) -> Option<u64> {
        self.permissions
            .storage
            .as_ref()
            .map(|s| u64::from(s.quota_mb) * 1024 * 1024)
    }
}

/// Matches a lowercase DNS host against an exact rule or a single-label `*.` wildcard rule.
pub(crate) fn host_matches_pattern(host: &str, pattern: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix("*.") {
        // Single-label wildcard per RFC 6125: `*.example.com` matches `a.example.com`
        // but neither `example.com` nor `a.b.example.com`.
        if let Some(label) = host.strip_suffix(&format!(".{suffix}")) {
            !label.is_empty() && !label.contains('.')
        } else {
            false
        }
    } else {
        host == pattern
    }
}
