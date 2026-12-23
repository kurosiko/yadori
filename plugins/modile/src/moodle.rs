use serde::Deserialize;
use serde_json::Value;
use std::fmt;

pub const TOKEN_ENDPOINT: &str = "login/token.php";
pub const SERVICE_ENDPOINT: &str = "webservice/rest/server.php";
pub const DEFAULT_SERVICE_SHORTNAME: &str = "moodle_mobile_app";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoodleError {
    InvalidConfig(&'static str),
    NotConfigured(&'static str),
    Http(u16),
    Moodle {
        code: String,
        exception: Option<String>,
    },
    Transport(String),
    Decode,
}

impl MoodleError {
    pub fn is_token_rejected(&self) -> bool {
        matches!(
            self,
            Self::Moodle { code, .. }
                if matches!(code.as_str(), "invalidtoken" | "expiredtoken")
        )
    }

    /// Moodle's REST auth layer rejects the token before executing the activity
    /// function. Activity-level exceptions must not trigger write-tool retries.
    pub fn is_pre_dispatch_rejection(&self) -> bool {
        self.is_token_rejected()
            && matches!(
                self,
                Self::Moodle { exception: Some(ex), .. } if ex == "webservice_access_exception"
            )
    }

    pub fn auth_failure_kind(&self) -> yadori_plugin_sdk::auth::AuthFailureKind {
        if self.is_pre_dispatch_rejection() {
            yadori_plugin_sdk::auth::AuthFailureKind::PreDispatchTokenRejected
        } else if self.is_token_rejected() {
            yadori_plugin_sdk::auth::AuthFailureKind::TokenRejected
        } else {
            yadori_plugin_sdk::auth::AuthFailureKind::NotAuth
        }
    }
}

impl fmt::Display for MoodleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include response bodies, URLs, or wstoken values in errors.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid Moodle configuration: {msg}"),
            Self::NotConfigured(msg) => write!(f, "Moodle plugin not configured: {msg}"),
            Self::Http(status) => write!(f, "Moodle returned HTTP {status}"),
            Self::Moodle { code, .. } => write!(f, "Moodle rejected the request ({code})"),
            Self::Transport(msg) => write!(f, "Moodle transport failed: {msg}"),
            Self::Decode => f.write_str("invalid Moodle JSON response"),
        }
    }
}

pub trait MoodleHttp {
    fn post_form(&self, url: &str, form: &[(String, String)]) -> Result<(u16, Vec<u8>), String>;
}

#[derive(Debug, Deserialize)]
struct MoodleExceptionBody {
    exception: Option<String>,
    errorcode: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LoginTokenResponse {
    token: Option<String>,
    errorcode: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MoodleCredentials {
    pub token: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl MoodleCredentials {
    pub fn static_token(&self) -> Option<&str> {
        self.token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn has_password_credentials(&self) -> bool {
        let has_user = self
            .username
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_pass = self.password.as_deref().is_some_and(|s| !s.is_empty());
        has_user && has_pass
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModileConfig {
    pub base_url: String,
    #[serde(default)]
    pub service: Option<String>,
}

impl ModileConfig {
    pub fn normalized_base_url(&self) -> Result<String, MoodleError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(MoodleError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(char::is_whitespace)
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(MoodleError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(MoodleError::InvalidConfig("base_url host is empty"));
        }
        Ok(trimmed.to_string())
    }

    pub fn service_shortname(&self) -> &str {
        self.service
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SERVICE_SHORTNAME)
    }
}

pub fn encode_form(fields: &[(String, String)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in fields.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode_into(k, &mut out);
        out.push('=');
        percent_encode_into(v, &mut out);
    }
    out
}

fn percent_encode_into(input: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
}

pub fn fetch_login_token(
    config: &ModileConfig,
    creds: &MoodleCredentials,
    http: &dyn MoodleHttp,
) -> Result<String, MoodleError> {
    let username = creds
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let password = creds.password.as_deref().filter(|s| !s.is_empty());
    let (Some(username), Some(password)) = (username, password) else {
        return Err(MoodleError::NotConfigured(
            "secret 'moodle_token' (or both 'moodle_username' and 'moodle_password') is required",
        ));
    };

    let base = config.normalized_base_url()?;
    let url = format!("{base}/{TOKEN_ENDPOINT}");
    let form = vec![
        ("username".to_string(), username.to_string()),
        ("password".to_string(), password.to_string()),
        (
            "service".to_string(),
            config.service_shortname().to_string(),
        ),
    ];
    let (status, body) = http.post_form(&url, &form).map_err(|e| {
        MoodleError::Transport(yadori_plugin_sdk::auth::redact_secrets(&e, &[password]))
    })?;
    if !(200..300).contains(&status) {
        return Err(MoodleError::Http(status));
    }
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(MoodleError::Decode);
    }
    let parsed: LoginTokenResponse =
        serde_json::from_slice(&body).map_err(|_| MoodleError::Decode)?;
    if let Some(tok) = parsed.token.filter(|t| !t.trim().is_empty()) {
        return Ok(tok);
    }
    if parsed.error.is_some() || parsed.errorcode.is_some() {
        return Err(MoodleError::Moodle {
            code: parsed
                .errorcode
                .unwrap_or_else(|| "invalidlogin".to_string()),
            exception: None,
        });
    }
    Err(MoodleError::Decode)
}

pub fn resolve_token(
    config: &ModileConfig,
    creds: &MoodleCredentials,
    http: &dyn MoodleHttp,
) -> Result<String, MoodleError> {
    if let Some(tok) = creds.static_token() {
        return Ok(tok.to_string());
    }
    fetch_login_token(config, creds, http)
}

pub fn call_function(
    config: &ModileConfig,
    token: &str,
    wsfunction: &str,
    params: Vec<(String, String)>,
    http: &dyn MoodleHttp,
) -> Result<Value, MoodleError> {
    let base = config.normalized_base_url()?;
    let url = format!("{base}/{SERVICE_ENDPOINT}");
    let mut form = vec![
        ("wstoken".to_string(), token.to_string()),
        ("wsfunction".to_string(), wsfunction.to_string()),
        ("moodlewsrestformat".to_string(), "json".to_string()),
    ];
    form.extend(params);

    let (status, body) = http.post_form(&url, &form).map_err(|e| {
        MoodleError::Transport(yadori_plugin_sdk::auth::redact_secrets(&e, &[token]))
    })?;
    if !(200..300).contains(&status) {
        return Err(MoodleError::Http(status));
    }
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(MoodleError::Decode);
    }
    if let Ok(err) = serde_json::from_slice::<MoodleExceptionBody>(&body)
        && (err.exception.is_some() || err.error.is_some())
    {
        return Err(MoodleError::Moodle {
            code: err.errorcode.unwrap_or_else(|| "unknownerror".to_string()),
            exception: err.exception,
        });
    }
    serde_json::from_slice::<Value>(&body).map_err(|_| MoodleError::Decode)
}

pub fn push_indexed<T: ToString>(
    params: &mut Vec<(String, String)>,
    key: &str,
    values: impl Iterator<Item = T>,
) {
    for (idx, val) in values.enumerate() {
        params.push((format!("{key}[{idx}]"), val.to_string()));
    }
}

pub fn push_name_values(
    params: &mut Vec<(String, String)>,
    prefix: &str,
    values: &[(String, String)],
) {
    for (idx, (name, value)) in values.iter().enumerate() {
        params.push((format!("{prefix}[{idx}][name]"), name.clone()));
        params.push((format!("{prefix}[{idx}][value]"), value.clone()));
    }
}
