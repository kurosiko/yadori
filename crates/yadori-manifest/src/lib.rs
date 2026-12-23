mod model;
mod schema;
mod validate;

pub use model::{
    Author, DEFAULT_MAX_OUTPUT_KB, DEFAULT_MEMORY_MB, DEFAULT_TIMEOUT_MS, DefaultPolicy,
    MAX_DESCRIPTION_BYTES, MAX_INPUT_SCHEMA_BYTES, MAX_MEMORY_MB, MAX_NAME_BYTES, MAX_OUTPUT_KB,
    MAX_PUBLIC_TOOL_NAME_LEN, MAX_STORAGE_QUOTA_MB, MAX_TIMEOUT_MS, Manifest, ManifestTool,
    ManifestWarning, NetworkRule, Permissions, ResourceLimits, RuntimeSpec, RuntimeToolDef,
    SCHEMA_VERSION, SUPPORTED_WORLD, SecretDecl, StorageKind, StoragePermission, ToolAnnotations,
};
pub use schema::manifest_json_schema;
pub use validate::{
    ManifestError, is_valid_plugin_id, is_valid_public_tool_name, is_valid_tool_name,
    validate_config_schema, validate_config_value, validate_manifest, verify_runtime_tools,
};

/// Formats the MCP-facing tool name as `{plugin_id}__{tool_name}`.
pub fn public_tool_name(plugin_id: &str, tool_name: &str) -> String {
    format!("{plugin_id}__{tool_name}")
}

/// Splits `{plugin_id}__{tool_name}` back into `(plugin_id, tool_name)`.
pub fn split_public_tool_name(public_name: &str) -> Option<(&str, &str)> {
    let (plugin_id, tool_name) = public_name.split_once("__")?;
    if !is_valid_plugin_id(plugin_id) || !is_valid_tool_name(tool_name) {
        return None;
    }
    Some((plugin_id, tool_name))
}

impl Manifest {
    pub fn from_json_str(json: &str) -> Result<Self, ManifestError> {
        serde_json::from_str(json).map_err(|e| ManifestError::Parse(e.to_string()))
    }

    pub fn validate(&self) -> Result<Vec<ManifestWarning>, ManifestError> {
        validate_manifest(self)
    }

    pub fn parse_and_validate(json: &str) -> Result<(Self, Vec<ManifestWarning>), ManifestError> {
        let manifest = Self::from_json_str(json)?;
        let warnings = manifest.validate()?;
        Ok((manifest, warnings))
    }

    pub fn validate_config(&self, value: &serde_json::Value) -> Result<(), ManifestError> {
        validate_config_value(self.config_schema.as_ref(), value)
    }

    pub fn verify_runtime_tools(&self, tools: &[RuntimeToolDef]) -> Result<(), ManifestError> {
        verify_runtime_tools(self, tools)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn modile_manifest_json() -> String {
        json!({
            "schema_version": 1,
            "id": "modile",
            "name": "Modile",
            "version": "1.0.0",
            "description": "Moodle assignments and grades",
            "author": { "name": "kurosiko", "url": "https://github.com/kurosiko" },
            "min_host_version": "0.1.0",
            "runtime": {
                "kind": "wasm-component",
                "world": "yadori:plugin/plugin@0.1.0",
                "entrypoint": "plugin.wasm"
            },
            "permissions": {
                "network": [
                    { "host": "moodle51.u-toyama.ac.jp", "schemes": ["https"], "ports": [443] }
                ],
                "storage": { "kind": "private", "quota_mb": 10 },
                "notifications": true
            },
            "secrets": [
                { "key": "moodle_token", "label": "Moodle Token", "required": true }
            ],
            "config_schema": {
                "type": "object",
                "properties": {
                    "base_url": { "type": "string", "format": "uri", "title": "Moodle URL" }
                },
                "required": ["base_url"]
            },
            "tools": [
                {
                    "name": "list_assignments",
                    "title": "List assignments",
                    "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": true },
                    "default_policy": "allow"
                },
                {
                    "name": "submit_assignment",
                    "title": "Submit assignment",
                    "annotations": { "readOnlyHint": false, "destructiveHint": true },
                    "default_policy": "ask"
                }
            ],
            "limits": { "memory_mb": 64, "timeout_ms": 30000, "max_output_kb": 512 }
        })
        .to_string()
    }

    #[test]
    fn valid_modile_manifest_passes_without_warnings() {
        let (m, warnings) = Manifest::parse_and_validate(&modile_manifest_json()).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(m.id, "modile");
        assert!(m.network_allows("https", "moodle51.u-toyama.ac.jp", 443));
        assert!(!m.network_allows("http", "moodle51.u-toyama.ac.jp", 443));
        assert!(!m.network_allows("https", "moodle51.u-toyama.ac.jp", 80));
        assert!(!m.network_allows("https", "evil.example", 443));
        assert_eq!(
            m.effective_default_policy("list_assignments"),
            Some(DefaultPolicy::Allow)
        );
        assert_eq!(
            m.effective_default_policy("submit_assignment"),
            Some(DefaultPolicy::Ask)
        );
        assert_eq!(m.storage_quota_bytes(), Some(10 * 1024 * 1024));
    }

    #[test]
    fn rejects_invalid_plugin_ids_and_tool_names() {
        for bad_id in [
            "",
            "a",
            "1abc",
            "Abc",
            "a__b",
            "a-b",
            "aaaaaaaaaaaaaaaaaaaaaaaaa", // 25 chars
            "日本",
        ] {
            let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
            m.id = bad_id.to_string();
            assert!(
                matches!(m.validate(), Err(ManifestError::InvalidPluginId(_))),
                "expected failure for id '{bad_id}'"
            );
        }

        for bad_tool in [
            "",
            "1foo",
            "Foo",
            "foo__bar",
            "foo-bar",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", // 40 chars
        ] {
            let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
            m.tools[0].name = bad_tool.to_string();
            assert!(
                matches!(m.validate(), Err(ManifestError::InvalidToolName(_))),
                "expected failure for tool '{bad_tool}'"
            );
        }

        // 24 + 2 + 39 = 65 > 64 bytes
        let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        m.id = "a".repeat(24);
        m.tools[0].name = "b".repeat(39);
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPublicToolName(_))
        ));

        // 24 + 2 + 38 = 64 OK
        m.tools[0].name = "b".repeat(38);
        assert!(m.validate().is_ok());
    }

    #[test]
    fn public_tool_name_roundtrip() {
        let name = public_tool_name("modile", "list_assignments");
        assert_eq!(name, "modile__list_assignments");
        assert_eq!(
            split_public_tool_name(&name),
            Some(("modile", "list_assignments"))
        );
        assert_eq!(split_public_tool_name("no_separator"), None);
        assert_eq!(split_public_tool_name("a__b__c"), None);
        assert_eq!(split_public_tool_name("Bad__tool"), None);
    }

    #[test]
    fn network_host_rules_and_wildcards() {
        let valid_hosts = [
            "example.com",
            "api.example.com",
            "*.example.com",
            "*.a.b.com",
        ];
        for host in valid_hosts {
            let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
            m.permissions.network = vec![NetworkRule {
                host: host.to_string(),
                schemes: vec!["https".to_string()],
                ports: vec![443],
            }];
            assert!(m.validate().is_ok(), "host '{host}' should be valid");
        }

        let mut wildcard = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        wildcard.permissions.network = vec![NetworkRule {
            host: "*.example.com".to_string(),
            schemes: vec!["https".to_string()],
            ports: vec![443],
        }];
        assert!(wildcard.network_allows("https", "api.example.com", 443));
        assert!(!wildcard.network_allows("https", "example.com", 443));
        assert!(!wildcard.network_allows("https", "a.b.example.com", 443));

        for bad_host in [
            "",
            "*",
            "*.com",
            "a.*.example.com",
            "127.0.0.1",
            "10.0.0.1",
            "::1",
            "[::1]",
            "localhost",
            "foo.localhost",
            "*.localhost",
            "-bad.example.com",
            "bad-.example.com",
            "example.com.",
            "bad host.com",
            "123.456",
        ] {
            let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
            m.permissions.network = vec![NetworkRule {
                host: bad_host.to_string(),
                schemes: vec!["https".to_string()],
                ports: vec![443],
            }];
            assert!(
                matches!(m.validate(), Err(ManifestError::InvalidNetworkHost { .. })),
                "host '{bad_host}' should be rejected"
            );
        }

        let mut http = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        http.permissions.network[0].schemes = vec!["http".to_string()];
        assert!(matches!(
            http.validate(),
            Err(ManifestError::InvalidNetworkScheme(_))
        ));

        let mut port_zero = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        port_zero.permissions.network[0].ports = vec![0];
        assert!(matches!(
            port_zero.validate(),
            Err(ManifestError::InvalidNetworkPorts(_))
        ));
    }

    #[test]
    fn write_tool_allow_warns_and_clamps_to_ask() {
        let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        m.tools[1].default_policy = DefaultPolicy::Allow;
        let warnings = m.validate().unwrap();
        assert!(
            warnings.contains(&ManifestWarning::WriteToolRequestedAllow {
                tool: "submit_assignment".to_string()
            })
        );
        assert_eq!(
            m.effective_default_policy("submit_assignment"),
            Some(DefaultPolicy::Ask)
        );
    }

    #[test]
    fn limits_warn_above_default_and_reject_above_cap() {
        let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        m.limits = ResourceLimits {
            memory_mb: 128,
            timeout_ms: 60_000,
            max_output_kb: 1_024,
        };
        let warnings = m.validate().unwrap();
        assert_eq!(warnings.len(), 3);

        m.limits.memory_mb = 257;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidLimit {
                field: "memory_mb",
                ..
            })
        ));

        m.limits.memory_mb = 64;
        m.limits.timeout_ms = 120_001;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidLimit {
                field: "timeout_ms",
                ..
            })
        ));

        m.limits.timeout_ms = 30_000;
        m.limits.max_output_kb = 2_049;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidLimit {
                field: "max_output_kb",
                ..
            })
        ));

        m.limits.max_output_kb = 0;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidLimit {
                field: "max_output_kb",
                ..
            })
        ));
    }

    #[test]
    fn config_schema_nesting_and_value_validation() {
        let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        m.config_schema = Some(json!({
            "type": "object",
            "properties": {
                "endpoint": { "type": "string", "format": "uri" },
                "email": { "type": "string", "format": "email" },
                "retries": { "type": "integer" },
                "ratio": { "type": "number" },
                "enabled": { "type": "boolean" },
                "mode": { "enum": ["fast", "safe"] },
                "auth": {
                    "type": "object",
                    "properties": {
                        "issuer": { "type": "string", "format": "uri" }
                    },
                    "required": ["issuer"]
                }
            },
            "required": ["endpoint"]
        }));
        assert!(m.validate().is_ok());
        assert!(
            m.validate_config(&json!({
                "endpoint": "https://example.com/api",
                "email": "user@example.com",
                "retries": 3,
                "ratio": 0.5,
                "enabled": true,
                "mode": "safe",
                "auth": { "issuer": "https://auth.example.com" }
            }))
            .is_ok()
        );
        assert!(m.validate_config(&json!({})).is_err());
        assert!(
            m.validate_config(&json!({
                "endpoint": "ftp://example.com"
            }))
            .is_err()
        );
        assert!(
            m.validate_config(&json!({
                "endpoint": "https://example.com",
                "retries": 1.5
            }))
            .is_err()
        );
        assert!(
            m.validate_config(&json!({
                "endpoint": "https://example.com",
                "unknown": true
            }))
            .is_err()
        );

        // 2-level nesting must be rejected
        m.config_schema = Some(json!({
            "type": "object",
            "properties": {
                "outer": {
                    "type": "object",
                    "properties": {
                        "inner": {
                            "type": "object",
                            "properties": {
                                "leaf": { "type": "string" }
                            }
                        }
                    }
                }
            }
        }));
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidConfigSchema(_))
        ));
    }

    #[test]
    fn runtime_tools_verification_checks_set_and_sizes() {
        let m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        let ok = vec![
            RuntimeToolDef {
                name: "list_assignments".into(),
                description: "List".into(),
                input_schema: r#"{"type":"object"}"#.into(),
            },
            RuntimeToolDef {
                name: "submit_assignment".into(),
                description: "Submit".into(),
                input_schema: r#"{"type":"object"}"#.into(),
            },
        ];
        assert!(m.verify_runtime_tools(&ok).is_ok());

        let mut mismatch = ok.clone();
        mismatch.pop();
        assert!(matches!(
            m.verify_runtime_tools(&mismatch),
            Err(ManifestError::ToolSetMismatch { .. })
        ));

        let mut too_big_desc = ok.clone();
        too_big_desc[0].description = "x".repeat(MAX_DESCRIPTION_BYTES + 1);
        assert!(matches!(
            m.verify_runtime_tools(&too_big_desc),
            Err(ManifestError::ToolDescriptionTooLong { .. })
        ));

        let mut too_big_schema = ok;
        too_big_schema[0].input_schema =
            format!(r#"{{"p":"{}"}}"#, "x".repeat(MAX_INPUT_SCHEMA_BYTES));
        assert!(matches!(
            m.verify_runtime_tools(&too_big_schema),
            Err(ManifestError::InvalidToolInputSchema { .. })
        ));
    }

    #[test]
    fn rejects_bad_entrypoint_and_schema_version() {
        let mut m = Manifest::from_json_str(&modile_manifest_json()).unwrap();
        m.schema_version = 2;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::UnsupportedSchemaVersion(2))
        ));

        m.schema_version = 1;
        for bad in ["../plugin.wasm", "/plugin.wasm", "a\\b.wasm", "plugin.txt"] {
            m.runtime.entrypoint = bad.into();
            assert!(matches!(
                m.validate(),
                Err(ManifestError::InvalidRuntime {
                    field: "entrypoint",
                    ..
                })
            ));
        }
    }

    #[test]
    fn json_schema_matches_key_constraints() {
        let schema = manifest_json_schema();
        assert_eq!(schema["properties"]["schema_version"]["const"], 1);
        assert_eq!(
            schema["properties"]["runtime"]["properties"]["world"]["const"],
            SUPPORTED_WORLD
        );
        assert_eq!(
            schema["properties"]["limits"]["properties"]["memory_mb"]["maximum"],
            MAX_MEMORY_MB
        );
        assert_eq!(
            schema["properties"]["limits"]["properties"]["timeout_ms"]["maximum"],
            MAX_TIMEOUT_MS
        );
        assert_eq!(
            schema["properties"]["limits"]["properties"]["max_output_kb"]["maximum"],
            MAX_OUTPUT_KB
        );
        assert_eq!(
            schema["properties"]["permissions"]["properties"]["network"]["items"]["properties"]["schemes"]
                ["items"]["const"],
            "https"
        );
    }
}
