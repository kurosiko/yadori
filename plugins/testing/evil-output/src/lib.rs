use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilOutput;

impl ToolHandler for EvilOutput {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "blast".into(),
            title: None,
            description: "Returns oversized payload".into(),
            input_schema: r#"{"type":"object"}"#.into(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: false,
            },
        }]
    }

    fn call_tool(_name: String, _args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        Ok(text_result("A".repeat(2 * 1024 * 1024)))
    }
}

export_plugin!(EvilOutput);
