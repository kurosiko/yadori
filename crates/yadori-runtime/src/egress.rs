use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use hickory_resolver::TokioResolver;
use http::{HeaderMap, Method, Response, StatusCode, Uri};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use yadori_manifest::Manifest;

pub const MAX_REQUEST_BODY_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_RESPONSE_BODY_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_REQUESTS_PER_CALL: usize = 50;
pub const EGRESS_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EgressError {
    #[error("egress denied: {0}")]
    Denied(String),
    #[error("request limit exceeded ({MAX_REQUESTS_PER_CALL} per call)")]
    TooManyRequests,
    #[error("request body exceeds {MAX_REQUEST_BODY_BYTES} bytes")]
    RequestBodyTooLarge,
    #[error("response body exceeds {MAX_RESPONSE_BODY_BYTES} bytes")]
    ResponseBodyTooLarge,
    #[error("DNS resolution failed for '{host}': {reason}")]
    DnsFailed { host: String, reason: String },
    #[error("upstream HTTP error: {0}")]
    Upstream(String),
    #[error("upstream HTTP request timed out")]
    Timeout,
}

/// Sanitized egress audit entry (no path, query, headers, or body).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressLogEntry {
    pub host: String,
    pub method: String,
    pub status: u16,
    pub req_bytes: usize,
    pub res_bytes: usize,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait DnsResolver: Send + Sync {
    fn resolve<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>, String>>;
}

pub struct HickoryDnsResolver {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    resolver: TokioResolver,
}

impl HickoryDnsResolver {
    pub fn new() -> Result<Self, String> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let resolver = TokioResolver::builder_tokio()
                .map_err(|e| format!("failed to initialize DNS resolver: {e}"))?
                .build()
                .map_err(|e| format!("failed to build DNS resolver: {e}"))?;
            Ok(Self { resolver })
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            Ok(Self {})
        }
    }
}

impl DnsResolver for HickoryDnsResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>, String>> {
        Box::pin(async move {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let lookup = self
                    .resolver
                    .lookup_ip(host)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(lookup.iter().collect())
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                // Avoid `hickory-resolver`'s `ndk_context` requirement on Android and missing
                // `/etc/resolv.conf` inside the iOS app sandbox while still routing through
                // system DNS (bionic/netd on Android, mDNSResponder/getaddrinfo on iOS) so
                // cellular/VPN/Private Relay DNS works and EgressGuard checks and pins every IP.
                let lookup = tokio::net::lookup_host((host, 443))
                    .await
                    .map_err(|e| e.to_string())?;
                let mut ips = Vec::new();
                for addr in lookup {
                    let ip = addr.ip();
                    if !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
                Ok(ips)
            }
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct StaticDnsResolver {
    entries: std::collections::BTreeMap<String, Vec<IpAddr>>,
}

impl StaticDnsResolver {
    pub fn with_entry(mut self, host: impl Into<String>, ips: Vec<IpAddr>) -> Self {
        self.entries.insert(host.into().to_ascii_lowercase(), ips);
        self
    }
}

impl DnsResolver for StaticDnsResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>, String>> {
        let key = host.to_ascii_lowercase();
        let res = self
            .entries
            .get(&key)
            .cloned()
            .ok_or_else(|| format!("no DNS record for {key}"));
        Box::pin(async move { res })
    }
}

pub struct OutgoingHttpRequest {
    pub method: Method,
    pub uri: Uri,
    pub host: String,
    pub port: u16,
    pub resolved_ip: IpAddr,
    pub headers: HeaderMap,
    pub body: Bytes,
}

pub trait HttpBackend: Send + Sync {
    fn send<'a>(
        &'a self,
        req: OutgoingHttpRequest,
    ) -> BoxFuture<'a, Result<Response<Bytes>, EgressError>>;
}

fn build_webpki_rustls_config(alpn: &[&[u8]]) -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("aws_lc_rs supports default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    cfg
}

pub struct ReqwestHttpBackend;

impl HttpBackend for ReqwestHttpBackend {
    fn send<'a>(
        &'a self,
        req: OutgoingHttpRequest,
    ) -> BoxFuture<'a, Result<Response<Bytes>, EgressError>> {
        Box::pin(async move {
            let addr = SocketAddr::new(req.resolved_ip, req.port);
            let client = reqwest::Client::builder()
                .tls_backend_preconfigured(build_webpki_rustls_config(&[b"h2", b"http/1.1"]))
                .redirect(Policy::none())
                .timeout(EGRESS_TIMEOUT)
                .resolve(&req.host, addr)
                .build()
                .map_err(|e| EgressError::Upstream(e.to_string()))?;

            let mut builder = client.request(req.method, req.uri.to_string());
            for (name, val) in &req.headers {
                if name != http::header::HOST {
                    builder = builder.header(name, val);
                }
            }
            if !req.body.is_empty() {
                builder = builder.body(req.body);
            }
            let mut resp = builder.send().await.map_err(|e| {
                if e.is_timeout() {
                    EgressError::Timeout
                } else {
                    EgressError::Upstream(e.to_string())
                }
            })?;

            let status = resp.status();
            let headers = resp.headers().clone();
            let mut body_buf = Vec::new();
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| EgressError::Upstream(e.to_string()))?
            {
                if body_buf.len() + chunk.len() > MAX_RESPONSE_BODY_BYTES {
                    return Err(EgressError::ResponseBodyTooLarge);
                }
                body_buf.extend_from_slice(&chunk);
            }

            let mut out = Response::builder().status(status);
            for (k, v) in &headers {
                out = out.header(k, v);
            }
            out.body(Bytes::from(body_buf))
                .map_err(|e| EgressError::Upstream(e.to_string()))
        })
    }
}

pub type MockHandler =
    Arc<dyn Fn(&OutgoingHttpRequest) -> Result<Response<Bytes>, EgressError> + Send + Sync>;

pub struct MockHttpBackend {
    handler: MockHandler,
}

impl MockHttpBackend {
    pub fn new(handler: MockHandler) -> Self {
        Self { handler }
    }
}

impl HttpBackend for MockHttpBackend {
    fn send<'a>(
        &'a self,
        req: OutgoingHttpRequest,
    ) -> BoxFuture<'a, Result<Response<Bytes>, EgressError>> {
        let res = (self.handler)(&req);
        Box::pin(async move { res })
    }
}

/// Checks whether an IP address is safe for outbound plugin egress.
/// Rejects loopback, RFC1918 private, link-local, CGNAT, multicast, unspecified,
/// broadcast, documentation/reserved, IPv6 ULA, and IPv4-mapped IPv6 targeting any of those.
pub fn is_globally_routable_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_globally_routable_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_globally_routable_v4(v4);
            }
            is_globally_routable_v6(v6)
        }
    }
}

fn is_globally_routable_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
    {
        return false;
    }
    // 0.0.0.0/8 ("this network")
    if o[0] == 0 {
        return false;
    }
    // 100.64.0.0/10 (CGNAT / RFC 6598)
    if o[0] == 100 && (64..=127).contains(&o[1]) {
        return false;
    }
    // 198.18.0.0/15 (benchmarking)
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    // 240.0.0.0/4 (reserved)
    if o[0] >= 240 {
        return false;
    }
    true
}

fn is_globally_routable_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    // Unique local fc00::/7
    if (s[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // Link-local fe80::/10
    if (s[0] & 0xffc0) == 0xfe80 {
        return false;
    }
    // Documentation 2001:db8::/32
    if s[0] == 0x2001 && s[1] == 0x0db8 {
        return false;
    }
    true
}

pub struct EgressGuard {
    manifest: Arc<Manifest>,
    dns: Arc<dyn DnsResolver>,
    backend: Arc<dyn HttpBackend>,
    request_count: Mutex<usize>,
    logs: Mutex<Vec<EgressLogEntry>>,
}

impl EgressGuard {
    pub fn new(
        manifest: Arc<Manifest>,
        dns: Arc<dyn DnsResolver>,
        backend: Arc<dyn HttpBackend>,
    ) -> Self {
        Self {
            manifest,
            dns,
            backend,
            request_count: Mutex::new(0),
            logs: Mutex::new(Vec::new()),
        }
    }

    pub fn take_logs(&self) -> Vec<EgressLogEntry> {
        let mut logs = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *logs)
    }

    pub async fn execute(
        &self,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response<Bytes>, EgressError> {
        // 1. Per-call request cap
        {
            let mut count = self.request_count.lock().unwrap_or_else(|e| e.into_inner());
            if *count >= MAX_REQUESTS_PER_CALL {
                return Err(EgressError::TooManyRequests);
            }
            *count += 1;
        }

        // 2. Body cap
        if body.len() > MAX_REQUEST_BODY_BYTES {
            return Err(EgressError::RequestBodyTooLarge);
        }

        // 3. Scheme, host, port validation against manifest
        let scheme = uri
            .scheme_str()
            .ok_or_else(|| EgressError::Denied("missing scheme".into()))?;
        if !scheme.eq_ignore_ascii_case("https") {
            return Err(EgressError::Denied(format!(
                "scheme '{scheme}' forbidden; only https is allowed"
            )));
        }
        let host_raw = uri
            .host()
            .ok_or_else(|| EgressError::Denied("missing host".into()))?;
        let host = host_raw.trim_matches(['[', ']']).to_ascii_lowercase();
        let port = uri.port_u16().unwrap_or(443);

        if host.parse::<IpAddr>().is_ok() {
            return Err(EgressError::Denied(format!(
                "IP literal '{host}' forbidden"
            )));
        }
        if host == "localhost" || host.ends_with(".localhost") {
            return Err(EgressError::Denied("localhost forbidden".into()));
        }
        if !self.manifest.network_allows("https", &host, port) {
            return Err(EgressError::Denied(format!(
                "host '{host}:{port}' not permitted by manifest"
            )));
        }

        // 4. DNS resolution and check ALL returned IPs
        let ips = self
            .dns
            .resolve(&host)
            .await
            .map_err(|reason| EgressError::DnsFailed {
                host: host.clone(),
                reason,
            })?;
        if ips.is_empty() {
            return Err(EgressError::DnsFailed {
                host,
                reason: "empty DNS answer".into(),
            });
        }
        for ip in &ips {
            if !is_globally_routable_ip(*ip) {
                return Err(EgressError::Denied(format!(
                    "resolved IP '{ip}' for '{host}' is non-public"
                )));
            }
        }
        let pinned_ip = ips[0];
        let req_bytes = body.len();
        let method_str = method.to_string();

        // 5. Execute pinned request (no redirects followed)
        let resp = self
            .backend
            .send(OutgoingHttpRequest {
                method,
                uri,
                host: host.clone(),
                port,
                resolved_ip: pinned_ip,
                headers,
                body,
            })
            .await?;

        if resp.body().len() > MAX_RESPONSE_BODY_BYTES {
            return Err(EgressError::ResponseBodyTooLarge);
        }

        // 6. Sanitized egress audit log (no path/query)
        let entry = EgressLogEntry {
            host,
            method: method_str,
            status: resp.status().as_u16(),
            req_bytes,
            res_bytes: resp.body().len(),
        };
        let mut logs = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        logs.push(entry);

        Ok(resp)
    }
}

pub fn egress_error_to_wasi_http(err: &EgressError) -> wasmtime_wasi_http::Error {
    match err {
        EgressError::Denied(_) | EgressError::TooManyRequests => {
            wasmtime_wasi_http::Error::HttpRequestDenied
        }
        EgressError::RequestBodyTooLarge => {
            wasmtime_wasi_http::Error::HttpRequestBodySize(Some(MAX_REQUEST_BODY_BYTES as u64))
        }
        EgressError::ResponseBodyTooLarge => {
            wasmtime_wasi_http::Error::HttpResponseBodySize(Some(MAX_RESPONSE_BODY_BYTES as u64))
        }
        EgressError::DnsFailed { .. } => wasmtime_wasi_http::Error::DnsError {
            rcode: None,
            info_code: None,
        },
        EgressError::Timeout => wasmtime_wasi_http::Error::ConnectionReadTimeout,
        EgressError::Upstream(_) => wasmtime_wasi_http::Error::DestinationUnavailable,
    }
}

pub fn status_is_redirect(status: StatusCode) -> bool {
    status.is_redirection()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_global_routability_rules() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.254",
            "0.0.0.0",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.5",
            "::ffff:169.254.169.254",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(!is_globally_routable_ip(ip), "{blocked} must be blocked");
        }
        for allowed in [
            "93.184.216.34",
            "1.1.1.1",
            "2606:2800:220:1:248:1893:25c8:1946",
        ] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(is_globally_routable_ip(ip), "{allowed} must be allowed");
        }
    }
}
