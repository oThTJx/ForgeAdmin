//! Canonical translation operation (`AdapterId = translation`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_model::{AdapterCall, AdapterFuture, AdapterOutcome, ProviderAdapter};
use forge_module_ai_api::{
    error_codes, AdapterId, ChatItem, ChatRequest, ContentPart, GlossaryEntry, LanguageTag,
    MessageRole, ModelOutput, ModelRequest, OperationKind, PromptRef, TranslatedSegment,
    TranslationRequest, Usage,
};
use serde_json::{json, Value};

use crate::common::{bearer_auth, endpoint_path, header_request_id, parse_usage};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};
use crate::openai_chat::OpenAiChatAdapter;

const ADAPTER_ID: &str = "translation";

#[derive(Clone)]
pub struct TranslationAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
    chat: Arc<OpenAiChatAdapter>,
}

impl TranslationAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        let http = Arc::new(http);
        Self {
            id: AdapterId::new(ADAPTER_ID),
            chat: Arc::new(OpenAiChatAdapter::with_shared(Arc::clone(&http))),
            http,
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            chat: Arc::new(OpenAiChatAdapter::with_shared(Arc::clone(&http))),
            http,
        }
    }
}

impl ProviderAdapter for TranslationAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Translation
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a> {
        Box::pin(async move { self.invoke_inner(call).await })
    }
}

impl TranslationAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let request = expect_translation(call.request)?;
        validate_translation_request(request)?;

        if uses_chat_bridge(&call, request) {
            self.invoke_via_chat(call, request).await
        } else {
            self.invoke_dedicated(call, request).await
        }
    }

    async fn invoke_dedicated(
        &self,
        call: AdapterCall<'_>,
        request: &TranslationRequest,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let body = build_dedicated_body(request);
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
        let parsed = parse_translation_payload(&json, request)?;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage: parsed.usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers)
                .or_else(|| json.get("id").and_then(|v| v.as_str()).map(str::to_string)),
            finish_reason: None,
        })
    }

    async fn invoke_via_chat(
        &self,
        call: AdapterCall<'_>,
        request: &TranslationRequest,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let prompt = request.prompt.as_ref().ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_PROMPT_NOT_FOUND,
                "chat-bridged translation requires PromptRef",
            )
        })?;

        let chat_request = build_chat_bridge_request(request, prompt);
        let model_request = ModelRequest::Chat(chat_request);
        let chat_call = AdapterCall {
            connection: call.connection,
            deployment: call.deployment,
            endpoint: call.endpoint,
            credential: call.credential,
            request: &model_request,
            deadline: call.deadline,
            params: call.params,
            meta: call.meta,
        };
        let outcome = self.chat.invoke(chat_call).await?;
        let text = extract_chat_text(&outcome.output)?;
        let json: Value = serde_json::from_str(text.trim()).map_err(|_| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "translation chat bridge returned non-json content",
            )
        })?;
        let parsed = parse_translation_payload(&json, request)?;
        let mut usage = outcome.usage;
        usage.character_count = parsed.usage.character_count;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage,
            feedback: outcome.feedback,
            provider_request_id: outcome.provider_request_id,
            finish_reason: outcome.finish_reason,
        })
    }
}

fn uses_chat_bridge(call: &AdapterCall<'_>, request: &TranslationRequest) -> bool {
    if request.prompt.is_some() {
        return true;
    }
    let path = call.endpoint.endpoint_path.to_ascii_lowercase();
    path.contains("chat/completions") || path.contains("/responses") || path.contains("/messages")
}

fn expect_translation(
    request: &ModelRequest,
) -> Result<&TranslationRequest, forge_module_ai_api::AiError> {
    match request {
        ModelRequest::Translation(req) => Ok(req),
        other => Err(forge_module_ai_api::AiError::unsupported_operation(
            other.operation_kind(),
        )),
    }
}

pub fn validate_translation_request(
    request: &TranslationRequest,
) -> Result<(), forge_module_ai_api::AiError> {
    if request.segments.is_empty() {
        return Err(forge_module_ai_api::AiError::invalid_request(
            "translation request has no segments",
        ));
    }
    let mut seen = BTreeSet::new();
    for segment in &request.segments {
        if segment.id.trim().is_empty() {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "translation segment id must not be empty",
            ));
        }
        if !seen.insert(segment.id.as_str()) {
            return Err(forge_module_ai_api::AiError::invalid_request(format!(
                "duplicate translation segment id `{}`",
                segment.id
            )));
        }
    }
    validate_glossary(&request.glossary)?;
    Ok(())
}

fn validate_glossary(glossary: &[GlossaryEntry]) -> Result<(), forge_module_ai_api::AiError> {
    let mut by_source: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in glossary {
        let source = entry.source.trim();
        let target = entry.target.trim();
        if source.is_empty() || target.is_empty() {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "glossary entries require non-empty source and target",
            ));
        }
        if let Some(existing) = by_source.insert(source, target) {
            if existing != target {
                return Err(forge_module_ai_api::AiError::invalid_request(format!(
                    "conflicting glossary entries for `{source}`"
                )));
            }
        }
    }
    Ok(())
}

fn build_dedicated_body(request: &TranslationRequest) -> Value {
    let mut body = json!({
        "target_language": request.target_language.as_str(),
        "segments": request.segments.iter().map(|s| json!({
            "id": s.id,
            "text": s.text,
        })).collect::<Vec<_>>(),
        "glossary": request.glossary.iter().map(|g| json!({
            "source": g.source,
            "target": g.target,
        })).collect::<Vec<_>>(),
        "preserve_formatting": request.preserve_formatting,
    });
    if let Some(source) = &request.source_language {
        body["source_language"] = json!(source.as_str());
    }
    if let Some(prompt) = &request.prompt {
        body["prompt"] = json!({
            "key": prompt.key,
            "version": prompt.version,
        });
    }
    body
}

fn build_chat_bridge_request(request: &TranslationRequest, prompt: &PromptRef) -> ChatRequest {
    // Prompt text is owned by the prompt registry / gateway. The bridge only
    // carries PromptRef + structured payload — never an unversioned free-form
    // translation instruction.
    let payload = build_dedicated_body(request);
    ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text {
                text: payload.to_string(),
            }],
        }],
        prompt: Some(prompt.clone()),
        tools: vec![],
        params: forge_module_ai_api::CommonParams {
            response_schema: Some(translation_response_schema(request)),
            ..Default::default()
        },
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    }
}

fn translation_response_schema(request: &TranslationRequest) -> Value {
    let ids: Vec<Value> = request
        .segments
        .iter()
        .map(|s| Value::String(s.id.clone()))
        .collect();
    json!({
        "type": "object",
        "required": ["segments", "preserve_formatting"],
        "properties": {
            "segments": {
                "type": "array",
                "minItems": ids.len(),
                "maxItems": ids.len(),
                "items": {
                    "type": "object",
                    "required": ["id", "text"],
                    "properties": {
                        "id": { "type": "string", "enum": ids },
                        "text": { "type": "string" }
                    }
                }
            },
            "detected_source_language": { "type": "string" },
            "warnings": { "type": "array", "items": { "type": "string" } },
            "preserve_formatting": { "type": "boolean" }
        }
    })
}

fn extract_chat_text(output: &ModelOutput) -> Result<String, forge_module_ai_api::AiError> {
    match output {
        ModelOutput::Chat { text: Some(t), .. } => Ok(t.clone()),
        ModelOutput::Chat { items, .. } => {
            let text = items
                .iter()
                .filter_map(|item| match item {
                    ChatItem::Message {
                        role: MessageRole::Assistant,
                        content,
                    } => content.iter().find_map(|p| match p {
                        ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    }),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            if text.is_empty() {
                Err(forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "translation chat bridge returned empty content",
                ))
            } else {
                Ok(text)
            }
        }
        ModelOutput::Text { text } => Ok(text.clone()),
        _ => Err(forge_module_ai_api::AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "translation chat bridge returned non-text output",
        )),
    }
}

struct ParsedTranslation {
    output: ModelOutput,
    usage: Usage,
}

fn parse_translation_payload(
    json: &Value,
    request: &TranslationRequest,
) -> Result<ParsedTranslation, forge_module_ai_api::AiError> {
    let segments_value = json
        .get("segments")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "translation response missing segments",
            )
        })?;

    if segments_value.len() != request.segments.len() {
        return Err(forge_module_ai_api::AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "translation segment count mismatch",
        ));
    }

    let mut segments = Vec::with_capacity(segments_value.len());
    for (expected, raw) in request.segments.iter().zip(segments_value.iter()) {
        let id = raw.get("id").and_then(|v| v.as_str()).ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "translation segment missing id",
            )
        })?;
        if id != expected.id {
            return Err(forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                format!(
                    "translation segment id mismatch: expected `{}`, got `{id}`",
                    expected.id
                ),
            ));
        }
        let text = raw
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "translation segment missing text",
                )
            })?
            .to_string();
        segments.push(TranslatedSegment {
            id: id.to_string(),
            text,
        });
    }

    if let Some(flag) = json.get("preserve_formatting") {
        let preserved = flag.as_bool().ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "preserve_formatting must be boolean",
            )
        })?;
        if preserved != request.preserve_formatting {
            return Err(forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "preserve_formatting constraint was not honored",
            ));
        }
    } else if request.preserve_formatting {
        return Err(forge_module_ai_api::AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "preserve_formatting constraint missing from response",
        ));
    }

    let detected_source_language = json
        .get("detected_source_language")
        .and_then(|v| v.as_str())
        .map(LanguageTag::new);
    let warnings = json
        .get("warnings")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
    usage.character_count = request
        .segments
        .iter()
        .map(|s| s.text.chars().count() as u64)
        .sum();

    Ok(ParsedTranslation {
        output: ModelOutput::Translation {
            segments,
            detected_source_language,
            warnings,
        },
        usage,
    })
}
