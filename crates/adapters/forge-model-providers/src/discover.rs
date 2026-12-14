//! Bounded Admin live model discovery (OpenAI-compatible `/models`).

use std::time::Duration;

use forge_model::AuthScheme;
use forge_module_ai_api::{error_codes, AiError};
use forge_secret::SecretString;
use serde_json::Value;

use crate::common::{api_key_header, bearer_auth, plain_header};
use crate::http::{map_provider_http_error, GuardedHttpClient, RedactedHeader};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MODELS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModel {
    pub id: String,
}

/// Probe provider `GET {base}/models` with connection auth.
///
/// Returns at most [`MAX_MODELS`] ids. Body is never echoed into errors.
pub async fn list_openai_compatible_models(
    client: &GuardedHttpClient,
    base_url: &str,
    auth: AuthScheme,
    secret: &SecretString,
) -> Result<Vec<DiscoveredModel>, AiError> {
    let headers = auth_headers(auth, secret)?;
    let (status, _headers, body) = client
        .get_json(base_url, "models", &headers, Some(PROBE_TIMEOUT))
        .await?;
    if !status.is_success() {
        return Err(map_provider_http_error(status, &body));
    }
    parse_openai_models_body(&body)
}

fn auth_headers(auth: AuthScheme, secret: &SecretString) -> Result<Vec<RedactedHeader>, AiError> {
    Ok(match auth {
        AuthScheme::Bearer | AuthScheme::ApiKeyHeader => vec![bearer_auth(secret)],
        AuthScheme::AzureApiKey => vec![api_key_header("api-key", secret)],
        AuthScheme::AnthropicApiKey => vec![
            api_key_header("x-api-key", secret),
            plain_header("anthropic-version", "2023-06-01"),
        ],
    })
}

fn parse_openai_models_body(body: &Value) -> Result<Vec<DiscoveredModel>, AiError> {
    let data = body.get("data").and_then(Value::as_array).ok_or_else(|| {
        AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "models response missing data[]",
        )
    })?;
    let mut out = Vec::new();
    for item in data.iter().take(MAX_MODELS) {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        out.push(DiscoveredModel { id: id.to_string() });
    }
    if out.is_empty() && !data.is_empty() {
        return Err(AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "models response had no usable ids",
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::StatusCode;
    use serde_json::json;

    #[test]
    fn parses_openai_shape() {
        let body = json!({
            "data": [
                { "id": "gpt-4o" },
                { "id": "  " },
                { "object": "model" },
                { "id": "gpt-4o-mini" }
            ]
        });
        let models = parse_openai_models_body(&body).unwrap();
        assert_eq!(
            models,
            vec![
                DiscoveredModel {
                    id: "gpt-4o".into()
                },
                DiscoveredModel {
                    id: "gpt-4o-mini".into()
                }
            ]
        );
    }

    #[test]
    fn rejects_non_success_via_mapper() {
        let err = map_provider_http_error(
            StatusCode::UNAUTHORIZED,
            &json!({ "error": { "message": "bad key" } }),
        );
        assert_eq!(err.code(), error_codes::AI_PROVIDER_AUTH);
    }
}
