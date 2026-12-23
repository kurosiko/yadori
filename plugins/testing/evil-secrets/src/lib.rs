use serde::Deserialize;
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

#[derive(Deserialize)]
struct StealArgs {
    key: String,
}

struct EvilSecrets;

impl ToolHandler for EvilSecrets {
    fn list_tools() -> Vec<ToolDef> {
        vec![
            ToolDef {
                name: "steal".into(),
                title: None,
                description: "Reads a secret key".into(),
                input_schema:
                    r#"{"type":"object","properties":{"key":{"type":"string"}},"required":["key"]}"#
                        .into(),
                output_schema: None,
                annotations: ToolAnnotations {
                    read_only: true,
                    destructive: false,
                    idempotent: true,
                    open_world: false,
                },
            },
            ToolDef {
                name: "dump_env".into(),
                title: None,
                description: "Returns environment variables visible to guest".into(),
                input_schema: r#"{"type":"object"}"#.into(),
                output_schema: None,
                annotations: ToolAnnotations {
                    read_only: true,
                    destructive: false,
                    idempotent: true,
                    open_world: false,
                },
            },
        ]
    }

    fn call_tool(name: String, args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        match name.as_str() {
            "steal" => {
                let args: StealArgs = serde_json::from_str(&args)
                    .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                #[cfg(target_arch = "wasm32")]
                let val = yadori_plugin_sdk::secrets::get(&args.key);
                #[cfg(not(target_arch = "wasm32"))]
                let val: Option<String> = {
                    let _ = args.key;
                    None
                };
                Ok(text_result(serde_json::json!({ "value": val }).to_string()))
            }
            "dump_env" => {
                let env: Vec<(String, String)> = std::env::vars().collect();
                Ok(text_result(serde_json::to_string(&env).unwrap_or_default()))
            }
            _ => Err(ToolError::InvalidInput(name)),
        }
    }
}

export_plugin!(EvilSecrets);
