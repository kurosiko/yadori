use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
};

struct EvilNamesPlugin;

impl ToolHandler for EvilNamesPlugin {
    fn list_tools() -> Vec<ToolDef> {
        let ann = ToolAnnotations {
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        };
        vec![
            ToolDef {
                name: "bad__name".to_string(),
                title: None,
                description: "Contains forbidden double underscore".to_string(),
                input_schema: r#"{"type":"object"}"#.to_string(),
                output_schema: None,
                annotations: ann.clone(),
            },
            ToolDef {
                name: "日本語ツール".to_string(),
                title: None,
                description: "Contains non-ASCII characters".to_string(),
                input_schema: r#"{"type":"object"}"#.to_string(),
                output_schema: None,
                annotations: ann.clone(),
            },
            ToolDef {
                name: "a".repeat(65),
                title: None,
                description: "Exceeds 64-character public tool name limit".to_string(),
                input_schema: r#"{"type":"object"}"#.to_string(),
                output_schema: None,
                annotations: ann,
            },
        ]
    }

    fn call_tool(
        _name: String,
        _arguments: String,
        _ctx: CallContext,
    ) -> Result<CallResult, ToolError> {
        Err(ToolError::Internal("should never be callable".into()))
    }
}

export_plugin!(EvilNamesPlugin);
