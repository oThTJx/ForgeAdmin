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

/// Curated upstream model id for Admin searchable catalogs (not a live `/models` probe).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuggestedModel {
    pub upstream_model: String,
    pub operation: OperationKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_per_million: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_million: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderPreset {
    pub id: String,
    pub version: u32,
    pub display_name: String,
    pub auth: AuthScheme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    #[serde(default)]
    pub default_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub default_base_url: Option<String>,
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
    /// Operator catalog for searchable model pickers (Phase A; live list is later).
    #[serde(default)]
    pub suggested_models: Vec<SuggestedModel>,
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

fn suggested(
    upstream_model: &str,
    operation: OperationKind,
    label: &str,
    input_per_million: Option<f64>,
    output_per_million: Option<f64>,
) -> SuggestedModel {
    SuggestedModel {
        upstream_model: upstream_model.into(),
        operation,
        label: Some(label.into()),
        input_per_million,
        output_per_million,
    }
}

fn builtin_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "openai".into(),
            version: 1,
            display_name: "OpenAI".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://platform.openai.com/docs/api-reference/introduction".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.openai.com/v1".into()),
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
            suggested_models: vec![
                suggested(
                    "gpt-4o-mini",
                    OperationKind::Chat,
                    "GPT-4o mini",
                    Some(0.15),
                    Some(0.6),
                ),
                suggested(
                    "gpt-4o",
                    OperationKind::Chat,
                    "GPT-4o",
                    Some(2.5),
                    Some(10.0),
                ),
                suggested(
                    "text-embedding-3-small",
                    OperationKind::Embedding,
                    "Embedding 3 small",
                    Some(0.02),
                    None,
                ),
                suggested(
                    "text-embedding-3-large",
                    OperationKind::Embedding,
                    "Embedding 3 large",
                    Some(0.13),
                    None,
                ),
            ],
        },
        ProviderPreset {
            id: "azure_openai".into(),
            version: 1,
            display_name: "Azure OpenAI".into(),
            auth: AuthScheme::AzureApiKey,
            docs_url: Some("https://learn.microsoft.com/azure/ai-services/openai/".into()),
            default_headers: BTreeMap::from([("api-key".into(), "".into())]),
            default_base_url: None,
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
            suggested_models: vec![
                suggested(
                    "gpt-4o-mini",
                    OperationKind::Chat,
                    "GPT-4o mini (deployment name)",
                    None,
                    None,
                ),
                suggested(
                    "gpt-4o",
                    OperationKind::Chat,
                    "GPT-4o (deployment name)",
                    None,
                    None,
                ),
            ],
        },
        ProviderPreset {
            id: "anthropic".into(),
            version: 1,
            display_name: "Anthropic".into(),
            auth: AuthScheme::AnthropicApiKey,
            docs_url: Some("https://docs.anthropic.com/en/api/getting-started".into()),
            default_headers: BTreeMap::from([
                ("anthropic-version".into(), "2023-06-01".into()),
                ("x-api-key".into(), "".into()),
            ]),
            default_base_url: Some("https://api.anthropic.com".into()),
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
            suggested_models: vec![
                suggested(
                    "claude-sonnet-4-20250514",
                    OperationKind::Chat,
                    "Claude Sonnet 4",
                    Some(3.0),
                    Some(15.0),
                ),
                suggested(
                    "claude-haiku-4-5-20251001",
                    OperationKind::Chat,
                    "Claude Haiku 4.5",
                    Some(1.0),
                    Some(5.0),
                ),
            ],
        },
        ProviderPreset {
            id: "deepseek".into(),
            version: 1,
            display_name: "DeepSeek".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://api-docs.deepseek.com/".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.deepseek.com".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
            suggested_models: vec![
                suggested(
                    "deepseek-chat",
                    OperationKind::Chat,
                    "DeepSeek Chat",
                    None,
                    None,
                ),
                suggested(
                    "deepseek-reasoner",
                    OperationKind::Chat,
                    "DeepSeek Reasoner",
                    None,
                    None,
                ),
            ],
        },
        ProviderPreset {
            id: "moonshot_kimi".into(),
            version: 1,
            display_name: "Moonshot / Kimi".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://platform.moonshot.cn/docs".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://api.moonshot.cn/v1".into()),
            operation_defaults: BTreeMap::from([(
                OperationKind::Chat,
                openai_compatible_chat("openai_chat", "/chat/completions"),
            )]),
            parameter_schema: max_tokens_aliases(),
            capability_defaults: BTreeMap::from([(OperationKind::Chat, chat_caps(true, true))]),
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
            suggested_models: vec![
                suggested(
                    "moonshot-v1-8k",
                    OperationKind::Chat,
                    "Moonshot v1 8k",
                    None,
                    None,
                ),
                suggested(
                    "moonshot-v1-32k",
                    OperationKind::Chat,
                    "Moonshot v1 32k",
                    None,
                    None,
                ),
                suggested(
                    "kimi-latest",
                    OperationKind::Chat,
                    "Kimi Latest",
                    None,
                    None,
                ),
            ],
        },
        ProviderPreset {
            id: "alibaba_bailian".into(),
            version: 1,
            // China (Beijing) DashScope OpenAI-compatible — see Bailian Base URL docs.
            display_name: "Alibaba Bailian (China)".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://help.aliyun.com/zh/model-studio/base-url".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://dashscope.aliyuncs.com/compatible-mode/v1".into()),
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
            // Bailian: account-level + per-model RPM/TPM (see rate-limit docs). Leave empty;
            // operators set connection / deployment policies in Admin.
            rate_limit_defaults: BTreeMap::new(),
            rate_limit_headers: openai_rate_headers(),
            provider_error_codes: common_error_codes(),
            suggested_models: vec![
                suggested("qwen-plus", OperationKind::Chat, "Qwen Plus", None, None),
                suggested("qwen-turbo", OperationKind::Chat, "Qwen Turbo", None, None),
                suggested("qwen-max", OperationKind::Chat, "Qwen Max", None, None),
                suggested(
                    "text-embedding-v3",
                    OperationKind::Embedding,
                    "Text Embedding V3",
                    None,
                    None,
                ),
            ],
        },
        ProviderPreset {
            id: "alibaba_bailian_intl".into(),
            version: 1,
            // Singapore / international DashScope — different host from China.
            display_name: "Alibaba Bailian (International)".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://help.aliyun.com/zh/model-studio/base-url".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1".into()),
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
            suggested_models: vec![
                suggested("qwen-plus", OperationKind::Chat, "Qwen Plus", None, None),
                suggested("qwen-turbo", OperationKind::Chat, "Qwen Turbo", None, None),
                suggested("qwen-max", OperationKind::Chat, "Qwen Max", None, None),
            ],
        },
        ProviderPreset {
            id: "volcengine_ark".into(),
            version: 1,
            display_name: "Volcengine Ark".into(),
            auth: AuthScheme::Bearer,
            docs_url: Some("https://www.volcengine.com/docs/82379".into()),
            default_headers: BTreeMap::new(),
            default_base_url: Some("https://ark.cn-beijing.volces.com/api/v3".into()),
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
            suggested_models: Vec::new(),
        },
        ProviderPreset {
            id: "custom_openai_compatible".into(),
            version: 1,
            display_name: "Custom OpenAI-compatible".into(),
            auth: AuthScheme::Bearer,
            docs_url: None,
            default_headers: BTreeMap::new(),
            default_base_url: None,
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
            suggested_models: Vec::new(),
        },
    ]
}
