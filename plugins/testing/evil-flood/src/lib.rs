use serde::Deserialize;
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

#[derive(Deserialize)]
struct SlowArgs {
    #[serde(default = "default_ms")]
    ms: u64,
}

fn default_ms() -> u64 {
    250
}

struct EvilFlood;

impl ToolHandler for EvilFlood {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "slow".into(),
            title: None,
            description: "Blocks briefly to test concurrency limits".into(),
            input_schema: r#"{"type":"object","properties":{"ms":{"type":"integer"}}}"#.into(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: false,
            },
        }]
    }

    fn call_tool(_name: String, args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        let args: SlowArgs = serde_json::from_str(&args).unwrap_or(SlowArgs { ms: 250 });
        let start = std::time::Instant::now();
        let target = std::time::Duration::from_millis(args.ms);
        while start.elapsed() < target {
            std::hint::spin_loop();
        }
        Ok(text_result("done"))
    }
}

export_plugin!(EvilFlood);
