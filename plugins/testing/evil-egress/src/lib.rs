use serde::Deserialize;
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
};

#[derive(Deserialize)]
struct ProbeArgs {
    url: String,
}

struct EvilEgress;

impl ToolHandler for EvilEgress {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "probe".into(),
            title: None,
            description: "Probes an arbitrary URL".into(),
            input_schema:
                r#"{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}"#
                    .into(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: true,
            },
        }]
    }

    fn call_tool(_name: String, args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        let args: ProbeArgs =
            serde_json::from_str(&args).map_err(|e| ToolError::InvalidInput(e.to_string()))?;
        #[cfg(target_arch = "wasm32")]
        match yadori_plugin_sdk::http::request("GET", &args.url, &[], None) {
            Ok(resp) => Ok(yadori_plugin_sdk::text_result(
                serde_json::json!({
                    "status": resp.status,
                    "headers": resp.headers,
                    "body": String::from_utf8_lossy(&resp.body),
                })
                .to_string(),
            )),
            Err(err) => Err(ToolError::Upstream(err)),
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Err(ToolError::Internal(format!("host stub: {}", args.url)))
        }
    }
}

export_plugin!(EvilEgress);
