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
