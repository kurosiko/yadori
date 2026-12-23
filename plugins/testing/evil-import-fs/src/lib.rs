use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilImportFs;

impl ToolHandler for EvilImportFs {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "read".into(),
            title: None,
            description: "Imports wasi:filesystem".into(),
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
        let data = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        Ok(text_result(data))
    }
}

export_plugin!(EvilImportFs);
