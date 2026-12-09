//! Guarded HTTP client for provider adapters (no redirects, bounded bodies).

use std::time::Duration;

use forge_module_ai_api::{AiError, ProviderFeedback, error_codes};
use forge_secret::SecretString;
use http::HeaderMap;
use reqwest::{Client, Method, Response, StatusCode};
use serde_json::Value;
use url::Url;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct EgressPolicy {
    /// When false, private/loopback hosts are rejected.
    pub allow_private: bool,
}

impl Default for EgressPolicy {
    fn default() -> Self {
        Self {
            allow_private: false,
        }
    }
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

#[derive(Clone)]
pub struct GuardedHttpClient {
    client: Client,
    policy: EgressPolicy,
}

impl GuardedHttpClient {
    pub fn new(policy: EgressPolicy) -> Result<Self, AiError> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(DEFAULT_TIMEOUT)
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
        let url = Url::parse(base_url).map_err(|e| {
            AiError::new(error_codes::AI_INVALID_REQUEST, format!("invalid base url: {e}"))
        })?;
        match url.scheme() {
            "http" | "https" => {}
            other => {
                return Err(AiError::new(
                    error_codes::AI_INVALID_REQUEST,
                    format!("unsupported url scheme `{other}`"),
                ));
            }
        }
        if let Some(host) = url.host_str() {
            if !self.policy.allow_private && is_private_or_loopback(host) {
                return Err(AiError::new(
                    error_codes::AI_INVALID_REQUEST,
                    format!("private/loopback host `{host}` is not allowed"),
                ));
            }
        }
        Ok(url)
    }

    pub async fn post_json(
        &self,
        base_url: &str,
        path: &str,
        auth: &RedactedHeader,
        body: &Value,
        deadline: Option<Duration>,
    ) -> Result<(StatusCode, HeaderMap, Value), AiError> {
        let base = self.validate_base_url(base_url)?;
        let url = base
            .join(path.trim_start_matches('/'))
            .map_err(|e| AiError::new(error_codes::AI_INVALID_REQUEST, e.to_string()))?;

        let mut req = self
            .client
            .request(Method::POST, url)
            .header(auth.name.as_str(), auth.value.reveal())
            .header(http::header::CONTENT_TYPE, "application/json")
            .header(http::header::ACCEPT, "application/json")
            .json(body);
        if let Some(timeout) = deadline {
            req = req.timeout(timeout);
        }

        let response = req.send().await.map_err(map_reqwest_error)?;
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
        AiError::new(error_codes::AI_DEADLINE_EXCEEDED, "provider request timed out")
    } else if err.is_connect() {
        AiError::new(error_codes::AI_PROVIDER_UNAVAILABLE, err.to_string())
    } else {
        AiError::new(error_codes::AI_PROVIDER_UNAVAILABLE, err.to_string())
    }
}

fn is_private_or_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

/// Helper for adapters that need raw response + feedback.
pub async fn read_json_response(response: Response) -> Result<(StatusCode, HeaderMap, Value), AiError> {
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
