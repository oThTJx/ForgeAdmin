//! OpenAI Chat Completions protocol adapter (`AdapterId = openai_chat`).

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_model::{
    AdapterCall, AdapterEventStream, AdapterFuture, AdapterOutcome, AdapterStreamEvent,
    AdapterStreamFuture, ProviderAdapter,
};
use forge_module_ai_api::{
    error_codes, AdapterId, ChatItem, ChatRequest, ContentPart, ModelOutput, OperationKind,
    ToolSpec,
};
use futures_util::StreamExt;
use serde_json::{json, Value};

use crate::common::{
    apply_default_extra, apply_reasoning_openai, apply_reasoning_qwen,
    apply_temperature_top_p_seed, arguments_to_string, bearer_auth, build_chat_output,
    endpoint_path, expect_chat, header_request_id, merge_namespaced_options, parse_usage,
    read_error_json, resolved_max_output_tokens, role_str, sse_json_stream, AccumToolCall,
    SsePayload, StreamAccumulator,
};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};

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
        let headers = [bearer_auth(&call.credential.secret)];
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

        let parsed = parse_chat_completion(&json)?;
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
        let body = build_chat_body(&call, chat, true)?;
        let headers = [bearer_auth(&call.credential.secret)];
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
        Ok(Box::pin(chat_sse_stream(bytes, feedback, header_req_id)))
    }
}

fn chat_sse_stream(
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
        ),
        |(mut sse, mut acc, mut done)| async move {
            if done {
                return None;
            }
            loop {
                match sse.next().await {
                    None => {
                        done = true;
                        return Some((Ok(acc.completed()), (sse, acc, done)));
                    }
                    Some(Err(err)) => {
                        done = true;
                        return Some((Err(err), (sse, acc, done)));
                    }
                    Some(Ok(SsePayload::Done)) => {
                        done = true;
                        return Some((Ok(acc.completed()), (sse, acc, done)));
                    }
                    Some(Ok(SsePayload::Json(payload))) => {
                        if let Some(err_obj) = payload.get("error") {
                            done = true;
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
                            return Some((
                                Ok(AdapterStreamEvent::Error { code, message }),
                                (sse, acc, done),
                            ));
                        }
                        if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
                            if acc.provider_request_id.is_none() {
                                acc.provider_request_id = Some(id.to_string());
                            }
                        }
                        if let Some(usage) = payload.get("usage") {
                            acc.usage = parse_usage(usage);
                        }
                        let mut emitted = None;
                        if let Some(choice) = payload
                            .get("choices")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.first())
                        {
                            if let Some(reason) =
                                choice.get("finish_reason").and_then(|v| v.as_str())
                            {
                                if !reason.is_empty() && reason != "null" {
                                    acc.finish_reason = Some(reason.to_string());
                                }
                            }
                            if let Some(delta) = choice.get("delta") {
                                if let Some(content) = delta.get("content").and_then(|v| v.as_str())
                                {
                                    emitted = acc.push_text(content);
                                }
                                if let Some(tool_calls) =
                                    delta.get("tool_calls").and_then(|v| v.as_array())
                                {
                                    for tc in tool_calls {
                                        let index =
                                            tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0)
                                                as u32;
                                        let call_id = tc.get("id").and_then(|v| v.as_str());
                                        let function = tc.get("function");
                                        let name = function
                                            .and_then(|f| f.get("name"))
                                            .and_then(|v| v.as_str());
                                        let args = function
                                            .and_then(|f| f.get("arguments"))
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("");
                                        if let Some(event) =
                                            acc.push_tool_args(index, call_id, name, args)
                                        {
                                            emitted = Some(event);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(event) = emitted {
                            return Some((Ok(event), (sse, acc, done)));
                        }
                    }
                }
            }
        },
    )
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
    let obj = body.as_object_mut().unwrap();
    apply_temperature_top_p_seed(obj, chat, call);
    if let Some(v) = resolved_max_output_tokens(chat, call) {
        obj.insert("max_tokens".into(), json!(v));
    }
    match call.connection.preset_id.as_deref() {
        Some("alibaba_bailian" | "alibaba_bailian_intl") => {
            apply_reasoning_qwen(obj, chat, call);
        }
        _ => apply_reasoning_openai(obj, chat, Some(call)),
    }
    apply_default_extra(obj, call, RESERVED_BODY_KEYS)?;
    apply_tools(&mut body, &chat.tools);
    apply_response_schema(&mut body, chat)?;
    merge_namespaced_options(
        &mut body,
        &chat.provider_options,
        "openai",
        RESERVED_BODY_KEYS,
    )?;

    if stream {
        body["stream"] = Value::Bool(true);
        body["stream_options"] = json!({ "include_usage": true });
    }
    Ok(body)
}

fn apply_tools(body: &mut Value, tools: &[ToolSpec]) {
    if tools.is_empty() {
        return;
    }
    body["tools"] = Value::Array(
        tools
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

struct ParsedCompletion {
    output: ModelOutput,
    usage: forge_module_ai_api::Usage,
    finish_reason: Option<String>,
    provider_request_id: Option<String>,
}

fn parse_chat_completion(json: &Value) -> Result<ParsedCompletion, forge_module_ai_api::AiError> {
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
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| Some(v.to_string()))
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

    Ok(ParsedCompletion {
        output: build_chat_output(&text, &tool_calls),
        usage: json.get("usage").map(parse_usage).unwrap_or_default(),
        finish_reason: choice
            .get("finish_reason")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != "null")
            .map(str::to_string),
        provider_request_id: json.get("id").and_then(|v| v.as_str()).map(str::to_string),
    })
}
