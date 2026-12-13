//! Versioned, read-only Provider Preset catalog.

use std::collections::BTreeMap;

use forge_module_ai_api::{AdapterId, OperationKind};
use serde::{Deserialize, Serialize};

use crate::snapshot::{HttpMethod, OperationCapabilities};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthScheme {
    Bearer,
    ApiKeyHeader,
    AnthropicApiKey,
    AzureApiKey,
}

impl AuthScheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bearer => "bearer",
            Self::ApiKeyHeader => "api_key_header",
            Self::AnthropicApiKey => "anthropic_api_key",
            Self::AzureApiKey => "azure_api_key",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetEndpoint {
    pub adapter_id: AdapterId,
    pub endpoint_path: String,
    pub method: HttpMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RateLimitHeaderMap {
    pub retry_after: Vec<String>,
    pub remaining_requests: Vec<String>,
    pub remaining_tokens: Vec<String>,
    pub request_reset: Vec<String>,
    pub token_reset: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RateLimitPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests_per_minute: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_minute: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ParameterSchema {
    /// Canonical Forge param -> vendor field name.
    pub aliases: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderPreset {
    pub id: String,
    pub version: u32,
    pub display_name: String,
    pub auth: AuthScheme,
    #[serde(default)]
    pub default_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub default_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    #[serde(default)]
    pub operation_defaults: BTreeMap<OperationKind, PresetEndpoint>,
    #[serde(default)]
    pub parameter_schema: ParameterSchema,
    #[serde(default)]
    pub capability_defaults: BTreeMap<OperationKind, OperationCapabilities>,
    #[serde(default)]
    pub rate_limit_defaults: BTreeMap<OperationKind, RateLimitPolicy>,
    #[serde(default)]
    pub rate_limit_headers: RateLimitHeaderMap,
    #[serde(default)]
    pub provider_error_codes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct PresetRegistry {
    by_id: BTreeMap<String, ProviderPreset>,
}

impl PresetRegistry {
    pub fn builtins() -> Self {
        let mut registry = Self::default();
        for preset in builtin_presets() {
            registry.by_id.insert(preset.id.clone(), preset);
        }
        registry
    }

    pub fn get(&self, id: &str) -> Option<&ProviderPreset> {
        self.by_id.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.by_id.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

fn openai_rate_headers() -> RateLimitHeaderMap {
    RateLimitHeaderMap {
        retry_after: vec!["retry-after".into()],
        remaining_requests: vec!["x-ratelimit-remaining-requests".into()],
        remaining_tokens: vec!["x-ratelimit-remaining-tokens".into()],
        request_reset: vec!["x-ratelimit-reset-requests".into()],
        token_reset: vec!["x-ratelimit-reset-tokens".into()],
    }
}

fn anthropic_rate_headers() -> RateLimitHeaderMap {
    RateLimitHeaderMap {
        retry_after: vec!["retry-after".into()],
        remaining_requests: vec!["anthropic-ratelimit-requests-remaining".into()],
        remaining_tokens: vec!["anthropic-ratelimit-tokens-remaining".into()],
        request_reset: vec!["anthropic-ratelimit-requests-reset".into()],
        token_reset: vec!["anthropic-ratelimit-tokens-reset".into()],
    }
}

fn common_error_codes() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("429".into(), "AI_RATE_LIMITED".into()),
        ("insufficient_quota".into(), "AI_QUOTA_EXHAUSTED".into()),
        ("rate_limit_exceeded".into(), "AI_RATE_LIMITED".into()),
        ("invalid_api_key".into(), "AI_PROVIDER_AUTH".into()),
        ("authentication_error".into(), "AI_PROVIDER_AUTH".into()),
    ])
}

fn chat_caps(streaming: bool, tools: bool) -> OperationCapabilities {
    OperationCapabilities {
        tools,
        json_schema: tools,
        streaming,
        vision: false,
        context_window: 128_000,
        max_output_tokens: 8192,
        embedding_dimensions: None,
        rerank_max_docs: None,
    }
}

fn openai_compatible_chat(adapter: &str, path: &str) -> PresetEndpoint {
    PresetEndpoint {
        adapter_id: AdapterId::new(adapter),
        endpoint_path: path.into(),
        method: HttpMethod::Post,
        stream_path: Some(path.into()),
    }
}

fn openai_media(path: &str) -> PresetEndpoint {
    PresetEndpoint {
        adapter_id: AdapterId::new("openai_media"),
        endpoint_path: path.into(),
        method: HttpMethod::Post,
        stream_path: None,
    }
}

fn openai_media_operation_defaults() -> BTreeMap<OperationKind, PresetEndpoint> {
    BTreeMap::from([
        (
            OperationKind::ImageGeneration,
            openai_media("/images/generations"),
        ),
        (
            OperationKind::SpeechToText,
            openai_media("/audio/transcriptions"),
        ),
        (OperationKind::TextToSpeech, openai_media("/audio/speech")),
        (OperationKind::VideoGeneration, openai_media("/videos")),
    ])
}

fn max_tokens_aliases() -> ParameterSchema {
    ParameterSchema {
        aliases: BTreeMap::from([
            ("max_output_tokens".into(), "max_tokens".into()),
            ("temperature".into(), "temperature".into()),
        ]),
    }
}

fn builtin_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "openai".into(),
            version: 1,
            display_name: "OpenAI".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.openai.com/v1".into()),
            docs_url: Some("https://platform.openai.com/docs/api-reference/introduction".into()),
            operation_defaults: {
                let mut defaults = BTreeMap::from([
                    (
                        OperationKind::Chat,
                        openai_compatible_chat("openai_chat", "/chat/completions"),
                    ),
                    (
                        OperationKind::Embedding,
                        PresetEndpoint {
                            adapter_id: AdapterId::new("openai_embeddings"),
                            endpoint_path: "/embeddings".into(),
                            method: HttpMethod::Post,
                            stream_path: None,
                        },
                    ),
                ]);
                defaults.extend(openai_media_operation_defaults());
                defaults
            },
            parameter_schema: ParameterSchema {
                aliases: BTreeMap::from([
                    ("max_output_tokens".into(), "max_completion_tokens".into()),
                    ("temperature".into(), "temperature".into()),
                ]),
            },
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::from([(
                OperationKind::Chat,
                RateLimitPolicy {
                    requests_per_minute: Some(500),
                    tokens_per_minute: Some(200_000),
                    max_concurrency: Some(32),
                },
            )]),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "azure_openai".into(),
            version: 1,
            display_name: "Azure OpenAI".into(),
            auth: AuthScheme::AzureApiKey,
            default_headers: BTreeMap::from([("api-key".into(), "".into())]),
            default_base_url: None,
            docs_url: Some("https://learn.microsoft.com/azure/ai-services/openai/reference".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "anthropic".into(),
            version: 1,
            display_name: "Anthropic".into(),
            auth: AuthScheme::AnthropicApiKey,
            default_headers: BTreeMap::from([
                ("anthropic-version".into(), "2023-06-01".into()),
                ("x-api-key".into(), "".into()),
            ]),
            default_base_url: Some("https://api.anthropic.com".into()),
            docs_url: Some("https://docs.anthropic.com/en/api/messages".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                PresetEndpoint {
                    adapter_id: AdapterId::new("anthropic_messages"),
                    endpoint_path: "/v1/messages".into(),
                    method: HttpMethod::Post,
                    stream_path: Some("/v1/messages".into()),
                },
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::from([(
                OperationKind::Chat,
                RateLimitPolicy {
                    requests_per_minute: Some(50),
                    tokens_per_minute: Some(40_000),
                    max_concurrency: Some(8),
                },
            )]),
            rate_limit_headers: anthropic_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "deepseek".into(),
            version: 1,
            display_name: "DeepSeek".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.deepseek.com".into()),
            docs_url: Some("https://api-docs.deepseek.com/".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "moonshot_kimi".into(),
            version: 1,
            display_name: "Moonshot / Kimi".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.moonshot.cn/v1".into()),
            docs_url: Some("https://platform.moonshot.cn/docs/".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "alibaba_bailian".into(),
            version: 1,
            display_name: "Alibaba Bailian / Qwen".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://dashscope.aliyuncs.com/compatible-mode/v1".into()),
            docs_url: Some("https://help.aliyun.com/zh/model-studio/developer-reference/".into()),
            operation_defaults: BTreeMap::from([
                (
                    OperationKind::Chat,
                    openai_compatible_chat("openai_chat", "/chat/completions"),
                ),
                (
                    OperationKind::Embedding,
                    PresetEndpoint {
                        adapter_id: AdapterId::new("openai_embeddings"),
                        endpoint_path: "/embeddings".into(),
                        method: HttpMethod::Post,
                        stream_path: None,
                    },
                ),
            ]),
            parameter_schema: ParameterSchema {
                aliases: BTreeMap::from([
                    ("max_output_tokens".into(), "max_tokens".into()),
                    ("enable_thinking".into(), "enable_thinking".into()),
                ]),
            },
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "volcengine_ark".into(),
            version: 1,
            display_name: "Volcengine Ark".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://ark.cn-beijing.volces.com/api/v3".into()),
            docs_url: Some("https://www.volcengine.com/docs/82379".into()),
            operation_defaults: BTreeMap::from([
                (
                    OperationKind::Chat,
                    openai_compatible_chat("openai_chat", "/chat/completions"),
                ),
                (
                    OperationKind::Embedding,
                    PresetEndpoint {
                        adapter_id: AdapterId::new("openai_embeddings"),
                        endpoint_path: "/embeddings".into(),
                        method: HttpMethod::Post,
                        stream_path: None,
                    },
                ),
            ]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
        ProviderPreset {
            id: "custom_openai_compatible".into(),
            version: 1,
            display_name: "Custom OpenAI-compatible".into(),
            auth: AuthScheme::Bearer,
            default_headers: BTreeMap::new(),
            default_base_url: None,
            docs_url: None,
            operation_defaults: {
                let mut defaults = BTreeMap::from([(
                    OperationKind::Chat,
                    openai_compatible_chat("openai_chat", "/chat/completions"),
                )]);
                defaults.extend(openai_media_operation_defaults());
                defaults
            },
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
        },
    ]
}
