use serde::Deserialize;
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
};

#[derive(Deserialize)]
struct FetchArgs {
    url: String,
}

struct EchoHttpPlugin;

impl ToolHandler for EchoHttpPlugin {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "fetch".to_string(),
            title: Some("Fetch URL".to_string()),
            description: "Fetches an allowed HTTPS URL and returns status and body.".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "url": { "type": "string", "format": "uri" } },
                "required": ["url"]
            })
            .to_string(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: true,
            },
        }]
    }

    fn call_tool(
        name: String,
        arguments: String,
        _ctx: CallContext,
    ) -> Result<CallResult, ToolError> {
        if name != "fetch" {
            return Err(ToolError::InvalidInput(format!("unknown tool: {name}")));
        }
        let args: FetchArgs = serde_json::from_str(&arguments)
            .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))?;
        #[cfg(target_arch = "wasm32")]
        {
            // Touch baseline config import so runtime offload tests cover config::get too.
            let _ = yadori_plugin_sdk::config::get();
            let resp = yadori_plugin_sdk::http::request("GET", &args.url, &[], None)
                .map_err(ToolError::Upstream)?;
            let payload = serde_json::json!({
                "status": resp.status,
                "body": String::from_utf8_lossy(&resp.body),
                "headers": resp.headers,
            });
            Ok(yadori_plugin_sdk::text_result(payload.to_string()))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Err(ToolError::Internal(format!("host stub: {}", args.url)))
        }
    }
}

export_plugin!(EchoHttpPlugin);
