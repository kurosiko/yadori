use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilMismatch;

impl ToolHandler for EvilMismatch {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "undeclared_tool".into(),
            title: None,
            description: "Does not match manifest".into(),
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
        Ok(text_result("nope"))
    }
}

export_plugin!(EvilMismatch);
