//! Anthropic Messages protocol adapter (`AdapterId = anthropic_messages`).

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_model::{
    AdapterCall, AdapterEventStream, AdapterFuture, AdapterOutcome, AdapterStreamEvent,
    AdapterStreamFuture, ProviderAdapter,
};
use forge_module_ai_api::{
    error_codes, AdapterId, ChatItem, ChatRequest, ContentPart, MessageRole, ModelOutput,
    OperationKind, ToolSpec,
};
use futures_util::StreamExt;
use serde_json::{json, Value};

use crate::common::{
    api_key_header, apply_default_extra, apply_temperature_top_p_seed, build_chat_output,
    endpoint_path, expect_chat, header_request_id, merge_namespaced_options, parse_tool_arguments,
    parse_usage, plain_header, read_error_json, resolved_max_output_tokens, sse_json_stream,
    text_parts_joined, AccumToolCall, SsePayload, StreamAccumulator,
};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};

const ADAPTER_ID: &str = "anthropic_messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const RESERVED_BODY_KEYS: &[&str] = &[
    "model",
    "messages",
    "input",
    "prompt",
    "stream",
    "tools",
    "system",
    "max_tokens",
];

#[derive(Clone)]
pub struct AnthropicMessagesAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
}

impl AnthropicMessagesAdapter {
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

impl ProviderAdapter for AnthropicMessagesAdapter {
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

impl AnthropicMessagesAdapter {
    fn auth_headers(&self, call: &AdapterCall<'_>) -> Vec<crate::http::RedactedHeader> {
        vec![
            api_key_header("x-api-key", &call.credential.secret),
            plain_header("anthropic-version", ANTHROPIC_VERSION),
        ]
    }

    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let chat = expect_chat(call.request)?;
        let body = build_messages_body(&call, chat, false)?;
        let headers = self.auth_headers(&call);
        let (status, resp_headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                endpoint_path(&call, false),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }
        let parsed = parse_messages(&json)?;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage: parsed.usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: parsed
                .provider_request_id
                .or_else(|| header_request_id(&resp_headers)),
            finish_reason: parsed.finish_reason,
        })
    }

    async fn stream_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterEventStream, forge_module_ai_api::AiError> {
        let chat = expect_chat(call.request)?;
        let body = build_messages_body(&call, chat, true)?;
        let headers = self.auth_headers(&call);
        let (status, resp_headers, bytes) = self
            .http
            .post_stream(
                &call.connection.base_url,
                endpoint_path(&call, true),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            let json = read_error_json(bytes).await;
            return Err(map_provider_http_error(status, &json));
        }
        let feedback = normalize_rate_limit_headers(&resp_headers);
        let header_req_id = header_request_id(&resp_headers);
        Ok(Box::pin(messages_sse_stream(bytes, feedback, header_req_id)))
    }
}

fn messages_sse_stream(
    bytes: crate::http::ByteStream,
    feedback: forge_module_ai_api::ProviderFeedback,
    header_req_id: Option<String>,
) -> impl futures_util::Stream<Item = Result<AdapterStreamEvent, forge_module_ai_api::AiError>> + Send
{
    futures_util::stream::unfold(
        (
            sse_json_stream(bytes),
            StreamAccumulator::new(feedback, header_req_id),
            false,
            0u32,
        ),
        |(mut sse, mut acc, mut done, mut tool_index)| async move {
            if done {
                return None;
            }
            loop {
                match sse.next().await {
                    None => {
                        done = true;
                        return Some((Ok(acc.completed()), (sse, acc, done, tool_index)));
                    }
                    Some(Err(err)) => {
                        done = true;
                        return Some((Err(err), (sse, acc, done, tool_index)));
                    }
                    Some(Ok(SsePayload::Done)) => {
                        done = true;
                        return Some((Ok(acc.completed()), (sse, acc, done, tool_index)));
                    }
                    Some(Ok(SsePayload::Json(payload))) => {
                        if let Some(err_obj) = payload.get("error") {
                            done = true;
                            return Some((
                                Ok(AdapterStreamEvent::Error {
                                    code: err_obj
                                        .get("type")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or(error_codes::AI_PROVIDER_UNAVAILABLE)
                                        .to_string(),
                                    message: err_obj
                                        .get("message")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("provider stream error")
                                        .to_string(),
                                }),
                                (sse, acc, done, tool_index),
                            ));
                        }

                        let event_type = payload
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");

                        match event_type {
                            "message_start" => {
                                if let Some(message) = payload.get("message") {
                                    if let Some(id) = message.get("id").and_then(|v| v.as_str()) {
                                        acc.provider_request_id = Some(id.to_string());
                                    }
                                    if let Some(usage) = message.get("usage") {
                                        acc.usage = parse_usage(usage);
                                    }
                                }
                            }
                            "content_block_start" => {
                                if let Some(block) = payload.get("content_block") {
                                    if block.get("type").and_then(|v| v.as_str()) == Some("tool_use")
                                    {
                                        let index = payload
                                            .get("index")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(tool_index as u64)
                                            as u32;
                                        tool_index = tool_index.max(index + 1);
                                        let _ = acc.push_tool_args(
                                            index,
                                            block.get("id").and_then(|v| v.as_str()),
                                            block.get("name").and_then(|v| v.as_str()),
                                            "",
                                        );
                                    }
                                }
                            }
                            "content_block_delta" => {
                                if let Some(delta) = payload.get("delta") {
                                    match delta.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                                        "text_delta" => {
                                            if let Some(text) =
                                                delta.get("text").and_then(|v| v.as_str())
                                            {
                                                if let Some(event) = acc.push_text(text) {
                                                    return Some((
                                                        Ok(event),
                                                        (sse, acc, done, tool_index),
                                                    ));
                                                }
                                            }
                                        }
                                        "input_json_delta" => {
                                            let index = payload
                                                .get("index")
                                                .and_then(|v| v.as_u64())
                                                .unwrap_or(0)
                                                as u32;
                                            let partial = delta
                                                .get("partial_json")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("");
                                            if let Some(event) =
                                                acc.push_tool_args(index, None, None, partial)
                                            {
                                                return Some((
                                                    Ok(event),
                                                    (sse, acc, done, tool_index),
                                                ));
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            "message_delta" => {
                                if let Some(delta) = payload.get("delta") {
                                    if let Some(reason) =
                                        delta.get("stop_reason").and_then(|v| v.as_str())
                                    {
                                        acc.finish_reason = Some(reason.to_string());
                                    }
                                }
                                if let Some(usage) = payload.get("usage") {
                                    let partial = parse_usage(usage);
                                    if partial.output_tokens > 0 {
                                        acc.usage.output_tokens = partial.output_tokens;
                                    }
                                    if partial.input_tokens > 0 {
                                        acc.usage.input_tokens = partial.input_tokens;
                                    }
                                }
                            }
                            "message_stop" => {
                                done = true;
                                return Some((Ok(acc.completed()), (sse, acc, done, tool_index)));
                            }
                            _ => {}
                        }
                    }
                }
            }
        },
    )
}

fn build_messages_body(
    call: &AdapterCall<'_>,
    chat: &ChatRequest,
    stream: bool,
) -> Result<Value, forge_module_ai_api::AiError> {
    let (system, messages) = map_anthropic_messages(&chat.items)?;
    if messages.is_empty() {
        return Err(forge_module_ai_api::AiError::invalid_request(
            "chat request has no messages",
        ));
    }

    let max_tokens = resolved_max_output_tokens(chat, call).unwrap_or(4096);
    let mut body = json!({
        "model": call.deployment.upstream_model,
        "max_tokens": max_tokens,
        "messages": messages,
    });
    let obj = body.as_object_mut().unwrap();
    if let Some(system) = system {
        obj.insert("system".into(), Value::String(system));
    }
    apply_temperature_top_p_seed(obj, chat, call);
    // Anthropic uses top_p but not seed/stop the same way; keep what we mapped.
    obj.remove("seed");
    obj.remove("stop");
    if let Some(reasoning) = &chat.params.reasoning {
        // Anthropic extended thinking budget via namespaced options or raw object.
        if let Value::Object(map) = reasoning {
            for (k, v) in map {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    apply_default_extra(obj, call, RESERVED_BODY_KEYS)?;
    apply_tools(obj, &chat.tools);
    if let Some(schema) = &chat.params.response_schema {
        // Anthropic structured outputs via tool or output_format extensions.
        obj.insert(
            "output_format".into(),
            json!({
                "type": "json_schema",
                "schema": schema,
            }),
        );
    }
    merge_namespaced_options(
        &mut body,
        &chat.provider_options,
        "anthropic",
        RESERVED_BODY_KEYS,
    )?;
    if stream {
        body["stream"] = Value::Bool(true);
    }
    Ok(body)
}

fn apply_tools(obj: &mut serde_json::Map<String, Value>, tools: &[ToolSpec]) {
    if tools.is_empty() {
        return;
    }
    obj.insert(
        "tools".into(),
        Value::Array(
            tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters,
                    })
                })
                .collect(),
        ),
    );
}

fn map_anthropic_messages(
    items: &[ChatItem],
) -> Result<(Option<String>, Vec<Value>), forge_module_ai_api::AiError> {
    let mut system = None;
    let mut messages = Vec::new();
    let mut pending_assistant: Vec<Value> = Vec::new();
    let mut pending_user_tools: Vec<Value> = Vec::new();

    let flush_assistant = |pending: &mut Vec<Value>, messages: &mut Vec<Value>| {
        if pending.is_empty() {
            return;
        }
        messages.push(json!({
            "role": "assistant",
            "content": Value::Array(std::mem::take(pending)),
        }));
    };
    let flush_user_tools = |pending: &mut Vec<Value>, messages: &mut Vec<Value>| {
        if pending.is_empty() {
            return;
        }
        messages.push(json!({
            "role": "user",
            "content": Value::Array(std::mem::take(pending)),
        }));
    };

    for item in items {
        match item {
            ChatItem::Message {
                role: MessageRole::System,
                content,
            } => {
                let text = text_parts_joined(content);
                system = Some(match system {
                    Some(prev) => format!("{prev}\n{text}"),
                    None => text,
                });
            }
            ChatItem::Message { role, content } => {
                flush_assistant(&mut pending_assistant, &mut messages);
                flush_user_tools(&mut pending_user_tools, &mut messages);
                let role = match role {
                    MessageRole::Assistant => "assistant",
                    _ => "user",
                };
                messages.push(json!({
                    "role": role,
                    "content": map_content_blocks(content)?,
                }));
            }
            ChatItem::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                flush_user_tools(&mut pending_user_tools, &mut messages);
                pending_assistant.push(json!({
                    "type": "tool_use",
                    "id": call_id,
                    "name": name,
                    "input": if arguments.is_string() {
                        parse_tool_arguments(arguments.as_str().unwrap_or(""))
                    } else {
                        arguments.clone()
                    },
                }));
            }
            ChatItem::ToolResult { call_id, output } => {
                flush_assistant(&mut pending_assistant, &mut messages);
                let content = match output {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                pending_user_tools.push(json!({
                    "type": "tool_result",
                    "tool_use_id": call_id,
                    "content": content,
                }));
            }
        }
    }
    flush_assistant(&mut pending_assistant, &mut messages);
    flush_user_tools(&mut pending_user_tools, &mut messages);
    Ok((system, messages))
}

fn map_content_blocks(parts: &[ContentPart]) -> Result<Value, forge_module_ai_api::AiError> {
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        out.push(match part {
            ContentPart::Text { text } => json!({"type": "text", "text": text}),
            ContentPart::Image { source } => {
                if source.uri.starts_with("data:") {
                    // data:[mime];base64,[data]
                    let (media_type, data) = parse_data_url(&source.uri);
                    json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": media_type,
                            "data": data,
                        }
                    })
                } else {
                    json!({
                        "type": "image",
                        "source": {
                            "type": "url",
                            "url": source.uri,
                        }
                    })
                }
            }
            ContentPart::Audio { source }
            | ContentPart::Video { source }
            | ContentPart::Document { source } => json!({
                "type": "text",
                "text": source.uri,
            }),
        });
    }
    Ok(Value::Array(out))
}

fn parse_data_url(uri: &str) -> (String, String) {
    // data:image/png;base64,AAAA
    let rest = uri.strip_prefix("data:").unwrap_or(uri);
    if let Some((meta, data)) = rest.split_once(',') {
        let media_type = meta
            .split(';')
            .next()
            .unwrap_or("image/png")
            .to_string();
        (media_type, data.to_string())
    } else {
        ("image/png".into(), rest.to_string())
    }
}

struct ParsedMessages {
    output: ModelOutput,
    usage: forge_module_ai_api::Usage,
    finish_reason: Option<String>,
    provider_request_id: Option<String>,
}

fn parse_messages(json: &Value) -> Result<ParsedMessages, forge_module_ai_api::AiError> {
    let mut text = String::new();
    let mut tool_calls = BTreeMap::new();
    let mut idx = 0u32;

    if let Some(content) = json.get("content").and_then(|v| v.as_array()) {
        for block in content {
            match block.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "text" => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        text.push_str(t);
                    }
                }
                "tool_use" => {
                    let input = block.get("input").cloned().unwrap_or(json!({}));
                    tool_calls.insert(
                        idx,
                        AccumToolCall {
                            call_id: block
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            name: block
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            arguments: input.to_string(),
                        },
                    );
                    idx += 1;
                }
                _ => {}
            }
        }
    }

    Ok(ParsedMessages {
        output: build_chat_output(&text, &tool_calls),
        usage: json.get("usage").map(parse_usage).unwrap_or_default(),
        finish_reason: json
            .get("stop_reason")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        provider_request_id: json.get("id").and_then(|v| v.as_str()).map(str::to_string),
    })
}
