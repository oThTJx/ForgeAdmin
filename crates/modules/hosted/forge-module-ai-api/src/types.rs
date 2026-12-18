//! Stable AI gateway DTOs and error codes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stable business route identifier (`namespace.purpose`, e.g. `platform.chat`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RouteKey(String);

impl RouteKey {
    pub fn parse(raw: &str) -> Result<Self, RouteKeyError> {
        if raw.is_empty() {
            return Err(RouteKeyError::Empty);
        }
        let mut parts = raw.split('.');
        let mut count = 0usize;
        for part in parts.by_ref() {
            count += 1;
            if part.is_empty() {
                return Err(RouteKeyError::EmptySegment);
            }
            let mut chars = part.chars();
            let Some(first) = chars.next() else {
                return Err(RouteKeyError::EmptySegment);
            };
            if !first.is_ascii_lowercase() {
                return Err(RouteKeyError::InvalidSegment);
            }
            if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                return Err(RouteKeyError::InvalidSegment);
            }
        }
        if count < 2 {
            return Err(RouteKeyError::TooFewSegments);
        }
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RouteKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteKeyError {
    #[error("route key is empty")]
    Empty,
    #[error("route key segment is empty")]
    EmptySegment,
    #[error("route key segment is invalid")]
    InvalidSegment,
    #[error("route key needs at least two segments")]
    TooFewSegments,
}

/// Normalized gateway operation kinds (extensible only via new DTO + adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Chat,
    Embedding,
    Rerank,
    Translation,
    ImageGeneration,
    ImageEdit,
    SpeechToText,
    TextToSpeech,
    Realtime,
    VideoGeneration,
}

impl OperationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Embedding => "embedding",
            Self::Rerank => "rerank",
            Self::Translation => "translation",
            Self::ImageGeneration => "image_generation",
            Self::ImageEdit => "image_edit",
            Self::SpeechToText => "speech_to_text",
            Self::TextToSpeech => "text_to_speech",
            Self::Realtime => "realtime",
            Self::VideoGeneration => "video_generation",
        }
    }
}

/// Compiled protocol / vendor adapter identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AdapterId(String);

impl AdapterId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingScheme {
    Tokens {
        input_per_million: f64,
        output_per_million: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cached_input_per_million: Option<f64>,
    },
    PerImage {
        price_per_image: f64,
    },
    PerSecond {
        price_per_second: f64,
    },
    PerCharacter {
        price_per_character: f64,
    },
    Hybrid(Vec<BillingComponent>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingComponent {
    Tokens {
        input_per_million: f64,
        output_per_million: f64,
    },
    PerImage {
        price_per_image: f64,
    },
    PerSecond {
        price_per_second: f64,
    },
    PerCharacter {
        price_per_character: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataPolicy {
    #[default]
    Standard,
    Restricted,
    NoTraining,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallContext {
    pub request_id: String,
    pub trace_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// Tenant-product instance this call is billed to (W7-3 outlet wiring).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_product_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// Absolute deadline as Unix epoch milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub data_policy: DataPolicy,
}

impl CallContext {
    pub fn new(request_id: impl Into<String>, trace_id: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            trace_id: trace_id.into(),
            tenant_id: None,
            tenant_product_id: None,
            actor_id: None,
            run_id: None,
            deadline_unix_ms: None,
            idempotency_key: None,
            data_policy: DataPolicy::Standard,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptRef {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaRef {
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Expiry as Unix epoch milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text { text: String },
    Image { source: MediaRef },
    Audio { source: MediaRef },
    Video { source: MediaRef },
    Document { source: MediaRef },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatItem {
    Message {
        role: MessageRole,
        content: Vec<ContentPart>,
    },
    ToolCall {
        call_id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        call_id: String,
        output: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CommonParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub items: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<PromptRef>,
    #[serde(default)]
    pub tools: Vec<ToolSpec>,
    #[serde(default)]
    pub params: CommonParams,
    #[serde(default)]
    pub provider_options: Value,
    /// Variables for the route-bound prompt template. Never forwarded to providers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prompt_vars: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmbeddingRequest {
    pub texts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<u32>,
    #[serde(default)]
    pub provider_options: Value,
}

impl EmbeddingRequest {
    pub fn texts(texts: Vec<String>) -> Self {
        Self {
            texts,
            dimensions: None,
            provider_options: Value::Null,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RerankRequest {
    pub query: String,
    pub documents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_n: Option<u32>,
    #[serde(default)]
    pub provider_options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LanguageTag(String);

impl LanguageTag {
    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationSegment {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_language: Option<LanguageTag>,
    pub target_language: LanguageTag,
    pub segments: Vec<TranslationSegment>,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
    #[serde(default)]
    pub preserve_formatting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<PromptRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageRequest {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_image: Option<MediaRef>,
    #[serde(default)]
    pub provider_options: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeechToTextRequest {
    pub audio: MediaRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<LanguageTag>,
    #[serde(default)]
    pub provider_options: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextToSpeechRequest {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<MediaFormat>,
    #[serde(default)]
    pub provider_options: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoRequest {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default)]
    pub provider_options: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputModality {
    Text,
    Audio,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputModality {
    Text,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    Wav,
    Mp3,
    Opus,
    Pcm16,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealtimeRequest {
    #[serde(default)]
    pub input_modalities: Vec<InputModality>,
    #[serde(default)]
    pub output_modalities: Vec<OutputModality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<PromptRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vad: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_detection: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_format: Option<MediaFormat>,
    #[serde(default)]
    pub tools: Vec<ToolSpec>,
}

impl Default for RealtimeRequest {
    fn default() -> Self {
        Self {
            input_modalities: vec![InputModality::Audio, InputModality::Text],
            output_modalities: vec![OutputModality::Audio, OutputModality::Text],
            instructions: None,
            voice: None,
            vad: None,
            turn_detection: None,
            output_format: None,
            tools: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ModelRequest {
    Chat(ChatRequest),
    Embedding(EmbeddingRequest),
    Rerank(RerankRequest),
    Translation(TranslationRequest),
    Image(ImageRequest),
    SpeechToText(SpeechToTextRequest),
    TextToSpeech(TextToSpeechRequest),
    Video(VideoRequest),
}

impl ModelRequest {
    pub fn operation_kind(&self) -> OperationKind {
        match self {
            Self::Chat(_) => OperationKind::Chat,
            Self::Embedding(_) => OperationKind::Embedding,
            Self::Rerank(_) => OperationKind::Rerank,
            Self::Translation(_) => OperationKind::Translation,
            Self::Image(_) => OperationKind::ImageGeneration,
            Self::SpeechToText(_) => OperationKind::SpeechToText,
            Self::TextToSpeech(_) => OperationKind::TextToSpeech,
            Self::Video(_) => OperationKind::VideoGeneration,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInvocation {
    pub route: RouteKey,
    pub request: ModelRequest,
}

impl ModelInvocation {
    pub fn new(route: RouteKey, request: ModelRequest) -> Self {
        Self { route, request }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealtimeInvocation {
    pub route: RouteKey,
    pub request: RealtimeRequest,
}

impl RealtimeInvocation {
    pub fn new(route: RouteKey, request: RealtimeRequest) -> Self {
        Self { route, request }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaJobHandle {
    pub invocation_id: String,
    pub job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub route: RouteKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaJobStatus {
    Accepted,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaJobState {
    pub handle: MediaJobHandle,
    pub status: MediaJobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<ModelOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelOutput {
    Chat {
        items: Vec<ChatItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Embedding {
        vectors: Vec<Vec<f32>>,
        dimensions: u32,
    },
    Rerank {
        rankings: Vec<RerankHit>,
    },
    Translation {
        segments: Vec<TranslatedSegment>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detected_source_language: Option<LanguageTag>,
        #[serde(default)]
        warnings: Vec<String>,
    },
    Media {
        assets: Vec<MediaRef>,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RerankHit {
    pub index: u32,
    pub score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslatedSegment {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    #[serde(default)]
    pub embedding_count: u64,
    #[serde(default)]
    pub document_count: u64,
    #[serde(default)]
    pub image_count: u64,
    #[serde(default)]
    pub audio_seconds: f64,
    #[serde(default)]
    pub video_seconds: f64,
    #[serde(default)]
    pub character_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedInvocation {
    pub deployment_id: String,
    pub provider_connection_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub upstream_model: String,
    pub protocol: AdapterId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_hash: Option<String>,
    pub route_version: u64,
    pub control_plane_version: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptSummary {
    pub deployment_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub rate_delayed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelResponse {
    pub invocation_id: String,
    pub route: RouteKey,
    pub operation: OperationKind,
    pub output: ModelOutput,
    pub resolved: ResolvedInvocation,
    pub usage: Usage,
    pub attempts: Vec<AttemptSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InvocationOutcome {
    Completed(Box<ModelResponse>),
    Accepted(MediaJobHandle),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ProviderFeedback {
    /// Retry-After delay in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_requests: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_reset_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_reset_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StreamEvent {
    TextDelta {
        text: String,
    },
    ToolCallDelta {
        call_id: String,
        name: String,
        arguments_delta: String,
    },
    Error {
        code: String,
        message: String,
    },
    Completed {
        response: Box<ModelResponse>,
    },
}

/// Stable AI error with frozen codes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct AiError {
    code: &'static str,
    message: String,
    #[source]
    source: Option<Box<AiError>>,
}

impl AiError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            source: None,
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn route_kind_mismatch(
        route: RouteKey,
        expected: OperationKind,
        actual: OperationKind,
    ) -> Self {
        Self::new(
            "AI_ROUTE_KIND_MISMATCH",
            format!(
                "route `{route}` expects `{}` but request is `{}`",
                expected.as_str(),
                actual.as_str()
            ),
        )
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new("AI_INVALID_REQUEST", message)
    }

    pub fn route_not_found(route: &RouteKey) -> Self {
        Self::new(
            "AI_ROUTE_NOT_FOUND",
            format!("route `{route}` was not found"),
        )
    }

    pub fn unsupported_operation(op: OperationKind) -> Self {
        Self::new(
            "AI_UNSUPPORTED_OPERATION",
            format!("operation `{}` is unsupported", op.as_str()),
        )
    }

    pub fn cancelled() -> Self {
        Self::new("AI_CANCELLED", "invocation was cancelled")
    }
}

pub mod error_codes {
    pub const AI_INVALID_REQUEST: &str = "AI_INVALID_REQUEST";
    pub const AI_VERSION_CONFLICT: &str = "AI_VERSION_CONFLICT";
    pub const AI_ROUTE_NOT_FOUND: &str = "AI_ROUTE_NOT_FOUND";
    pub const AI_ROUTE_KIND_MISMATCH: &str = "AI_ROUTE_KIND_MISMATCH";
    pub const AI_NO_ELIGIBLE_DEPLOYMENT: &str = "AI_NO_ELIGIBLE_DEPLOYMENT";
    pub const AI_CAPABILITY_UNSATISFIED: &str = "AI_CAPABILITY_UNSATISFIED";
    pub const AI_PROMPT_NOT_FOUND: &str = "AI_PROMPT_NOT_FOUND";
    pub const AI_PROMPT_VARIABLE_MISSING: &str = "AI_PROMPT_VARIABLE_MISSING";
    pub const AI_PROMPT_VALIDATION_FAILED: &str = "AI_PROMPT_VALIDATION_FAILED";
    pub const AI_SCHEMA_VALIDATION_FAILED: &str = "AI_SCHEMA_VALIDATION_FAILED";
    pub const AI_CREDENTIAL_MISSING: &str = "AI_CREDENTIAL_MISSING";
    pub const AI_ALL_CREDENTIALS_COOLING: &str = "AI_ALL_CREDENTIALS_COOLING";
    pub const AI_RATE_LIMITED: &str = "AI_RATE_LIMITED";
    pub const AI_QUOTA_EXHAUSTED: &str = "AI_QUOTA_EXHAUSTED";
    pub const AI_BUDGET_EXCEEDED: &str = "AI_BUDGET_EXCEEDED";
    pub const AI_BUDGET_UNAVAILABLE: &str = "AI_BUDGET_UNAVAILABLE";
    pub const AI_UNPRICED_OPERATION: &str = "AI_UNPRICED_OPERATION";
    pub const AI_DEADLINE_EXCEEDED: &str = "AI_DEADLINE_EXCEEDED";
    pub const AI_PROVIDER_AUTH: &str = "AI_PROVIDER_AUTH";
    pub const AI_PROVIDER_POLICY_DENIED: &str = "AI_PROVIDER_POLICY_DENIED";
    pub const AI_PROVIDER_CONTENT_FILTER: &str = "AI_PROVIDER_CONTENT_FILTER";
    pub const AI_CONTEXT_TOO_LONG: &str = "AI_CONTEXT_TOO_LONG";
    pub const AI_PROVIDER_UNAVAILABLE: &str = "AI_PROVIDER_UNAVAILABLE";
    pub const AI_INVALID_PROVIDER_RESPONSE: &str = "AI_INVALID_PROVIDER_RESPONSE";
    pub const AI_OUTCOME_UNKNOWN: &str = "AI_OUTCOME_UNKNOWN";
    pub const AI_CANCELLED: &str = "AI_CANCELLED";
    pub const AI_UNSUPPORTED_OPERATION: &str = "AI_UNSUPPORTED_OPERATION";
    pub const AI_CONFORMANCE_FAILED: &str = "AI_CONFORMANCE_FAILED";
}
