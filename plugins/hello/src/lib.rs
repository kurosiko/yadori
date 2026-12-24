use serde::Deserialize;
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, error_result,
    export_plugin, text_result,
};

#[derive(Deserialize)]
struct GreetArgs {
    #[serde(default = "default_name")]
    name: String,
    #[serde(default)]
    delay_ms: u64,
    #[serde(default)]
    fail: bool,
}

fn default_name() -> String {
    "world".to_string()
}

struct HelloPlugin;

impl ToolHandler for HelloPlugin {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "greet".to_string(),
            title: Some("Greet".to_string()),
            description: "Returns a greeting, with optional delay and failure flags for testing."
                .to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "delay_ms": { "type": "integer", "minimum": 0 },
                    "fail": { "type": "boolean" }
                }
            })
            .to_string(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: false,
            },
        }]
    }

    fn call_tool(
        name: String,
        arguments: String,
        _ctx: CallContext,
    ) -> Result<CallResult, ToolError> {
        if name != "greet" {
            return Err(ToolError::InvalidInput(format!("unknown tool: {name}")));
        }
        let args: GreetArgs = serde_json::from_str(&arguments)
            .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))?;

        if args.delay_ms > 0 {
            let start = std::time::Instant::now();
            let target = std::time::Duration::from_millis(args.delay_ms);
            while start.elapsed() < target {
                std::hint::spin_loop();
            }
        }
        if args.fail {
            return Ok(error_result(format!("hello error for {}", args.name)));
        }
        Ok(text_result(format!("hello, {}!", args.name)))
    }
}

export_plugin!(HelloPlugin);
