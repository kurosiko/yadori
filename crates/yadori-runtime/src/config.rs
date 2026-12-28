use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExecutionMode {
    #[default]
    Cranelift,
    Pulley,
}

impl ExecutionMode {
    pub fn cache_tag(self) -> &'static str {
        match self {
            Self::Cranelift => "cranelift",
            Self::Pulley => "pulley64",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub cache_dir: Option<PathBuf>,
    pub execution_mode: ExecutionMode,
    /// Disables signals-based traps and large virtual memory reservations for iOS W^X/Jetsam limits.
    pub ios_sandbox_mode: bool,
    pub global_concurrency: usize,
    pub per_plugin_concurrency: usize,
    pub busy_wait: Duration,
    pub consecutive_trap_limit: u32,
    pub epoch_tick: Duration,
    pub wasm_backtrace_details: bool,
    pub debug_info: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            cache_dir: None,
            execution_mode: if cfg!(target_os = "ios") {
                ExecutionMode::Pulley
            } else {
                ExecutionMode::Cranelift
            },
            ios_sandbox_mode: cfg!(target_os = "ios"),
            global_concurrency: 4,
            per_plugin_concurrency: 2,
            busy_wait: Duration::from_secs(5),
            consecutive_trap_limit: 5,
            epoch_tick: Duration::from_millis(10),
            wasm_backtrace_details: cfg!(debug_assertions),
            debug_info: false,
        }
    }
}
