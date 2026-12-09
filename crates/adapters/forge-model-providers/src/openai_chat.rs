//! OpenAI Chat Completions protocol adapter (`AdapterId = openai_chat`).

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_model::{
    AdapterCall, AdapterEventStream, AdapterFuture, AdapterOutcome, AdapterStreamEvent,
    AdapterStreamFuture, ProviderAdapter,
};
use forge_module_ai_api::{
    error_codes, AdapterId, ChatItem, ChatRequest, ContentPart, MessageRole, ModelOutput,
    ModelRequest, OperationKind, ToolSpec, Usage,
};
use forge_secret::SecretString;
use futures_util::StreamExt;
use serde_json::{json, Map, Value};

use crate::http::{
    map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient, RedactedHeader,
};

const ADAPTER_ID: &str = "openai_chat";
const RESERVED_BODY_KEYS: &[&str] = &[
    "model",
    "messages",
    "input",
    "prompt",
    "stream",
    "tools",
    "response_format",
];

#[derive(Clone)]
pub struct OpenAiChatAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
}

impl OpenAiChatAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            http: Arc::new(http),
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            http,
        }
    }
}

impl ProviderAdapter for OpenAiChatAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Chat
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a> {
        Box::pin(async move { self.invoke_inner(call).await })
    }

    fn stream<'a>(&'a self, call: AdapterCall<'a>) -> AdapterStreamFuture<'a> {
        Box::pin(async move { self.stream_inner(call).await })
    }
}

impl OpenAiChatAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let chat = expect_chat(call.request)?;
        let body = build_chat_body(&call, chat, false)?;
        let auth = bearer_auth(&call.credential.secret);
        let (status, headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                &call.endpoint.endpoint_path,
                &auth,
                &body,
                call.deadline,
            )
            .await?;

        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }

        let parsed = parse_chat_completion(&json)?;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage: parsed.usage,
            feedback: normalize_rate_limit_headers(&headers),
            provider_request_id: parsed
                .provider_request_id
                .or_else(|| header_request_id(&headers)),
            finish_reason: parsed.finish_reason,
        })
    }

    async fn stream_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterEventStream, forge_module_ai_api::AiError> {
        let chat = expect_chat(call.request)?;
        let body = build_chat_body(&call, chat, true)?;
        let auth = bearer_auth(&call.credential.secret);
        let path = call
            .endpoint
            .stream_path
            .as_deref()
            .unwrap_or(call.endpoint.endpoint_path.as_str());

        let (status, headers, mut bytes) = self
            .http
            .post_stream(
                &call.connection.base_url,
                path,
                &auth,
                &body,
                call.deadline,
            )
            .await?;

        if !status.is_success() {
            // Consume a bounded JSON error body when the provider rejected streaming.
            let mut buf = Vec::new();
            while let Some(chunk) = bytes.next().await {
                let chunk = chunk?;
                buf.extend_from_slice(&chunk);
                if buf.len() > 64 * 1024 {
                    break;
                }
            }
            let json: Value = serde_json::from_slice(&buf).unwrap_or(Value::Null);
            return Err(map_provider_http_error(status, &json));
        }

        let feedback = normalize_rate_limit_headers(&headers);
        let header_req_id = header_request_id(&headers);
        Ok(Box::pin(sse_event_stream(bytes, feedback, header_req_id)))
    }
}

fn sse_event_stream(
    bytes: crate::http::ByteStream,
    feedback: forge_module_ai_api::ProviderFeedback,
    header_req_id: Option<String>,
) -> impl futures_util::Stream<Item = Result<AdapterStreamEvent, forge_module_ai_api::AiError>> + Send
{
    futures_util::stream::unfold(
        StreamState {
            bytes,
            buffer: String::new(),
            text: String::new(),
            tool_calls: BTreeMap::new(),
            usage: Usage::default(),
            finish_reason: None,
            provider_request_id: header_req_id,
            feedback,
            done: false,
            pending: Vec::new(),
        },
        |mut state| async move {
            loop {
                if let Some(event) = state.pending.pop() {
                    return Some((event, state));
                }
                if state.done {
                    return None;
                }

                match state.bytes.next().await {
                    None => {
                        state.done = true;
                        let completed = state.take_completed();
                        return Some((Ok(completed), state));
                    }
                    Some(Err(err)) => {
                        state.done = true;
                        return Some((Err(err), state));
                    }
                    Some(Ok(chunk)) => {
                        let text = match std::str::from_utf8(&chunk) {
                            Ok(s) => s,
                            Err(_) => {
                                state.done = true;
                                return Some((
                                    Err(forge_module_ai_api::AiError::new(
                                        error_codes::AI_INVALID_PROVIDER_RESPONSE,
                                        "sse chunk is not utf-8",
                                    )),
                                    state,
                                ));
                            }
                        };
                        state.buffer.push_str(text);
                        match state.drain_sse() {
                            Ok(events) => {
                                if events.is_empty() {
                                    continue;
                                }
                                // pop from back → reverse so first event comes out first
                                state.pending = events.into_iter().rev().collect();
                                if let Some(event) = state.pending.pop() {
                                    return Some((event, state));
                                }
                            }
                            Err(err) => {
                                state.done = true;
                                return Some((Err(err), state));
                            }
                        }
                    }
                }
            }
        },
    )
}

struct StreamState {
    bytes: crate::http::ByteStream,
    buffer: String,
    text: String,
    tool_calls: BTreeMap<u32, AccumToolCall>,
    usage: Usage,
    finish_reason: Option<String>,
    provider_request_id: Option<String>,
    feedback: forge_module_ai_api::ProviderFeedback,
    done: bool,
    pending: Vec<Result<AdapterStreamEvent, forge_module_ai_api::AiError>>,
}

#[derive(Default)]
struct AccumToolCall {
    call_id: String,
    name: String,
    arguments: String,
}

impl StreamState {
    fn take_completed(&mut self) -> AdapterStreamEvent {
        AdapterStreamEvent::Completed {
            output: build_chat_output(&self.text, &self.tool_calls),
            usage: self.usage.clone(),
            feedback: self.feedback.clone(),
            finish_reason: self.finish_reason.clone(),
            provider_request_id: self.provider_request_id.clone(),
        }
    }

    fn drain_sse(
        &mut self,
    ) -> Result<Vec<Result<AdapterStreamEvent, forge_module_ai_api::AiError>>, forge_module_ai_api::AiError>
    {
        let mut out = Vec::new();
        while let Some(idx) = self
            .buffer
            .find("\n\n")
            .or_else(|| self.buffer.find("\r\n\r\n"))
        {
            let sep_len = if self.buffer[idx..].starts_with("\r\n\r\n") {
                4
            } else {
                2
            };
            let raw_event = self.buffer[..idx].to_string();
            self.buffer.drain(..idx + sep_len);
            if let Some(event) = self.handle_sse_block(&raw_event)? {
                match &event {
                    AdapterStreamEvent::Completed { .. } => {
                        self.done = true;
                        out.push(Ok(event));
                        return Ok(out);
                    }
                    AdapterStreamEvent::Error { .. } => {
                        self.done = true;
                        out.push(Ok(event));
                        return Ok(out);
                    }
                    _ => out.push(Ok(event)),
                }
            }
        }
        Ok(out)
    }

    fn handle_sse_block(
        &mut self,
        block: &str,
    ) -> Result<Option<AdapterStreamEvent>, forge_module_ai_api::AiError> {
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
            return Ok(None);
        }
        if data.trim() == "[DONE]" {
            self.done = true;
            return Ok(Some(self.take_completed()));
        }

        let payload: Value = serde_json::from_str(&data).map_err(|_| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "invalid sse json payload",
            )
        })?;

        if let Some(err_obj) = payload.get("error") {
            let message = err_obj
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("provider stream error")
                .to_string();
            let code = err_obj
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or(error_codes::AI_PROVIDER_UNAVAILABLE)
                .to_string();
            return Ok(Some(AdapterStreamEvent::Error { code, message }));
        }

        if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
            if self.provider_request_id.is_none() {
                self.provider_request_id = Some(id.to_string());
            }
        }
        if let Some(usage) = payload.get("usage") {
            self.usage = parse_usage(usage);
        }

        let mut emitted: Option<AdapterStreamEvent> = None;
        if let Some(choices) = payload.get("choices").and_then(|v| v.as_array()) {
            if let Some(choice) = choices.first() {
                if let Some(reason) = choice.get("finish_reason").and_then(|v| v.as_str()) {
                    if !reason.is_empty() && reason != "null" {
                        self.finish_reason = Some(reason.to_string());
                    }
                }
                if let Some(delta) = choice.get("delta") {
                    if let Some(content) = delta.get("content").and_then(|v| v.as_str()) {
                        if !content.is_empty() {
                            self.text.push_str(content);
                            emitted = Some(AdapterStreamEvent::TextDelta {
                                text: content.to_string(),
                            });
                        }
                    }
                    if let Some(tool_calls) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                        for tc in tool_calls {
                            let index = tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                            let entry = self.tool_calls.entry(index).or_default();
                            if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                                if !id.is_empty() {
                                    entry.call_id = id.to_string();
                                }
                            }
                            if let Some(function) = tc.get("function") {
                                if let Some(name) = function.get("name").and_then(|v| v.as_str()) {
                                    if !name.is_empty() {
                                        entry.name = name.to_string();
                                    }
                                }
                                if let Some(args) =
                                    function.get("arguments").and_then(|v| v.as_str())
                                {
                                    entry.arguments.push_str(args);
                                    emitted = Some(AdapterStreamEvent::ToolCallDelta {
                                        call_id: entry.call_id.clone(),
                                        name: entry.name.clone(),
                                        arguments_delta: args.to_string(),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(emitted)
    }
}

fn build_chat_output(text: &str, tool_calls: &BTreeMap<u32, AccumToolCall>) -> ModelOutput {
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
        let arguments = parse_tool_arguments(&tc.arguments);
        items.push(ChatItem::ToolCall {
            call_id: tc.call_id.clone(),
            name: tc.name.clone(),
            arguments,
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

fn expect_chat(
    request: &ModelRequest,
) -> Result<&ChatRequest, forge_module_ai_api::AiError> {
    match request {
        ModelRequest::Chat(chat) => Ok(chat),
        other => Err(forge_module_ai_api::AiError::unsupported_operation(
            other.operation_kind(),
        )),
    }
}

fn build_chat_body(
    call: &AdapterCall<'_>,
    chat: &ChatRequest,
    stream: bool,
) -> Result<Value, forge_module_ai_api::AiError> {
    let messages = map_messages(&chat.items)?;
    if messages.is_empty() {
        return Err(forge_module_ai_api::AiError::invalid_request(
            "chat request has no messages",
        ));
    }

    let mut body = json!({
        "model": call.deployment.upstream_model,
        "messages": messages,
    });

    apply_common_params(&mut body, chat, call)?;
    apply_tools(&mut body, &chat.tools);
    apply_response_schema(&mut body, chat)?;
    merge_provider_options(&mut body, &chat.provider_options)?;

    if stream {
        body["stream"] = Value::Bool(true);
        body["stream_options"] = json!({ "include_usage": true });
    }

    Ok(body)
}

fn apply_common_params(
    body: &mut Value,
    chat: &ChatRequest,
    call: &AdapterCall<'_>,
) -> Result<(), forge_module_ai_api::AiError> {
    let obj = body
        .as_object_mut()
        .ok_or_else(|| forge_module_ai_api::AiError::invalid_request("body must be object"))?;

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
    let max_tokens = chat
        .params
        .max_output_tokens
        .or(call.deployment.default_params.max_output_tokens);
    if let Some(v) = max_tokens {
        obj.insert("max_tokens".into(), json!(v));
    }
    if !chat.params.stop.is_empty() {
        obj.insert("stop".into(), json!(chat.params.stop));
    }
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
    if let Some(Value::Object(extra)) = &call.deployment.default_params.extra {
        for (k, v) in extra {
            reject_reserved_key(k)?;
            obj.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    Ok(())
}

fn apply_tools(body: &mut Value, tools: &[ToolSpec]) {
    if tools.is_empty() {
        return;
    }
    let mapped: Vec<Value> = tools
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
        .collect();
    body["tools"] = Value::Array(mapped);
}

fn apply_response_schema(
    body: &mut Value,
    chat: &ChatRequest,
) -> Result<(), forge_module_ai_api::AiError> {
    let Some(schema) = &chat.params.response_schema else {
        return Ok(());
    };
    body["response_format"] = json!({
        "type": "json_schema",
        "json_schema": {
            "name": "forge_response",
            "schema": schema,
            "strict": true,
        }
    });
    Ok(())
}

fn merge_provider_options(
    body: &mut Value,
    options: &Value,
) -> Result<(), forge_module_ai_api::AiError> {
    match options {
        Value::Null => Ok(()),
        Value::Object(map) => {
            let obj = body.as_object_mut().ok_or_else(|| {
                forge_module_ai_api::AiError::invalid_request("body must be object")
            })?;
            for (key, value) in map {
                let effective = strip_openai_namespace(key)?;
                reject_reserved_key(&effective)?;
                obj.insert(effective, value.clone());
            }
            Ok(())
        }
        _ => Err(forge_module_ai_api::AiError::invalid_request(
            "provider_options must be a JSON object",
        )),
    }
}

fn strip_openai_namespace(key: &str) -> Result<String, forge_module_ai_api::AiError> {
    if let Some((ns, rest)) = key.split_once('.') {
        match ns {
            "openai" => {
                if rest.is_empty() {
                    return Err(forge_module_ai_api::AiError::invalid_request(
                        "empty openai provider option key",
                    ));
                }
                Ok(rest.to_string())
            }
            other => Err(forge_module_ai_api::AiError::invalid_request(format!(
                "provider option namespace `{other}` is not valid for `{ADAPTER_ID}`"
            ))),
        }
    } else {
        Ok(key.to_string())
    }
}

fn reject_reserved_key(key: &str) -> Result<(), forge_module_ai_api::AiError> {
    if RESERVED_BODY_KEYS.contains(&key) {
        return Err(forge_module_ai_api::AiError::invalid_request(format!(
            "provider option `{key}` is reserved and cannot be overridden"
        )));
    }
    Ok(())
}

fn map_messages(items: &[ChatItem]) -> Result<Vec<Value>, forge_module_ai_api::AiError> {
    let mut messages = Vec::new();
    let mut pending_tool_calls: Vec<Value> = Vec::new();

    let flush_tool_calls = |pending: &mut Vec<Value>, messages: &mut Vec<Value>| {
        if pending.is_empty() {
            return;
        }
        messages.push(json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": Value::Array(std::mem::take(pending)),
        }));
    };

    for item in items {
        match item {
            ChatItem::Message { role, content } => {
                flush_tool_calls(&mut pending_tool_calls, &mut messages);
                messages.push(json!({
                    "role": role_str(*role),
                    "content": map_content_parts(content)?,
                }));
            }
            ChatItem::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                pending_tool_calls.push(json!({
                    "id": call_id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments_to_string(arguments),
                    }
                }));
            }
            ChatItem::ToolResult { call_id, output } => {
                flush_tool_calls(&mut pending_tool_calls, &mut messages);
                let content = match output {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": content,
                }));
            }
        }
    }
    flush_tool_calls(&mut pending_tool_calls, &mut messages);
    Ok(messages)
}

fn map_content_parts(parts: &[ContentPart]) -> Result<Value, forge_module_ai_api::AiError> {
    if parts.len() == 1 {
        if let ContentPart::Text { text } = &parts[0] {
            return Ok(Value::String(text.clone()));
        }
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        out.push(match part {
            ContentPart::Text { text } => json!({"type": "text", "text": text}),
            ContentPart::Image { source } => json!({
                "type": "image_url",
                "image_url": { "url": source.uri }
            }),
            ContentPart::Audio { source } => json!({
                "type": "input_audio",
                "input_audio": {
                    "data": source.uri,
                    "format": mime_audio_format(source.mime_type.as_deref()),
                }
            }),
            ContentPart::Video { source } => json!({
                "type": "video_url",
                "video_url": { "url": source.uri }
            }),
            ContentPart::Document { source } => json!({
                "type": "file",
                "file": {
                    "filename": source.mime_type.clone().unwrap_or_else(|| "document".into()),
                    "file_data": source.uri,
                }
            }),
        });
    }
    Ok(Value::Array(out))
}

fn mime_audio_format(mime: Option<&str>) -> &'static str {
    match mime {
        Some(m) if m.contains("mpeg") || m.contains("mp3") => "mp3",
        Some(m) if m.contains("wav") => "wav",
        Some(m) if m.contains("ogg") || m.contains("opus") => "opus",
        _ => "wav",
    }
}

fn role_str(role: MessageRole) -> &'static str {
    match role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::Tool => "tool",
    }
}

fn arguments_to_string(arguments: &Value) -> String {
    match arguments {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

struct ParsedCompletion {
    output: ModelOutput,
    usage: Usage,
    finish_reason: Option<String>,
    provider_request_id: Option<String>,
}

fn parse_chat_completion(
    json: &Value,
) -> Result<ParsedCompletion, forge_module_ai_api::AiError> {
    let choice = json
        .get("choices")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "chat completion missing choices",
            )
        })?;

    let message = choice.get("message").ok_or_else(|| {
        forge_module_ai_api::AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "chat completion missing message",
        )
    })?;

    let text = message
        .get("content")
        .and_then(|v| {
            if v.is_null() {
                None
            } else {
                v.as_str().map(str::to_string).or_else(|| Some(v.to_string()))
            }
        })
        .unwrap_or_default();

    let mut tool_calls = BTreeMap::new();
    if let Some(arr) = message.get("tool_calls").and_then(|v| v.as_array()) {
        for (idx, tc) in arr.iter().enumerate() {
            let call_id = tc
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let function = tc.get("function").cloned().unwrap_or(Value::Null);
            let name = function
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let arguments_raw = function
                .get("arguments")
                .and_then(|v| v.as_str())
                .unwrap_or("{}");
            tool_calls.insert(
                idx as u32,
                AccumToolCall {
                    call_id,
                    name,
                    arguments: arguments_raw.to_string(),
                },
            );
        }
    }

    let finish_reason = choice
        .get("finish_reason")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "null")
        .map(str::to_string);

    let usage = json
        .get("usage")
        .map(parse_usage)
        .unwrap_or_default();

    let provider_request_id = json
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(ParsedCompletion {
        output: build_chat_output(&text, &tool_calls),
        usage,
        finish_reason,
        provider_request_id,
    })
}

fn parse_usage(value: &Value) -> Usage {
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
    usage
}

fn parse_tool_arguments(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::Object(Map::new());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "raw": raw }))
}

fn bearer_auth(secret: &SecretString) -> RedactedHeader {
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

fn header_request_id(headers: &http::HeaderMap) -> Option<String> {
    headers
        .get("x-request-id")
        .or_else(|| headers.get("request-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}
