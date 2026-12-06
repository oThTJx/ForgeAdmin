//! OpenAI-compatible chat completions (DeepSeek/Qwen/Moonshot/vLLM/Ollama/…).

use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::provider::{
    Completion, CompletionRequest, Message, MessageRole, Provider, ProviderError, ProviderFuture,
    ToolCall, Usage,
};
use crate::ProviderConfig;

/// HTTP client for OpenAI-compatible `/v1/chat/completions`.
pub struct OpenAiCompatProvider {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
}

impl OpenAiCompatProvider {
    pub fn new(config: &ProviderConfig, api_key: impl Into<String>) -> Result<Self, ProviderError> {
        Self::with_base_url(&config.base_url, api_key)
    }

    pub fn with_base_url(
        base_url: &str,
        api_key: impl Into<String>,
    ) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| ProviderError::Invalid(e.to_string()))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.into(),
        })
    }

    /// Build from env using `api_key_env` (keys never hardcoded).
    pub fn from_config(config: &ProviderConfig) -> Result<Self, ProviderError> {
        let key = std::env::var(&config.api_key_env).map_err(|_| {
            ProviderError::Invalid(format!(
                "missing env `{}` for OpenAI-compatible provider",
                config.api_key_env
            ))
        })?;
        Self::new(config, key)
    }

    /// Prefer top-level / provider `gateway_url` when set (Plan 3A Task 6).
    pub fn from_ai_config(
        ai: &crate::AiConfig,
        provider_name: &str,
    ) -> Result<Self, ProviderError> {
        let config = ai
            .providers
            .get(provider_name)
            .ok_or_else(|| ProviderError::Invalid(format!("unknown provider `{provider_name}`")))?;
        let key = std::env::var(&config.api_key_env).map_err(|_| {
            ProviderError::Invalid(format!(
                "missing env `{}` for OpenAI-compatible provider",
                config.api_key_env
            ))
        })?;
        let base = ai
            .effective_base_url(provider_name)
            .map_err(|e| ProviderError::Invalid(e.to_string()))?;
        Self::with_base_url(&base, key)
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Raw key (may be empty when vault HotSwap is expected to supply credentials).
    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }
}

impl Provider for OpenAiCompatProvider {
    fn complete<'a>(&'a self, req: CompletionRequest) -> ProviderFuture<'a> {
        Box::pin(async move { self.complete_inner(req).await })
    }
}

impl OpenAiCompatProvider {
    async fn complete_inner(&self, req: CompletionRequest) -> Result<Completion, ProviderError> {
        let body = build_request_body(&req);
        let response = self
            .client
            .post(self.endpoint())
            .bearer_auth(&self.api_key)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    ProviderError::Timeout
                } else {
                    ProviderError::Server(e.to_string())
                }
            })?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err(ProviderError::RateLimited);
        }
        let text = response
            .text()
            .await
            .map_err(|e| ProviderError::Server(e.to_string()))?;
        if !status.is_success() {
            return Err(ProviderError::Server(format!("{status}: {text}")));
        }
        parse_completion(&text)
    }
}

fn build_request_body(req: &CompletionRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| match m.role {
            MessageRole::Tool => json!({
                "role": "tool",
                "content": m.content,
                "tool_call_id": m.tool_call_id,
            }),
            _ => json!({
                "role": role_str(m.role),
                "content": m.content,
            }),
        })
        .collect();

    let mut body = json!({
        "model": req.model,
        "messages": messages,
    });
    if let Some(max) = req.max_tokens {
        body["max_tokens"] = json!(max);
    }
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect(),
        );
    }
    if let Some(schema) = &req.json_schema {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": "forge", "schema": schema }
        });
    }
    body
}

fn role_str(role: MessageRole) -> &'static str {
    match role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::Tool => "tool",
    }
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<RawUsage>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: RawMessage,
}

#[derive(Debug, Deserialize)]
struct RawMessage {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<RawToolCall>,
}

#[derive(Debug, Deserialize)]
struct RawToolCall {
    id: String,
    #[serde(default)]
    function: RawFunction,
}

#[derive(Debug, Deserialize, Default)]
struct RawFunction {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct RawUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

pub(crate) fn parse_completion(raw: &str) -> Result<Completion, ProviderError> {
    let parsed: ChatResponse =
        serde_json::from_str(raw).map_err(|e| ProviderError::Invalid(e.to_string()))?;
    let choice = parsed
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| ProviderError::Invalid("empty choices".into()))?;
    let mut tool_calls = Vec::new();
    for tc in choice.message.tool_calls {
        let arguments = if tc.function.arguments.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&tc.function.arguments)
                .unwrap_or_else(|_| json!({ "raw": tc.function.arguments }))
        };
        tool_calls.push(ToolCall {
            id: tc.id,
            name: tc.function.name,
            arguments,
        });
    }
    let usage = parsed
        .usage
        .map(|u| Usage {
            input_tokens: u.prompt_tokens,
            output_tokens: u.completion_tokens,
        })
        .unwrap_or_default();
    Ok(Completion {
        content: choice.message.content.unwrap_or_default(),
        tool_calls,
        usage,
    })
}

/// Helper for tests / mapping without HTTP.
pub fn message(role: MessageRole, content: impl Into<String>) -> Message {
    Message {
        role,
        content: content.into(),
        tool_call_id: None,
    }
}
