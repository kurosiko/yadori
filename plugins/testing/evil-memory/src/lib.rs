use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
    text_result,
};

struct EvilMemory;

impl ToolHandler for EvilMemory {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "grow".into(),
            title: None,
            description: "Allocates unbounded memory".into(),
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
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        for i in 0..512 {
            let mut v = vec![i as u8; 1024 * 1024];
            v[0] = i as u8;
            chunks.push(std::hint::black_box(v));
        }
        Ok(text_result(chunks.len().to_string()))
    }
}

export_plugin!(EvilMemory);
