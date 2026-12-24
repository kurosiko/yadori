use serde_json::{Value, json};

use crate::model::{
    MAX_DESCRIPTION_BYTES, MAX_MEMORY_MB, MAX_NAME_BYTES, MAX_OUTPUT_KB, MAX_STORAGE_QUOTA_MB,
    MAX_TIMEOUT_MS, SCHEMA_VERSION, SUPPORTED_WORLD,
};

/// Returns the JSON Schema (Draft 2020-12) describing `manifest.json` schema version 1.
pub fn manifest_json_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://yadori.dev/schemas/manifest-v1.json",
        "title": "Yadori Plugin Manifest v1",
        "type": "object",
        "additionalProperties": false,
        "required": ["schema_version", "id", "name", "version", "description", "runtime"],
        "properties": {
            "schema_version": { "const": SCHEMA_VERSION },
            "id": {
                "type": "string",
                "pattern": "^[a-z][a-z0-9_]{1,23}$",
                "not": { "pattern": "__" }
            },
            "name": { "type": "string", "minLength": 1, "maxLength": MAX_NAME_BYTES },
            "version": { "type": "string", "minLength": 1 },
            "description": { "type": "string", "maxLength": MAX_DESCRIPTION_BYTES },
            "author": {
                "type": "object",
                "additionalProperties": false,
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "url": { "type": "string", "format": "uri" }
                }
            },
            "min_host_version": { "type": "string" },
            "runtime": {
                "type": "object",
                "additionalProperties": false,
                "required": ["kind", "world", "entrypoint"],
                "properties": {
                    "kind": { "const": "wasm-component" },
                    "world": { "const": SUPPORTED_WORLD },
                    "entrypoint": { "type": "string", "pattern": "\\.wasm$" }
                }
            },
            "permissions": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "network": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["host", "schemes", "ports"],
                            "properties": {
                                "host": { "type": "string", "minLength": 1, "maxLength": 253 },
                                "schemes": {
                                    "type": "array",
                                    "minItems": 1,
                                    "items": { "const": "https" }
                                },
                                "ports": {
                                    "type": "array",
                                    "minItems": 1,
                                    "items": { "type": "integer", "minimum": 1, "maximum": 65535 }
                                }
                            }
                        }
                    },
                    "storage": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["kind", "quota_mb"],
                        "properties": {
                            "kind": { "const": "private" },
                            "quota_mb": { "type": "integer", "minimum": 1, "maximum": MAX_STORAGE_QUOTA_MB }
                        }
                    },
                    "notifications": { "type": "boolean" },
                    "contacts": { "type": "boolean" },
                    "location": { "type": "boolean" },
                    "calendar": { "type": "boolean" },
                    "camera": { "type": "boolean" }
                }
            },
            "secrets": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["key", "label"],
                    "properties": {
                        "key": { "type": "string", "pattern": "^[a-z][a-z0-9_]{0,63}$" },
                        "label": { "type": "string", "minLength": 1 },
                        "required": { "type": "boolean" }
                    }
                }
            },
            "config_schema": { "type": "object" },
            "tools": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["name"],
                    "properties": {
                        "name": {
                            "type": "string",
                            "pattern": "^[a-z][a-z0-9_]{0,38}$",
                            "not": { "pattern": "__" }
                        },
                        "title": { "type": "string" },
                        "description": { "type": "string", "maxLength": MAX_DESCRIPTION_BYTES },
                        "annotations": {
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "readOnlyHint": { "type": "boolean" },
                                "destructiveHint": { "type": "boolean" },
                                "idempotentHint": { "type": "boolean" },
                                "openWorldHint": { "type": "boolean" }
                            }
                        },
                        "default_policy": { "enum": ["allow", "ask", "deny"] }
                    }
                }
            },
            "limits": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "memory_mb": { "type": "integer", "minimum": 1, "maximum": MAX_MEMORY_MB },
                    "timeout_ms": { "type": "integer", "minimum": 1, "maximum": MAX_TIMEOUT_MS },
                    "max_output_kb": { "type": "integer", "minimum": 1, "maximum": MAX_OUTPUT_KB }
                }
            }
        }
    })
}
