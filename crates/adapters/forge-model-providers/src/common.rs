//! Shared request/response helpers for compiled protocol adapters.

use std::collections::BTreeMap;
use std::pin::Pin;

use forge_model::{AdapterCall, AdapterStreamEvent};
use forge_module_ai_api::{
    error_codes, AiError, ChatItem, ChatRequest, ContentPart, MessageRole, ModelOutput,
    ModelRequest, ProviderFeedback, Usage,
};
use forge_secret::SecretString;
use futures_util::StreamExt;
use http::HeaderMap;
use serde_json::{json, Map, Value};

use crate::http::{ByteStream, RedactedHeader};

pub fn expect_chat(request: &ModelRequest) -> Result<&ChatRequest, AiError> {
    match request {
        ModelRequest::Chat(chat) => Ok(chat),
        other => Err(AiError::unsupported_operation(other.operation_kind())),
    }
}

pub fn bearer_auth(secret: &SecretString) -> RedactedHeader {
    let raw = secret.reveal();
    let value = if raw.starts_with("Bearer ") {
        raw.to_string()
    } else {
        format!("Bearer {raw}")
    };
    RedactedHeader {
        name: "authorization".into(),
        value: SecretString::new(value),
    }
}

pub fn api_key_header(name: &str, secret: &SecretString) -> RedactedHeader {
    RedactedHeader {
        name: name.into(),
        value: SecretString::new(secret.reveal().to_string()),
    }
}

pub fn plain_header(name: &str, value: &str) -> RedactedHeader {
    RedactedHeader {
        name: name.into(),
        value: SecretString::new(value),
    }
}

pub fn header_request_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-request-id")
        .or_else(|| headers.get("request-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

pub fn role_str(role: MessageRole) -> &'static str {
    match role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::Tool => "tool",
    }
}

pub fn arguments_to_string(arguments: &Value) -> String {
    match arguments {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn parse_tool_arguments(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::Object(Map::new());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "raw": raw }))
}

pub fn parse_usage(value: &Value) -> Usage {
    let mut usage = Usage::default();
    usage.input_tokens = value
        .get("prompt_tokens")
        .or_else(|| value.get("input_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    usage.output_tokens = value
        .get("completion_tokens")
        .or_else(|| value.get("output_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if let Some(details) = value.get("prompt_tokens_details") {
        usage.cached_input_tokens = details
            .get("cached_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
    }
    if let Some(details) = value.get("completion_tokens_details") {
        usage.reasoning_tokens = details
            .get("reasoning_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
    }
    if let Some(cached) = value.get("cache_read_input_tokens").and_then(|v| v.as_u64()) {
        usage.cached_input_tokens = cached;
    }
    usage
}

#[derive(Default, Clone)]
pub struct AccumToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

pub fn build_chat_output(text: &str, tool_calls: &BTreeMap<u32, AccumToolCall>) -> ModelOutput {
    let mut items = Vec::new();
    if !text.is_empty() {
        items.push(ChatItem::Message {
            role: MessageRole::Assistant,
            content: vec![ContentPart::Text {
                text: text.to_string(),
            }],
        });
    }
    for tc in tool_calls.values() {
        items.push(ChatItem::ToolCall {
            call_id: tc.call_id.clone(),
            name: tc.name.clone(),
            arguments: parse_tool_arguments(&tc.arguments),
        });
    }
    let text_out = if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    };
    ModelOutput::Chat {
        items,
        text: text_out,
    }
}

pub fn reject_reserved_key(key: &str, reserved: &[&str]) -> Result<(), AiError> {
    if reserved.contains(&key) {
        return Err(AiError::invalid_request(format!(
            "provider option `{key}` is reserved and cannot be overridden"
        )));
    }
    Ok(())
}

pub fn merge_namespaced_options(
    body: &mut Value,
    options: &Value,
    namespace: &str,
    reserved: &[&str],
) -> Result<(), AiError> {
    match options {
        Value::Null => Ok(()),
        Value::Object(map) => {
            let obj = body
                .as_object_mut()
                .ok_or_else(|| AiError::invalid_request("body must be object"))?;
            for (key, value) in map {
                let effective = strip_namespace(key, namespace)?;
                reject_reserved_key(&effective, reserved)?;
                obj.insert(effective, value.clone());
            }
            Ok(())
        }
        _ => Err(AiError::invalid_request(
            "provider_options must be a JSON object",
        )),
    }
}

pub fn strip_namespace(key: &str, namespace: &str) -> Result<String, AiError> {
    if let Some((ns, rest)) = key.split_once('.') {
        if ns == namespace {
            if rest.is_empty() {
                return Err(AiError::invalid_request(format!(
                    "empty `{namespace}` provider option key"
                )));
            }
            return Ok(rest.to_string());
        }
        return Err(AiError::invalid_request(format!(
            "provider option namespace `{ns}` is not valid for this adapter"
        )));
    }
    Ok(key.to_string())
}

pub fn apply_temperature_top_p_seed(
    obj: &mut Map<String, Value>,
    chat: &ChatRequest,
    call: &AdapterCall<'_>,
) {
    let temperature = chat
        .params
        .temperature
        .or(call.deployment.default_params.temperature);
    if let Some(v) = temperature {
        obj.insert("temperature".into(), json!(v));
    }
    if let Some(v) = chat.params.top_p {
        obj.insert("top_p".into(), json!(v));
    }
    if let Some(v) = chat.params.seed {
        obj.insert("seed".into(), json!(v));
    }
    if !chat.params.stop.is_empty() {
        obj.insert("stop".into(), json!(chat.params.stop));
    }
}

pub fn resolved_max_output_tokens(chat: &ChatRequest, call: &AdapterCall<'_>) -> Option<u32> {
    chat.params
        .max_output_tokens
        .or(call.deployment.default_params.max_output_tokens)
}

pub fn apply_default_extra(
    obj: &mut Map<String, Value>,
    call: &AdapterCall<'_>,
    reserved: &[&str],
) -> Result<(), AiError> {
    if let Some(Value::Object(extra)) = &call.deployment.default_params.extra {
        for (k, v) in extra {
            reject_reserved_key(k, reserved)?;
            obj.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    Ok(())
}

pub fn apply_reasoning(obj: &mut Map<String, Value>, chat: &ChatRequest) {
    if let Some(reasoning) = &chat.params.reasoning {
        match reasoning {
            Value::String(s) => {
                obj.insert("reasoning_effort".into(), json!(s));
            }
            Value::Object(map) => {
                for (k, v) in map {
                    obj.insert(k.clone(), v.clone());
                }
            }
            other => {
                obj.insert("reasoning".into(), other.clone());
            }
        }
    }
}

pub fn text_parts_joined(parts: &[ContentPart]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn endpoint_path<'a>(call: &'a AdapterCall<'a>, stream: bool) -> &'a str {
    if stream {
        call.endpoint
            .stream_path
            .as_deref()
            .unwrap_or(call.endpoint.endpoint_path.as_str())
    } else {
        call.endpoint.endpoint_path.as_str()
    }
}

pub async fn read_error_json(mut bytes: ByteStream) -> Value {
    let mut buf = Vec::new();
    while let Some(chunk) = bytes.next().await {
        match chunk {
            Ok(chunk) => {
                buf.extend_from_slice(&chunk);
                if buf.len() > 64 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    serde_json::from_slice(&buf).unwrap_or(Value::Null)
}

pub type SseJsonStream = Pin<Box<dyn futures_util::Stream<Item = Result<SsePayload, AiError>> + Send>>;

/// Generic SSE parser that yields raw JSON payloads (and `[DONE]`).
pub fn sse_json_stream(bytes: ByteStream) -> SseJsonStream {
    Box::pin(futures_util::stream::unfold(
        SseBuffer {
            bytes,
            buffer: String::new(),
            done: false,
        },
        |mut state| async move {
            loop {
                if state.done {
                    return None;
                }
                if let Some(idx) = state
                    .buffer
                    .find("\n\n")
                    .or_else(|| state.buffer.find("\r\n\r\n"))
                {
                    let sep_len = if state.buffer[idx..].starts_with("\r\n\r\n") {
                        4
                    } else {
                        2
                    };
                    let raw = state.buffer[..idx].to_string();
                    state.buffer.drain(..idx + sep_len);
                    if let Some(payload) = extract_sse_data(&raw) {
                        if payload.trim() == "[DONE]" {
                            state.done = true;
                            return Some((Ok(SsePayload::Done), state));
                        }
                        match serde_json::from_str::<Value>(&payload) {
                            Ok(json) => return Some((Ok(SsePayload::Json(json)), state)),
                            Err(_) => {
                                return Some((
                                    Err(AiError::new(
                                        error_codes::AI_INVALID_PROVIDER_RESPONSE,
                                        "invalid sse json payload",
                                    )),
                                    state,
                                ));
                            }
                        }
                    }
                    continue;
                }

                match state.bytes.next().await {
                    None => {
                        state.done = true;
                        return None;
                    }
                    Some(Err(err)) => {
                        state.done = true;
                        return Some((Err(err), state));
                    }
                    Some(Ok(chunk)) => match std::str::from_utf8(&chunk) {
                        Ok(text) => state.buffer.push_str(text),
                        Err(_) => {
                            state.done = true;
                            return Some((
                                Err(AiError::new(
                                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                                    "sse chunk is not utf-8",
                                )),
                                state,
                            ));
                        }
                    },
                }
            }
        },
    ))
}

#[derive(Debug)]
pub enum SsePayload {
    Json(Value),
    Done,
}

struct SseBuffer {
    bytes: ByteStream,
    buffer: String,
    done: bool,
}

fn extract_sse_data(block: &str) -> Option<String> {
    let mut data = String::new();
    for line in block.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest);
        }
    }
    if data.is_empty() {
        None
    } else {
        Some(data)
    }
}

pub struct StreamAccumulator {
    pub text: String,
    pub tool_calls: BTreeMap<u32, AccumToolCall>,
    pub usage: Usage,
    pub finish_reason: Option<String>,
    pub provider_request_id: Option<String>,
    pub feedback: ProviderFeedback,
}

impl StreamAccumulator {
    pub fn new(feedback: ProviderFeedback, provider_request_id: Option<String>) -> Self {
        Self {
            text: String::new(),
            tool_calls: BTreeMap::new(),
            usage: Usage::default(),
            finish_reason: None,
            provider_request_id,
            feedback,
        }
    }

    pub fn completed(&self) -> AdapterStreamEvent {
        AdapterStreamEvent::Completed {
            output: build_chat_output(&self.text, &self.tool_calls),
            usage: self.usage.clone(),
            feedback: self.feedback.clone(),
            finish_reason: self.finish_reason.clone(),
            provider_request_id: self.provider_request_id.clone(),
        }
    }

    pub fn push_text(&mut self, delta: &str) -> Option<AdapterStreamEvent> {
        if delta.is_empty() {
            return None;
        }
        self.text.push_str(delta);
        Some(AdapterStreamEvent::TextDelta {
            text: delta.to_string(),
        })
    }

    pub fn push_tool_args(
        &mut self,
        index: u32,
        call_id: Option<&str>,
        name: Option<&str>,
        args_delta: &str,
    ) -> Option<AdapterStreamEvent> {
        let entry = self.tool_calls.entry(index).or_default();
        if let Some(id) = call_id {
            if !id.is_empty() {
                entry.call_id = id.to_string();
            }
        }
        if let Some(n) = name {
            if !n.is_empty() {
                entry.name = n.to_string();
            }
        }
        if args_delta.is_empty() && entry.call_id.is_empty() {
            return None;
        }
        entry.arguments.push_str(args_delta);
        Some(AdapterStreamEvent::ToolCallDelta {
            call_id: entry.call_id.clone(),
            name: entry.name.clone(),
            arguments_delta: args_delta.to_string(),
        })
    }
}
