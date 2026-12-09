//! OpenAI Responses protocol adapter (`AdapterId = openai_responses`).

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
    apply_default_extra, apply_reasoning, apply_temperature_top_p_seed, arguments_to_string,
    bearer_auth, build_chat_output, endpoint_path, expect_chat, header_request_id,
    merge_namespaced_options, parse_usage, read_error_json, resolved_max_output_tokens,
    text_parts_joined, sse_json_stream, AccumToolCall, SsePayload, StreamAccumulator,
};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};

const ADAPTER_ID: &str = "openai_responses";
const RESERVED_BODY_KEYS: &[&str] = &[
    "model",
    "input",
    "messages",
    "prompt",
    "stream",
    "tools",
    "text",
    "instructions",
];

#[derive(Clone)]
pub struct OpenAiResponsesAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
}

impl OpenAiResponsesAdapter {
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

impl ProviderAdapter for OpenAiResponsesAdapter {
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

impl OpenAiResponsesAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let chat = expect_chat(call.request)?;
        let body = build_responses_body(&call, chat, false)?;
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
        let parsed = parse_responses(&json)?;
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
        let body = build_responses_body(&call, chat, true)?;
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
        Ok(Box::pin(responses_sse_stream(bytes, feedback, header_req_id)))
    }
}

fn responses_sse_stream(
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
                            return Some((
                                Ok(AdapterStreamEvent::Error {
                                    code: err_obj
                                        .get("code")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or(error_codes::AI_PROVIDER_UNAVAILABLE)
                                        .to_string(),
                                    message: err_obj
                                        .get("message")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("provider stream error")
                                        .to_string(),
                                }),
                                (sse, acc, done),
                            ));
                        }

                        let event_type = payload
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");

                        if let Some(response) = payload.get("response") {
                            if let Some(id) = response.get("id").and_then(|v| v.as_str()) {
                                acc.provider_request_id = Some(id.to_string());
                            }
                            if let Some(usage) = response.get("usage") {
                                acc.usage = parse_usage(usage);
                            }
                            if let Some(status) = response.get("status").and_then(|v| v.as_str()) {
                                if status == "completed" || status == "incomplete" {
                                    acc.finish_reason = Some(status.to_string());
                                }
                            }
                        }

                        match event_type {
                            "response.output_text.delta" | "response.text.delta" => {
                                if let Some(delta) = payload
                                    .get("delta")
                                    .and_then(|v| v.as_str())
                                    .or_else(|| payload.get("text").and_then(|v| v.as_str()))
                                {
                                    if let Some(event) = acc.push_text(delta) {
                                        return Some((Ok(event), (sse, acc, done)));
                                    }
                                }
                            }
                            "response.function_call_arguments.delta" => {
                                let index = payload
                                    .get("output_index")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0) as u32;
                                let call_id = payload.get("call_id").and_then(|v| v.as_str());
                                let name = payload.get("name").and_then(|v| v.as_str());
                                let args = payload
                                    .get("delta")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                if let Some(event) = acc.push_tool_args(index, call_id, name, args)
                                {
                                    return Some((Ok(event), (sse, acc, done)));
                                }
                            }
                            "response.output_item.added" => {
                                if let Some(item) = payload.get("item") {
                                    if item.get("type").and_then(|v| v.as_str())
                                        == Some("function_call")
                                    {
                                        let index = payload
                                            .get("output_index")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0)
                                            as u32;
                                        let call_id = item.get("call_id").and_then(|v| v.as_str());
                                        let name = item.get("name").and_then(|v| v.as_str());
                                        let _ = acc.push_tool_args(index, call_id, name, "");
                                    }
                                }
                            }
                            "response.completed" => {
                                done = true;
                                return Some((Ok(acc.completed()), (sse, acc, done)));
                            }
                            _ => {}
                        }
                    }
                }
            }
        },
    )
}

fn build_responses_body(
    call: &AdapterCall<'_>,
    chat: &ChatRequest,
    stream: bool,
) -> Result<Value, forge_module_ai_api::AiError> {
    let (instructions, input) = map_responses_input(&chat.items)?;
    if input.is_empty() && instructions.is_none() {
        return Err(forge_module_ai_api::AiError::invalid_request(
            "chat request has no input",
        ));
    }

    let mut body = json!({
        "model": call.deployment.upstream_model,
        "input": input,
    });
    let obj = body.as_object_mut().unwrap();
    if let Some(instructions) = instructions {
        obj.insert("instructions".into(), Value::String(instructions));
    }
    apply_temperature_top_p_seed(obj, chat, call);
    if let Some(v) = resolved_max_output_tokens(chat, call) {
        obj.insert("max_output_tokens".into(), json!(v));
    }
    apply_reasoning(obj, chat);
    apply_default_extra(obj, call, RESERVED_BODY_KEYS)?;
    apply_tools(obj, &chat.tools);
    apply_text_format(obj, chat)?;
    merge_namespaced_options(&mut body, &chat.provider_options, "openai", RESERVED_BODY_KEYS)?;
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
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })
                })
                .collect(),
        ),
    );
}

fn apply_text_format(
    obj: &mut serde_json::Map<String, Value>,
    chat: &ChatRequest,
) -> Result<(), forge_module_ai_api::AiError> {
    let Some(schema) = &chat.params.response_schema else {
        return Ok(());
    };
    obj.insert(
        "text".into(),
        json!({
            "format": {
                "type": "json_schema",
                "name": "forge_response",
                "schema": schema,
                "strict": true,
            }
        }),
    );
    Ok(())
}

fn map_responses_input(
    items: &[ChatItem],
) -> Result<(Option<String>, Vec<Value>), forge_module_ai_api::AiError> {
    let mut instructions = None;
    let mut input = Vec::new();

    for item in items {
        match item {
            ChatItem::Message {
                role: MessageRole::System,
                content,
            } => {
                let text = text_parts_joined(content);
                instructions = Some(match instructions {
                    Some(prev) => format!("{prev}\n{text}"),
                    None => text,
                });
            }
            ChatItem::Message { role, content } => {
                input.push(json!({
                    "role": role_str_responses(*role),
                    "content": map_input_content(content)?,
                }));
            }
            ChatItem::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                input.push(json!({
                    "type": "function_call",
                    "call_id": call_id,
                    "name": name,
                    "arguments": arguments_to_string(arguments),
                }));
            }
            ChatItem::ToolResult { call_id, output } => {
                let output = match output {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": call_id,
                    "output": output,
                }));
            }
        }
    }
    Ok((instructions, input))
}

fn role_str_responses(role: MessageRole) -> &'static str {
    match role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::Tool => "user",
    }
}

fn map_input_content(parts: &[ContentPart]) -> Result<Value, forge_module_ai_api::AiError> {
    if parts.len() == 1 {
        if let ContentPart::Text { text } = &parts[0] {
            return Ok(Value::String(text.clone()));
        }
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        out.push(match part {
            ContentPart::Text { text } => json!({"type": "input_text", "text": text}),
            ContentPart::Image { source } => json!({
                "type": "input_image",
                "image_url": source.uri,
            }),
            ContentPart::Audio { source } => json!({
                "type": "input_audio",
                "input_audio": { "data": source.uri }
            }),
            ContentPart::Video { source } => json!({
                "type": "input_file",
                "file_url": source.uri,
            }),
            ContentPart::Document { source } => json!({
                "type": "input_file",
                "file_url": source.uri,
            }),
        });
    }
    Ok(Value::Array(out))
}

struct ParsedResponses {
    output: ModelOutput,
    usage: forge_module_ai_api::Usage,
    finish_reason: Option<String>,
    provider_request_id: Option<String>,
}

fn parse_responses(json: &Value) -> Result<ParsedResponses, forge_module_ai_api::AiError> {
    let mut text = String::new();
    let mut tool_calls = BTreeMap::new();
    let mut idx = 0u32;

    if let Some(output) = json.get("output").and_then(|v| v.as_array()) {
        for item in output {
            match item.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "message" => {
                    if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                        for part in content {
                            let part_type = part.get("type").and_then(|v| v.as_str()).unwrap_or("");
                            if matches!(part_type, "output_text" | "text") {
                                if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                                    text.push_str(t);
                                }
                            }
                        }
                    }
                }
                "function_call" => {
                    tool_calls.insert(
                        idx,
                        AccumToolCall {
                            call_id: item
                                .get("call_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            name: item
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            arguments: item
                                .get("arguments")
                                .and_then(|v| v.as_str())
                                .unwrap_or("{}")
                                .to_string(),
                        },
                    );
                    idx += 1;
                }
                _ => {}
            }
        }
    }

    if text.is_empty() {
        if let Some(t) = json.get("output_text").and_then(|v| v.as_str()) {
            text.push_str(t);
        }
    }

    Ok(ParsedResponses {
        output: build_chat_output(&text, &tool_calls),
        usage: json.get("usage").map(parse_usage).unwrap_or_default(),
        finish_reason: json
            .get("status")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        provider_request_id: json.get("id").and_then(|v| v.as_str()).map(str::to_string),
    })
}
