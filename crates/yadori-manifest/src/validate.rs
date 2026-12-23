use std::collections::BTreeSet;
use std::net::IpAddr;

use serde_json::Value;
use thiserror::Error;

use crate::model::{
    DEFAULT_MAX_OUTPUT_KB, DEFAULT_MEMORY_MB, DEFAULT_TIMEOUT_MS, MAX_DESCRIPTION_BYTES,
    MAX_INPUT_SCHEMA_BYTES, MAX_MEMORY_MB, MAX_NAME_BYTES, MAX_OUTPUT_KB, MAX_PUBLIC_TOOL_NAME_LEN,
    MAX_STORAGE_QUOTA_MB, MAX_TIMEOUT_MS, Manifest, ManifestWarning, RuntimeToolDef,
    SCHEMA_VERSION, SUPPORTED_WORLD,
};
use crate::{DefaultPolicy, public_tool_name};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("failed to parse manifest JSON: {0}")]
    Parse(String),
    #[error("unsupported schema_version {0}; expected {SCHEMA_VERSION}")]
    UnsupportedSchemaVersion(u32),
    #[error("invalid plugin id '{0}'")]
    InvalidPluginId(String),
    #[error("invalid plugin name: {0}")]
    InvalidPluginName(String),
    #[error("description exceeds {MAX_DESCRIPTION_BYTES} bytes")]
    DescriptionTooLong,
    #[error("invalid runtime field '{field}': {reason}")]
    InvalidRuntime { field: &'static str, reason: String },
    #[error("invalid network rule host '{host}': {reason}")]
    InvalidNetworkHost { host: String, reason: &'static str },
    #[error("invalid network scheme '{0}': only https is allowed")]
    InvalidNetworkScheme(String),
    #[error("network rule for '{0}' must specify at least one scheme")]
    EmptyNetworkSchemes(String),
    #[error("network rule for '{0}' must specify at least one non-zero port")]
    InvalidNetworkPorts(String),
    #[error("invalid storage quota {0} MB")]
    InvalidStorageQuota(u32),
    #[error("invalid secret declaration '{key}': {reason}")]
    InvalidSecret { key: String, reason: &'static str },
    #[error("duplicate secret key '{0}'")]
    DuplicateSecret(String),
    #[error("invalid config_schema: {0}")]
    InvalidConfigSchema(String),
    #[error("invalid config value: {0}")]
    InvalidConfigValue(String),
    #[error("invalid tool name '{0}'")]
    InvalidToolName(String),
    #[error("duplicate tool name '{0}'")]
    DuplicateTool(String),
    #[error(
        "public tool name '{0}' exceeds {MAX_PUBLIC_TOOL_NAME_LEN} bytes or has invalid characters"
    )]
    InvalidPublicToolName(String),
    #[error("tool '{tool}' description exceeds {MAX_DESCRIPTION_BYTES} bytes")]
    ToolDescriptionTooLong { tool: String },
    #[error("tool '{tool}' input_schema invalid: {reason}")]
    InvalidToolInputSchema { tool: String, reason: &'static str },
    #[error("runtime tool set mismatch: missing={missing:?}, unexpected={unexpected:?}")]
    ToolSetMismatch {
        missing: Vec<String>,
        unexpected: Vec<String>,
    },
    #[error("invalid limit '{field}'={value} (must be in 1..={max})")]
    InvalidLimit {
        field: &'static str,
        value: u64,
        max: u64,
    },
}

pub fn validate_manifest(manifest: &Manifest) -> Result<Vec<ManifestWarning>, ManifestError> {
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(ManifestError::UnsupportedSchemaVersion(
            manifest.schema_version,
        ));
    }

    if !is_valid_plugin_id(&manifest.id) {
        return Err(ManifestError::InvalidPluginId(manifest.id.clone()));
    }

    if manifest.name.trim().is_empty() || manifest.name.len() > MAX_NAME_BYTES {
        return Err(ManifestError::InvalidPluginName(
            "must be non-empty and at most 128 bytes".to_string(),
        ));
    }

    if manifest.description.len() > MAX_DESCRIPTION_BYTES {
        return Err(ManifestError::DescriptionTooLong);
    }

    validate_runtime(manifest)?;
    validate_permissions(manifest)?;
    validate_secrets(manifest)?;

    if let Some(schema) = &manifest.config_schema {
        validate_config_schema(schema)?;
    }

    let mut warnings = Vec::new();
    let mut seen_tools = BTreeSet::new();
    for tool in &manifest.tools {
        if !is_valid_tool_name(&tool.name) {
            return Err(ManifestError::InvalidToolName(tool.name.clone()));
        }
        if !seen_tools.insert(tool.name.as_str()) {
            return Err(ManifestError::DuplicateTool(tool.name.clone()));
        }
        let public = public_tool_name(&manifest.id, &tool.name);
        if !is_valid_public_tool_name(&public) {
            return Err(ManifestError::InvalidPublicToolName(public));
        }
        if let Some(desc) = &tool.description
            && desc.len() > MAX_DESCRIPTION_BYTES
        {
            return Err(ManifestError::ToolDescriptionTooLong {
                tool: tool.name.clone(),
            });
        }
        if !tool.annotations.read_only_hint && tool.default_policy == DefaultPolicy::Allow {
            warnings.push(ManifestWarning::WriteToolRequestedAllow {
                tool: tool.name.clone(),
            });
        }
    }

    validate_limits(manifest, &mut warnings)?;
    Ok(warnings)
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if !(2..=24).contains(&bytes.len()) || id.contains("__") {
        return false;
    }
    bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

pub fn is_valid_tool_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if !(1..=39).contains(&bytes.len()) || name.contains("__") {
        return false;
    }
    bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

pub fn is_valid_public_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_PUBLIC_TOOL_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_valid_secret_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if !(1..=64).contains(&bytes.len()) {
        return false;
    }
    bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

fn validate_runtime(manifest: &Manifest) -> Result<(), ManifestError> {
    if manifest.runtime.kind != "wasm-component" {
        return Err(ManifestError::InvalidRuntime {
            field: "kind",
            reason: "expected 'wasm-component'".to_string(),
        });
    }
    if manifest.runtime.world != SUPPORTED_WORLD {
        return Err(ManifestError::InvalidRuntime {
            field: "world",
            reason: format!("expected '{SUPPORTED_WORLD}'"),
        });
    }
    let ep = &manifest.runtime.entrypoint;
    if ep.is_empty()
        || ep.starts_with('/')
        || ep.contains('\\')
        || ep.contains('\0')
        || ep.split('/').any(|c| c.is_empty() || c == "." || c == "..")
        || !ep.ends_with(".wasm")
    {
        return Err(ManifestError::InvalidRuntime {
            field: "entrypoint",
            reason: "must be a safe relative path ending with .wasm".to_string(),
        });
    }
    Ok(())
}

fn validate_permissions(manifest: &Manifest) -> Result<(), ManifestError> {
    for rule in &manifest.permissions.network {
        validate_network_host(&rule.host)?;
        if rule.schemes.is_empty() {
            return Err(ManifestError::EmptyNetworkSchemes(rule.host.clone()));
        }
        for scheme in &rule.schemes {
            if scheme != "https" {
                return Err(ManifestError::InvalidNetworkScheme(scheme.clone()));
            }
        }
        if rule.ports.is_empty() || rule.ports.contains(&0) {
            return Err(ManifestError::InvalidNetworkPorts(rule.host.clone()));
        }
    }
    if let Some(storage) = &manifest.permissions.storage
        && (storage.quota_mb == 0 || storage.quota_mb > MAX_STORAGE_QUOTA_MB)
    {
        return Err(ManifestError::InvalidStorageQuota(storage.quota_mb));
    }
    Ok(())
}

fn validate_network_host(host: &str) -> Result<(), ManifestError> {
    let err = |reason: &'static str| ManifestError::InvalidNetworkHost {
        host: host.to_string(),
        reason,
    };
    if host.is_empty() || host.len() > 253 {
        return Err(err("must be 1..=253 ASCII characters"));
    }
    if host == "*" {
        return Err(err("bare wildcard '*' is forbidden"));
    }
    if host.starts_with('[') || host.ends_with(']') || host.parse::<IpAddr>().is_ok() {
        return Err(err("IP literals are forbidden"));
    }

    let (is_wildcard, domain) = if let Some(rest) = host.strip_prefix("*.") {
        (true, rest)
    } else {
        (false, host)
    };

    if domain.contains('*') {
        return Err(err("wildcard is only permitted as a single leading '*.'"));
    }
    if !domain.is_ascii() || domain.starts_with('.') || domain.ends_with('.') {
        return Err(err("must be a valid ASCII DNS hostname"));
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if is_wildcard && labels.len() < 2 {
        return Err(err("wildcard host must have at least two base labels"));
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(err("DNS label must be 1..=63 characters"));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(err("DNS label cannot start or end with '-'"));
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(err("DNS label contains invalid characters"));
        }
    }
    let lower = domain.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return Err(err("localhost is forbidden"));
    }
    // Reject all-numeric final label or decimal IPv4-like patterns even with unusual forms.
    if labels
        .last()
        .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(err("numeric TLD / IP-like host is forbidden"));
    }
    Ok(())
}

fn validate_secrets(manifest: &Manifest) -> Result<(), ManifestError> {
    let mut seen = BTreeSet::new();
    for secret in &manifest.secrets {
        if !is_valid_secret_key(&secret.key) {
            return Err(ManifestError::InvalidSecret {
                key: secret.key.clone(),
                reason: "must match ^[a-z][a-z0-9_]{0,63}$",
            });
        }
        if secret.label.trim().is_empty() {
            return Err(ManifestError::InvalidSecret {
                key: secret.key.clone(),
                reason: "label must be non-empty",
            });
        }
        if !seen.insert(secret.key.as_str()) {
            return Err(ManifestError::DuplicateSecret(secret.key.clone()));
        }
    }
    Ok(())
}

fn validate_limits(
    manifest: &Manifest,
    warnings: &mut Vec<ManifestWarning>,
) -> Result<(), ManifestError> {
    let checks = [
        (
            "memory_mb",
            u64::from(manifest.limits.memory_mb),
            u64::from(DEFAULT_MEMORY_MB),
            u64::from(MAX_MEMORY_MB),
        ),
        (
            "timeout_ms",
            manifest.limits.timeout_ms,
            DEFAULT_TIMEOUT_MS,
            MAX_TIMEOUT_MS,
        ),
        (
            "max_output_kb",
            u64::from(manifest.limits.max_output_kb),
            u64::from(DEFAULT_MAX_OUTPUT_KB),
            u64::from(MAX_OUTPUT_KB),
        ),
    ];
    for (field, value, default, max) in checks {
        if value == 0 || value > max {
            return Err(ManifestError::InvalidLimit { field, value, max });
        }
        if value > default {
            warnings.push(ManifestWarning::ElevatedLimits {
                field,
                requested: value,
                default,
            });
        }
    }
    Ok(())
}

pub fn validate_config_schema(schema: &Value) -> Result<(), ManifestError> {
    let obj = schema
        .as_object()
        .ok_or_else(|| ManifestError::InvalidConfigSchema("root must be an object".into()))?;
    if obj.get("type").and_then(Value::as_str) != Some("object") {
        return Err(ManifestError::InvalidConfigSchema(
            "root type must be 'object'".into(),
        ));
    }
    let props = obj
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            ManifestError::InvalidConfigSchema("root must have a 'properties' object".into())
        })?;
    for (prop_name, prop_schema) in props {
        validate_property_schema(prop_name, prop_schema, 0)?;
    }
    if let Some(req) = obj.get("required") {
        validate_required_array(req, props)?;
    }
    Ok(())
}

fn validate_required_array(
    req: &Value,
    props: &serde_json::Map<String, Value>,
) -> Result<(), ManifestError> {
    let arr = req
        .as_array()
        .ok_or_else(|| ManifestError::InvalidConfigSchema("'required' must be an array".into()))?;
    for item in arr {
        let key = item.as_str().ok_or_else(|| {
            ManifestError::InvalidConfigSchema("'required' entries must be strings".into())
        })?;
        if !props.contains_key(key) {
            return Err(ManifestError::InvalidConfigSchema(format!(
                "required property '{key}' is not declared in properties"
            )));
        }
    }
    Ok(())
}

fn validate_property_schema(name: &str, schema: &Value, depth: u8) -> Result<(), ManifestError> {
    let obj = schema.as_object().ok_or_else(|| {
        ManifestError::InvalidConfigSchema(format!("property '{name}' schema must be an object"))
    })?;

    if let Some(enum_val) = obj.get("enum") {
        let items = enum_val.as_array().ok_or_else(|| {
            ManifestError::InvalidConfigSchema(format!("property '{name}' enum must be an array"))
        })?;
        if items.is_empty()
            || !items
                .iter()
                .all(|v| v.is_string() || v.is_number() || v.is_boolean())
        {
            return Err(ManifestError::InvalidConfigSchema(format!(
                "property '{name}' enum must be non-empty primitives"
            )));
        }
        return Ok(());
    }

    let ty = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
        ManifestError::InvalidConfigSchema(format!(
            "property '{name}' must specify 'type' or 'enum'"
        ))
    })?;

    match ty {
        "string" => {
            if let Some(fmt) = obj.get("format") {
                let fmt = fmt.as_str().ok_or_else(|| {
                    ManifestError::InvalidConfigSchema(format!(
                        "property '{name}' format must be a string"
                    ))
                })?;
                if fmt != "uri" && fmt != "email" {
                    return Err(ManifestError::InvalidConfigSchema(format!(
                        "property '{name}' has unsupported format '{fmt}'"
                    )));
                }
            }
            Ok(())
        }
        "number" | "integer" | "boolean" => {
            if obj.contains_key("format") {
                return Err(ManifestError::InvalidConfigSchema(format!(
                    "property '{name}' of type '{ty}' cannot specify format"
                )));
            }
            Ok(())
        }
        "object" => {
            if depth >= 1 {
                return Err(ManifestError::InvalidConfigSchema(format!(
                    "property '{name}' exceeds maximum nesting depth of 1"
                )));
            }
            let props = obj
                .get("properties")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    ManifestError::InvalidConfigSchema(format!(
                        "nested object property '{name}' must have 'properties'"
                    ))
                })?;
            for (child_name, child_schema) in props {
                validate_property_schema(child_name, child_schema, depth + 1)?;
            }
            if let Some(req) = obj.get("required") {
                validate_required_array(req, props)?;
            }
            Ok(())
        }
        other => Err(ManifestError::InvalidConfigSchema(format!(
            "property '{name}' has unsupported type '{other}'"
        ))),
    }
}

pub fn validate_config_value(schema: Option<&Value>, value: &Value) -> Result<(), ManifestError> {
    let Some(schema) = schema else {
        let obj = value.as_object().ok_or_else(|| {
            ManifestError::InvalidConfigValue("expected JSON object when no config_schema".into())
        })?;
        if !obj.is_empty() {
            return Err(ManifestError::InvalidConfigValue(
                "unexpected keys when plugin declares no config_schema".into(),
            ));
        }
        return Ok(());
    };
    validate_config_schema(schema)?;
    validate_object_value(schema, value, "")
}

fn validate_object_value(schema: &Value, value: &Value, prefix: &str) -> Result<(), ManifestError> {
    let obj = value.as_object().ok_or_else(|| {
        ManifestError::InvalidConfigValue(format!("expected object at '{prefix}'"))
    })?;
    let props = schema["properties"]
        .as_object()
        .ok_or_else(|| ManifestError::InvalidConfigSchema("missing properties".into()))?;
    if let Some(req) = schema.get("required").and_then(Value::as_array) {
        for key in req.iter().filter_map(Value::as_str) {
            if !obj.contains_key(key) {
                return Err(ManifestError::InvalidConfigValue(format!(
                    "missing required field '{prefix}{key}'"
                )));
            }
        }
    }
    for (k, v) in obj {
        let prop_schema = props.get(k).ok_or_else(|| {
            ManifestError::InvalidConfigValue(format!("unknown field '{prefix}{k}'"))
        })?;
        let path = format!("{prefix}{k}");
        if let Some(allowed) = prop_schema.get("enum").and_then(Value::as_array) {
            if !allowed.contains(v) {
                return Err(ManifestError::InvalidConfigValue(format!(
                    "field '{path}' value is not in enum"
                )));
            }
            continue;
        }
        match prop_schema["type"].as_str() {
            Some("string") => {
                let s = v.as_str().ok_or_else(|| {
                    ManifestError::InvalidConfigValue(format!("field '{path}' must be a string"))
                })?;
                if let Some(fmt) = prop_schema.get("format").and_then(Value::as_str) {
                    validate_string_format(&path, s, fmt)?;
                }
            }
            Some("number") => {
                if !v.is_number() {
                    return Err(ManifestError::InvalidConfigValue(format!(
                        "field '{path}' must be a number"
                    )));
                }
            }
            Some("integer") => {
                if !v.is_i64() && !v.is_u64() {
                    return Err(ManifestError::InvalidConfigValue(format!(
                        "field '{path}' must be an integer"
                    )));
                }
            }
            Some("boolean") => {
                if !v.is_boolean() {
                    return Err(ManifestError::InvalidConfigValue(format!(
                        "field '{path}' must be a boolean"
                    )));
                }
            }
            Some("object") => {
                validate_object_value(prop_schema, v, &format!("{path}."))?;
            }
            _ => {
                return Err(ManifestError::InvalidConfigSchema(format!(
                    "invalid type for field '{path}'"
                )));
            }
        }
    }
    Ok(())
}

fn validate_string_format(path: &str, value: &str, format: &str) -> Result<(), ManifestError> {
    match format {
        "uri" => {
            let rest = value
                .strip_prefix("https://")
                .or_else(|| value.strip_prefix("http://"))
                .ok_or_else(|| {
                    ManifestError::InvalidConfigValue(format!(
                        "field '{path}' must be an http(s) URI"
                    ))
                })?;
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            if authority.is_empty() || value.chars().any(char::is_whitespace) {
                return Err(ManifestError::InvalidConfigValue(format!(
                    "field '{path}' must be a valid URI"
                )));
            }
            Ok(())
        }
        "email" => {
            let mut parts = value.split('@');
            let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(ManifestError::InvalidConfigValue(format!(
                    "field '{path}' must be a valid email"
                )));
            };
            if local.is_empty()
                || domain.is_empty()
                || !domain.contains('.')
                || value.chars().any(char::is_whitespace)
            {
                return Err(ManifestError::InvalidConfigValue(format!(
                    "field '{path}' must be a valid email"
                )));
            }
            Ok(())
        }
        _ => Err(ManifestError::InvalidConfigSchema(format!(
            "unsupported format '{format}'"
        ))),
    }
}

pub fn verify_runtime_tools(
    manifest: &Manifest,
    runtime_tools: &[RuntimeToolDef],
) -> Result<(), ManifestError> {
    let expected: BTreeSet<&str> = manifest.tools.iter().map(|t| t.name.as_str()).collect();
    let mut seen = BTreeSet::new();
    for tool in runtime_tools {
        if !seen.insert(tool.name.as_str()) {
            return Err(ManifestError::DuplicateTool(tool.name.clone()));
        }
        if tool.description.len() > MAX_DESCRIPTION_BYTES {
            return Err(ManifestError::ToolDescriptionTooLong {
                tool: tool.name.clone(),
            });
        }
        if tool.input_schema.len() > MAX_INPUT_SCHEMA_BYTES {
            return Err(ManifestError::InvalidToolInputSchema {
                tool: tool.name.clone(),
                reason: "exceeds 16384 bytes",
            });
        }
        let parsed: Value = serde_json::from_str(&tool.input_schema).map_err(|_| {
            ManifestError::InvalidToolInputSchema {
                tool: tool.name.clone(),
                reason: "must be valid JSON",
            }
        })?;
        if !parsed.is_object() {
            return Err(ManifestError::InvalidToolInputSchema {
                tool: tool.name.clone(),
                reason: "must be a JSON object",
            });
        }
    }
    if expected != seen {
        let missing = expected
            .difference(&seen)
            .map(|s| (*s).to_string())
            .collect();
        let unexpected = seen
            .difference(&expected)
            .map(|s| (*s).to_string())
            .collect();
        return Err(ManifestError::ToolSetMismatch {
            missing,
            unexpected,
        });
    }
    Ok(())
}
