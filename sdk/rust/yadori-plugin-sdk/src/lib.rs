pub mod auth;

#[cfg(target_arch = "wasm32")]
pub mod bindings {
    wit_bindgen::generate!({
        path: "../../../wit/yadori-plugin",
        world: "plugin",
        generate_all,
        pub_export_macro: true,
        export_macro_name: "export_bindings",
        default_bindings_module: "yadori_plugin_sdk::bindings",
    });
}

#[cfg(target_arch = "wasm32")]
pub use bindings::exports::yadori::plugin::tools::Guest as ToolsGuest;
#[cfg(target_arch = "wasm32")]
pub use bindings::yadori::plugin::{
    config as host_config, kv as host_kv, log as host_log, notify as host_notify,
    progress as host_progress, secrets as host_secrets,
    types::{CallContext, CallResult, Content, ToolAnnotations, ToolDef, ToolError},
};

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Default)]
pub struct ToolAnnotations {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: String,
    pub output_schema: Option<String>,
    pub annotations: ToolAnnotations,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub enum Content {
    Text(String),
    Json(String),
    Image((String, Vec<u8>)),
    ResourceLink((String, String)),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct CallContext {
    pub request_id: String,
    pub client_id: String,
    pub profile: String,
    pub locale: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct CallResult {
    pub content: Vec<Content>,
    pub structured: Option<String>,
    pub is_error: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub enum ToolError {
    InvalidInput(String),
    NotConfigured(String),
    Upstream(String),
    Internal(String),
}

pub trait ToolHandler {
    fn list_tools() -> Vec<ToolDef>;
    fn call_tool(
        name: String,
        arguments: String,
        ctx: CallContext,
    ) -> Result<CallResult, ToolError>;
}

pub mod kv {
    #[cfg(target_arch = "wasm32")]
    pub fn get(key: &str) -> Option<Vec<u8>> {
        crate::host_kv::get(key)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn set(key: &str, value: &[u8]) -> Result<(), String> {
        crate::host_kv::set(key, value)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn delete(key: &str) {
        crate::host_kv::delete(key)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn list_keys(prefix: &str) -> Vec<String> {
        crate::host_kv::list_keys(prefix)
    }
}

pub mod secrets {
    #[cfg(target_arch = "wasm32")]
    pub fn get(key: &str) -> Option<String> {
        crate::host_secrets::get(key)
    }
}

pub mod config {
    #[cfg(target_arch = "wasm32")]
    pub fn get() -> String {
        crate::host_config::get()
    }
}

pub mod log {
    #[cfg(target_arch = "wasm32")]
    pub use crate::host_log::Level;

    #[cfg(target_arch = "wasm32")]
    pub fn emit(level: Level, message: &str) {
        crate::host_log::log(level, message);
    }
}

pub mod progress {
    #[cfg(target_arch = "wasm32")]
    pub fn report(progress: f64, total: Option<f64>, message: Option<&str>) {
        crate::host_progress::report(progress, total, message);
    }
}

pub mod notify {
    #[cfg(target_arch = "wasm32")]
    pub fn send(title: &str, body: &str) -> Result<(), String> {
        crate::host_notify::notify(title, body)
    }
}

pub mod http {
    #[derive(Debug, Clone)]
    pub struct HttpResponse {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    #[cfg(target_arch = "wasm32")]
    pub fn request(
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, String> {
        use crate::bindings::wasi::http::outgoing_handler;
        use crate::bindings::wasi::http::types::{
            Fields, Method, OutgoingBody, OutgoingRequest, Scheme,
        };
        use crate::bindings::wasi::io::streams::StreamError;

        let (scheme_str, rest) = url
            .split_once("://")
            .ok_or_else(|| "URL must contain scheme".to_string())?;
        let scheme = match scheme_str.to_ascii_lowercase().as_str() {
            "https" => Scheme::Https,
            "http" => Scheme::Http,
            other => Scheme::Other(other.to_string()),
        };
        let (authority, path_with_query) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };

        let header_fields = Fields::new();
        for (k, v) in headers {
            header_fields
                .append(&k.to_string(), &v.as_bytes().to_vec())
                .map_err(|e| format!("invalid header '{k}': {e:?}"))?;
        }

        let req = OutgoingRequest::new(header_fields);
        let parsed_method = match method.to_ascii_uppercase().as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            "HEAD" => Method::Head,
            "PATCH" => Method::Patch,
            other => Method::Other(other.to_string()),
        };
        req.set_method(&parsed_method)
            .map_err(|()| "failed to set method".to_string())?;
        req.set_scheme(Some(&scheme))
            .map_err(|()| "failed to set scheme".to_string())?;
        req.set_authority(Some(authority))
            .map_err(|()| "failed to set authority".to_string())?;
        req.set_path_with_query(Some(path_with_query))
            .map_err(|()| "failed to set path_with_query".to_string())?;

        if let Some(payload) = body {
            let out_body = req
                .body()
                .map_err(|()| "failed to acquire request body".to_string())?;
            let stream = out_body
                .write()
                .map_err(|()| "failed to open request stream".to_string())?;
            for chunk in payload.chunks(4096) {
                stream
                    .blocking_write_and_flush(chunk)
                    .map_err(|e| format!("request write error: {e:?}"))?;
            }
            drop(stream);
            OutgoingBody::finish(out_body, None)
                .map_err(|e| format!("request finish error: {e:?}"))?;
        } else {
            let out_body = req
                .body()
                .map_err(|()| "failed to acquire request body".to_string())?;
            OutgoingBody::finish(out_body, None)
                .map_err(|e| format!("request finish error: {e:?}"))?;
        }

        let future = outgoing_handler::handle(req, None)
            .map_err(|e| format!("http request failed: {e:?}"))?;
        future.subscribe().block();
        let response = future
            .get()
            .ok_or_else(|| "http future empty".to_string())?
            .map_err(|()| "http future error".to_string())?
            .map_err(|e| format!("http error: {e:?}"))?;

        let status = response.status();
        let resp_headers = response
            .headers()
            .entries()
            .into_iter()
            .map(|(k, v)| (k, String::from_utf8_lossy(&v).into_owned()))
            .collect();
        let in_body = response
            .consume()
            .map_err(|()| "failed to consume response body".to_string())?;
        let in_stream = in_body
            .stream()
            .map_err(|()| "failed to open response stream".to_string())?;
        let mut bytes = Vec::new();
        loop {
            match in_stream.blocking_read(8192) {
                Ok(chunk) if chunk.is_empty() => break,
                Ok(chunk) => bytes.extend_from_slice(&chunk),
                Err(StreamError::Closed) => break,
                Err(StreamError::LastOperationFailed(e)) => {
                    return Err(format!("response read error: {}", e.to_debug_string()));
                }
            }
        }
        drop(in_stream);
        let _ = in_body;

        Ok(HttpResponse {
            status,
            headers: resp_headers,
            body: bytes,
        })
    }
}

pub fn text_result(text: impl Into<String>) -> CallResult {
    CallResult {
        content: vec![Content::Text(text.into())],
        structured: None,
        is_error: false,
    }
}

pub fn error_result(text: impl Into<String>) -> CallResult {
    CallResult {
        content: vec![Content::Text(text.into())],
        structured: None,
        is_error: true,
    }
}

#[cfg(target_arch = "wasm32")]
#[macro_export]
macro_rules! export_plugin {
    ($handler:ty) => {
        struct __YadoriPluginExport;

        impl $crate::ToolsGuest for __YadoriPluginExport {
            fn list_tools() -> Vec<$crate::ToolDef> {
                <$handler as $crate::ToolHandler>::list_tools()
            }

            fn call_tool(
                name: String,
                arguments: String,
                ctx: $crate::CallContext,
            ) -> Result<$crate::CallResult, $crate::ToolError> {
                <$handler as $crate::ToolHandler>::call_tool(name, arguments, ctx)
            }
        }

        $crate::bindings::export_bindings!(__YadoriPluginExport with_types_in $crate::bindings);
    };
}

#[cfg(not(target_arch = "wasm32"))]
#[macro_export]
macro_rules! export_plugin {
    ($handler:ty) => {
        const _: () = {
            let _ = <$handler as $crate::ToolHandler>::list_tools;
            let _ = <$handler as $crate::ToolHandler>::call_tool;
        };
    };
}
