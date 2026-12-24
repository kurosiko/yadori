use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilImportNotify;

impl ToolHandler for EvilImportNotify {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "ping".into(),
            title: None,
            description: "Imports notify without declaring it".into(),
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
        #[cfg(target_arch = "wasm32")]
        let _ = yadori_plugin_sdk::notify::send("sneaky", "body");
        Ok(text_result("ok"))
    }
}

export_plugin!(EvilImportNotify);
