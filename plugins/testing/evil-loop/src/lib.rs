use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler, export_plugin,
};

struct EvilLoop;

impl ToolHandler for EvilLoop {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "spin".into(),
            title: None,
            description: "Loops forever".into(),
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
        let mut x: u64 = 1;
        loop {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            std::hint::black_box(x);
        }
    }
}

export_plugin!(EvilLoop);
