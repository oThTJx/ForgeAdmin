//! OpenAI-compatible HTTP provider (DeepSeek/Qwen/Moonshot/vLLM/Ollama/LiteLLM).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::provider::{
    Completion, CompletionRequest, MessageRole, Provider, ProviderError, ToolCall, Usage,
};

/// HTTP client for OpenAI-compatible `/chat/completions`.
pub struct OpenAiCompatProvider {
    pub base_url: String,
    pub api_key: String,
    pub timeout: Duration,
    /// Injected for tests; defaults to `reqwest::Client`.
    client: reqwest::Client,
}

impl OpenAiCompatProvider {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            timeout: Duration::from_secs(60),
            client: reqwest::Client::new(),
        }
    }

    pub fn with_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    fn map_messages(req: &CompletionRequest) -> Vec<Value> {
        req.messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    MessageRole::System => "system",
                    MessageRole::User => "user",
                    MessageRole::Assistant => "assistant",
                    MessageRole::Tool => "tool",
                };
                json!({ "role": role, "content": m.content })
            })
            .collect()
    }

    fn map_tools(req: &CompletionRequest) -> Option<Vec<Value>> {
        if req.tools.is_empty() {
            return None;
        }
        Some(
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
        )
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
    message: ChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChoiceMessage {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<RawToolCall>,
}

#[derive(Debug, Deserialize)]
struct RawToolCall {
    id: String,
    function: RawFunction,
}

#[derive(Debug, Deserialize)]
struct RawFunction {
    name: String,
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct RawUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

impl Provider for OpenAiCompatProvider {
    fn complete<'a>(
        &'a self,
        req: CompletionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Completion, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            let mut body = json!({
                "model": req.model,
                "messages": Self::map_messages(&req),
            });
            if let Some(tools) = Self::map_tools(&req) {
                body["tools"] = Value::Array(tools);
            }
            if let Some(schema) = &req.json_schema {
                body["response_format"] = json!({
                    "type": "json_schema",
                    "json_schema": { "name": "response", "schema": schema }
                });
            }
            if let Some(max) = req.max_tokens {
                body["max_tokens"] = json!(max);
            }

            let url = format!("{}/chat/completions", self.base_url);
            let response = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .timeout(self.timeout)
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
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                return Err(ProviderError::Server(format!("{status}: {text}")));
            }

            let parsed: ChatResponse = response
                .json()
                .await
                .map_err(|e| ProviderError::Invalid(e.to_string()))?;
            let choice = parsed
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| ProviderError::Invalid("empty choices".into()))?;

            let mut tool_calls = Vec::new();
            for tc in choice.message.tool_calls {
                let arguments = serde_json::from_str(&tc.function.arguments)
                    .unwrap_or_else(|_| json!({ "raw": tc.function.arguments }));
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
        })
    }
}
