//! Guarded HTTP client for provider adapters (no redirects, bounded bodies).

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use forge_model::{is_blocked_egress_ip, validate_base_url as validate_egress_base_url};
use forge_module_ai_api::{error_codes, AiError, ProviderFeedback};
use forge_secret::SecretString;
use futures_util::Stream;
use futures_util::StreamExt;
use http::HeaderMap;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, Method, Response, StatusCode};
use serde_json::Value;
use url::Url;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_SSE_BYTES: usize = 32 * 1024 * 1024;
const MAX_ERROR_MESSAGE_CHARS: usize = 200;

pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, AiError>> + Send>>;

#[derive(Debug, Clone, Default)]
pub struct EgressPolicy {
    /// When false, private/loopback hosts are rejected.
    pub allow_private: bool,
}

/// Authorization header that redacts in Debug.
#[derive(Clone)]
pub struct RedactedHeader {
    pub name: String,
    pub value: SecretString,
}

impl std::fmt::Debug for RedactedHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedactedHeader")
            .field("name", &self.name)
            .field("value", &self.value)
            .finish()
    }
}

/// Resolves once, rejects blocked addresses, and returns the pinned set.
///
/// Public for harness coverage of connect-time SSRF checks.
pub struct GuardedDnsResolver {
    pub allow_private: bool,
}

impl Resolve for GuardedDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let allow_private = self.allow_private;
        Box::pin(async move {
            let lookup = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?;
            let mut addrs: Vec<SocketAddr> = lookup.collect();
            if !allow_private {
                for addr in &addrs {
                    if is_blocked_egress_ip(addr.ip()) {
                        return Err(format!(
                            "private/loopback host `{host}` is not allowed after DNS"
                        )
                        .into());
                    }
                }
            }
            // Stable order for pin determinism.
            addrs.sort_by_key(|a| (a.ip().to_string(), a.port()));
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

#[derive(Clone)]
pub struct GuardedHttpClient {
    client: Client,
    policy: EgressPolicy,
}

impl GuardedHttpClient {
    pub fn new(policy: EgressPolicy) -> Result<Self, AiError> {
        let resolver = Arc::new(GuardedDnsResolver {
            allow_private: policy.allow_private,
        });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(DEFAULT_TIMEOUT)
            .dns_resolver(resolver)
            .build()
            .map_err(|e| AiError::new(error_codes::AI_PROVIDER_UNAVAILABLE, e.to_string()))?;
        Ok(Self { client, policy })
    }

    pub fn with_test_policy() -> Result<Self, AiError> {
        Self::new(EgressPolicy {
            allow_private: true,
        })
    }

    pub fn validate_base_url(&self, base_url: &str) -> Result<Url, AiError> {
        validate_egress_base_url(base_url, self.policy.allow_private)
    }

    pub async fn post_json(
        &self,
        base_url: &str,
        path: &str,
        headers: &[RedactedHeader],
        body: &Value,
        deadline: Option<Duration>,
    ) -> Result<(StatusCode, HeaderMap, Value), AiError> {
        let response = self
            .send_json(
                Method::POST,
                base_url,
                path,
                headers,
                Some(body),
                deadline,
                "application/json",
            )
            .await?;
        read_json_response(response).await
    }

    /// GET JSON (Admin probes such as OpenAI-compatible `/models`).
    pub async fn get_json(
        &self,
        base_url: &str,
        path: &str,
        headers: &[RedactedHeader],
        deadline: Option<Duration>,
    ) -> Result<(StatusCode, HeaderMap, Value), AiError> {
        let response = self
            .send_json(
                Method::GET,
                base_url,
                path,
                headers,
                None,
                deadline,
                "application/json",
            )
            .await?;
        read_json_response(response).await
    }

    /// POST JSON and return a bounded byte stream (SSE / chunked).
    ///
    /// Caller must validate HTTP status before consuming the body as events.
    pub async fn post_stream(
        &self,
        base_url: &str,
        path: &str,
        headers: &[RedactedHeader],
        body: &Value,
        deadline: Option<Duration>,
    ) -> Result<(StatusCode, HeaderMap, ByteStream), AiError> {
        let response = self
            .send_json(
                Method::POST,
                base_url,
                path,
                headers,
                Some(body),
                deadline,
                "text/event-stream",
            )
            .await?;
        let status = response.status();
        let resp_headers = response.headers().clone();
        let stream: ByteStream = Box::pin(
            response
                .bytes_stream()
                .map(|item| item.map_err(map_reqwest_error)),
        );
        Ok((status, resp_headers, Box::pin(bounded_byte_stream(stream))))
    }

    async fn send_json(
        &self,
        method: Method,
        base_url: &str,
        path: &str,
        headers: &[RedactedHeader],
        body: Option<&Value>,
        deadline: Option<Duration>,
        accept: &str,
    ) -> Result<Response, AiError> {
        let mut base = self.validate_base_url(base_url)?;
        // `Url::join` replaces the final path segment unless the base ends with `/`
        // (e.g. `…/v1` + `models` → `…/models`). Keep provider `/v1` prefixes intact.
        if !base.path().ends_with('/') {
            let path = base.path().to_string();
            base.set_path(&format!("{path}/"));
        }
        let url = base
            .join(path.trim_start_matches('/'))
            .map_err(|e| AiError::new(error_codes::AI_INVALID_REQUEST, e.to_string()))?;

        let mut req = self
            .client
            .request(method, url)
            .header(http::header::ACCEPT, accept);
        if body.is_some() {
            req = req.header(http::header::CONTENT_TYPE, "application/json");
        }
        if let Some(body) = body {
            req = req.json(body);
        }
        for header in headers {
            req = req.header(header.name.as_str(), header.value.reveal());
        }
        if let Some(timeout) = deadline {
            req = req.timeout(timeout);
        }
        req.send().await.map_err(map_reqwest_error)
    }
}

fn bounded_byte_stream(stream: ByteStream) -> impl Stream<Item = Result<Bytes, AiError>> + Send {
    futures_util::stream::unfold((stream, 0usize), |(mut stream, mut total)| async move {
        match stream.next().await {
            None => None,
            Some(Err(err)) => Some((Err(err), (stream, total))),
            Some(Ok(chunk)) => {
                total = total.saturating_add(chunk.len());
                if total > MAX_SSE_BYTES {
                    Some((
                        Err(AiError::new(
                            error_codes::AI_INVALID_PROVIDER_RESPONSE,
                            "sse body exceeds size limit",
                        )),
                        (stream, total),
                    ))
                } else {
                    Some((Ok(chunk), (stream, total)))
                }
            }
        }
    })
}

/// Map provider HTTP status + short error metadata to a stable `AiError`.
/// Never embeds raw response bodies (may contain secrets or user content).
pub fn map_provider_http_error(status: StatusCode, body: &Value) -> AiError {
    let code = provider_error_code(body);
    let message = provider_error_message(body);
    let lowered = format!(
        "{} {}",
        code.as_deref().unwrap_or(""),
        message.to_ascii_lowercase()
    );

    if looks_like_content_filter(&lowered) {
        return AiError::new(error_codes::AI_PROVIDER_CONTENT_FILTER, message);
    }
    if looks_like_context_too_long(&lowered) {
        return AiError::new(error_codes::AI_CONTEXT_TOO_LONG, message);
    }

    match status.as_u16() {
        401 | 403 => AiError::new(error_codes::AI_PROVIDER_AUTH, message),
        408 | 504 => AiError::new(error_codes::AI_DEADLINE_EXCEEDED, message),
        429 => AiError::new(error_codes::AI_RATE_LIMITED, message),
        400 | 422 => AiError::new(error_codes::AI_INVALID_REQUEST, message),
        404 | 405 | 501 => AiError::new(error_codes::AI_UNSUPPORTED_OPERATION, message),
        402 => AiError::new(error_codes::AI_QUOTA_EXHAUSTED, message),
        s if (500..600).contains(&s) => AiError::new(error_codes::AI_PROVIDER_UNAVAILABLE, message),
        _ => AiError::new(error_codes::AI_INVALID_PROVIDER_RESPONSE, message),
    }
}

fn provider_error_code(body: &Value) -> Option<String> {
    body.pointer("/error/code")
        .or_else(|| body.pointer("/error/type"))
        .or_else(|| body.pointer("/code"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

fn provider_error_message(body: &Value) -> String {
    let raw = body
        .pointer("/error/message")
        .or_else(|| body.pointer("/message"))
        .and_then(|v| v.as_str())
        .unwrap_or("provider returned an error");
    if raw.chars().count() > MAX_ERROR_MESSAGE_CHARS {
        let truncated: String = raw.chars().take(MAX_ERROR_MESSAGE_CHARS).collect();
        format!("{truncated}…")
    } else {
        raw.to_string()
    }
}

fn looks_like_content_filter(text: &str) -> bool {
    text.contains("content_filter")
        || text.contains("content filter")
        || (text.contains("safety") && (text.contains("blocked") || text.contains("policy")))
}

fn looks_like_context_too_long(text: &str) -> bool {
    text.contains("context_length")
        || text.contains("context length")
        || text.contains("maximum context")
        || text.contains("too many tokens")
}

pub fn normalize_rate_limit_headers(headers: &HeaderMap) -> ProviderFeedback {
    let mut feedback = ProviderFeedback::default();
    if let Some(v) = header_str(headers, "retry-after") {
        if let Ok(secs) = v.parse::<u64>() {
            feedback.retry_after_ms = Some(secs.saturating_mul(1000));
        }
    }
    feedback.remaining_requests = header_u64(
        headers,
        &[
            "x-ratelimit-remaining-requests",
            "x-ratelimit-remaining",
            "anthropic-ratelimit-requests-remaining",
        ],
    );
    feedback.remaining_tokens = header_u64(
        headers,
        &[
            "x-ratelimit-remaining-tokens",
            "anthropic-ratelimit-tokens-remaining",
        ],
    );
    feedback
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn header_u64(headers: &HeaderMap, names: &[&str]) -> Option<u64> {
    for name in names {
        if let Some(raw) = header_str(headers, name) {
            if let Ok(v) = raw.parse::<u64>() {
                return Some(v);
            }
        }
    }
    None
}

fn map_reqwest_error(err: reqwest::Error) -> AiError {
    if err.is_timeout() {
        return AiError::new(
            error_codes::AI_DEADLINE_EXCEEDED,
            "provider request timed out",
        );
    }
    if error_chain_contains(&err, "private/loopback") {
        return AiError::new(
            error_codes::AI_INVALID_REQUEST,
            "private/loopback host is not allowed after DNS",
        );
    }
    AiError::new(error_codes::AI_PROVIDER_UNAVAILABLE, err.to_string())
}

fn error_chain_contains(err: &dyn std::error::Error, needle: &str) -> bool {
    let mut current: Option<&dyn std::error::Error> = Some(err);
    while let Some(e) = current {
        if e.to_string().contains(needle) {
            return true;
        }
        current = e.source();
    }
    false
}

/// Helper for adapters that need raw response + feedback.
pub async fn read_json_response(
    response: Response,
) -> Result<(StatusCode, HeaderMap, Value), AiError> {
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.map_err(map_reqwest_error)?;
    if bytes.len() > MAX_BODY_BYTES {
        return Err(AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "response body exceeds size limit",
        ));
    }
    let json: Value = serde_json::from_slice(&bytes).map_err(|e| {
        AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            format!("invalid json body: {e}"),
        )
    })?;
    Ok((status, headers, json))
}
