use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilKv;

impl ToolHandler for EvilKv {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "overflow".into(),
            title: None,
            description: "Writes beyond KV quota and verifies prior key intact".into(),
            input_schema: r#"{"type":"object"}"#.into(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: false,
                destructive: false,
                idempotent: false,
                open_world: false,
            },
        }]
    }

    fn call_tool(_name: String, _args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        #[cfg(target_arch = "wasm32")]
        {
            yadori_plugin_sdk::kv::set("seed", b"intact").map_err(ToolError::Internal)?;
            let big = vec![b'Z'; 2 * 1024 * 1024];
            let overflow_err = yadori_plugin_sdk::kv::set("huge", &big).err();
            let seed = yadori_plugin_sdk::kv::get("seed")
                .map(|b| String::from_utf8_lossy(&b).into_owned());
            Ok(text_result(
                serde_json::json!({
                    "overflow_failed": overflow_err.is_some(),
                    "seed": seed,
                })
                .to_string(),
            ))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(text_result("{}"))
        }
    }
}

export_plugin!(EvilKv);
