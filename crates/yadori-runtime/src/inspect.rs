use thiserror::Error;
use wasmtime::Engine;
use wasmtime::component::Component;
use yadori_manifest::Manifest;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApprovedCapabilities {
    pub network: bool,
    pub storage: bool,
    pub notifications: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InspectError {
    #[error("forbidden component import '{0}'")]
    ForbiddenImport(String),
    #[error("capability '{import}' requires manifest declaration and user approval")]
    UnauthorizedCapability { import: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ComponentInterfaceSummary {
    pub imports: Vec<String>,
    pub exports: Vec<String>,
}

/// Compiles a WASM component just enough to enumerate its sorted import and export interfaces
/// for diagnostic inspection (`yadori plugin inspect`).
pub fn inspect_wasm_interfaces(wasm_bytes: &[u8]) -> Result<ComponentInterfaceSummary, String> {
    let mut cfg = wasmtime::Config::new();
    cfg.wasm_component_model(true);
    let engine = Engine::new(&cfg).map_err(|e| e.to_string())?;
    let component = Component::new(&engine, wasm_bytes).map_err(|e| e.to_string())?;
    let ty = component.component_type();
    let mut imports: Vec<String> = ty
        .imports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    let mut exports: Vec<String> = ty
        .exports(&engine)
        .map(|(name, _)| name.to_string())
        .collect();
    imports.sort();
    exports.sort();
    Ok(ComponentInterfaceSummary { imports, exports })
}

/// Checks every component import against the baseline allowlist (including ADR-0007
/// empty/non-inheriting `wasi:cli/*` stubs) and the intersection of manifest declarations
/// and user approvals.
pub fn inspect_component_imports(
    engine: &Engine,
    component: &Component,
    manifest: &Manifest,
    approved: ApprovedCapabilities,
) -> Result<Vec<String>, InspectError> {
    let mut imports = Vec::new();
    for (raw_name, _) in component.component_type().imports(engine) {
        let name = raw_name.to_string();
        classify_import(&name, manifest, approved)?;
        imports.push(name);
    }
    Ok(imports)
}

fn classify_import(
    name: &str,
    manifest: &Manifest,
    approved: ApprovedCapabilities,
) -> Result<(), InspectError> {
    // Hard-forbidden WASI namespaces
    if name.starts_with("wasi:filesystem/") || name.starts_with("wasi:sockets/") {
        return Err(InspectError::ForbiddenImport(name.to_string()));
    }

    // Baseline safe Yadori interfaces
    if matches!(
        name,
        "yadori:plugin/types@0.1.0"
            | "yadori:plugin/config@0.1.0"
            | "yadori:plugin/log@0.1.0"
            | "yadori:plugin/progress@0.1.0"
            | "yadori:plugin/secrets@0.1.0"
    ) {
        return Ok(());
    }

    // Optional Yadori interfaces (manifest + user approval required)
    if name == "yadori:plugin/kv@0.1.0" {
        if manifest.permissions.storage.is_some() && approved.storage {
            return Ok(());
        }
        return Err(InspectError::UnauthorizedCapability {
            import: name.to_string(),
        });
    }
    if name == "yadori:plugin/notify@0.1.0" {
        if manifest.permissions.notifications && approved.notifications {
            return Ok(());
        }
        return Err(InspectError::UnauthorizedCapability {
            import: name.to_string(),
        });
    }

    // WASI 0.2.* interfaces
    if let Some((iface, ver)) = name.split_once('@')
        && is_wasi_0_2_patch(ver)
    {
        if matches!(
            iface,
            "wasi:clocks/wall-clock"
                | "wasi:clocks/monotonic-clock"
                | "wasi:random/random"
                | "wasi:io/error"
                | "wasi:io/poll"
                | "wasi:io/streams"
                // ADR-0007: empty/non-inheriting CLI stubs emitted by Rust wasm32-wasip2 std
                | "wasi:cli/environment"
                | "wasi:cli/stdin"
                | "wasi:cli/stdout"
                | "wasi:cli/stderr"
                | "wasi:cli/exit"
                | "wasi:cli/terminal-input"
                | "wasi:cli/terminal-output"
                | "wasi:cli/terminal-stdin"
                | "wasi:cli/terminal-stdout"
                | "wasi:cli/terminal-stderr"
        ) {
            return Ok(());
        }

        if matches!(iface, "wasi:http/types" | "wasi:http/outgoing-handler") {
            if !manifest.permissions.network.is_empty() && approved.network {
                return Ok(());
            }
            return Err(InspectError::UnauthorizedCapability {
                import: name.to_string(),
            });
        }
    }

    Err(InspectError::ForbiddenImport(name.to_string()))
}

fn is_wasi_0_2_patch(version: &str) -> bool {
    let Some(patch) = version.strip_prefix("0.2.") else {
        return false;
    };
    !patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_sockets_and_filesystem_and_unapproved_capabilities() {
        let m = Manifest::from_json_str(
            r#"{
                "schema_version": 1,
                "id": "demo",
                "name": "Demo",
                "version": "0.1.0",
                "description": "test",
                "runtime": { "kind": "wasm-component", "world": "yadori:plugin/plugin@0.1.0", "entrypoint": "plugin.wasm" },
                "permissions": {},
                "tools": [{ "name": "ping", "annotations": { "readOnlyHint": true }, "default_policy": "allow" }]
            }"#,
        )
        .unwrap();
        let all = ApprovedCapabilities {
            network: true,
            storage: true,
            notifications: true,
        };
        for forbidden in [
            "wasi:sockets/tcp@0.2.12",
            "wasi:sockets/udp@0.2.12",
            "wasi:sockets/network@0.2.12",
            "wasi:filesystem/types@0.2.12",
            "wasi:filesystem/preopens@0.2.12",
        ] {
            assert_eq!(
                classify_import(forbidden, &m, all),
                Err(InspectError::ForbiddenImport(forbidden.to_string()))
            );
        }
        for cap in [
            "wasi:http/outgoing-handler@0.2.12",
            "yadori:plugin/notify@0.1.0",
            "yadori:plugin/kv@0.1.0",
        ] {
            assert_eq!(
                classify_import(cap, &m, all),
                Err(InspectError::UnauthorizedCapability {
                    import: cap.to_string()
                })
            );
        }
    }
}
