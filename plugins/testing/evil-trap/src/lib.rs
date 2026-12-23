use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
};

struct EvilTrap;

impl ToolHandler for EvilTrap {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "boom".into(),
            title: None,
            description: "Always traps".into(),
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
        panic!("intentional plugin trap");
    }
}

export_plugin!(EvilTrap);
