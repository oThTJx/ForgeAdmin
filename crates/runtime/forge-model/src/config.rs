//! `[ai]` profile section loader and validation.

use std::collections::HashMap;

use forge_compose::ProfileManifest;
use serde::{Deserialize, Serialize};

use crate::registry::{ModelCapabilities, ModelDescriptor, ModelId, ModelRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Chat,
    ToolUse,
    Summarize,
    Embed,
    Rerank,
    Extract,
    Judge,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::ToolUse => "tool_use",
            Self::Summarize => "summarize",
            Self::Embed => "embed",
            Self::Rerank => "rerank",
            Self::Extract => "extract",
            Self::Judge => "judge",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "chat" => Some(Self::Chat),
            "tool_use" => Some(Self::ToolUse),
            "summarize" => Some(Self::Summarize),
            "embed" => Some(Self::Embed),
            "rerank" => Some(Self::Rerank),
            "extract" => Some(Self::Extract),
            "judge" => Some(Self::Judge),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub base_url: String,
    pub api_key_env: String,
    pub gateway_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiLimits {
    pub max_cost_per_run_micros: u64,
    pub max_tokens_per_call: u32,
}

impl Default for AiLimits {
    fn default() -> Self {
        Self {
            max_cost_per_run_micros: 5_000_000,
            max_tokens_per_call: 8_192,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AiConfig {
    pub enabled: bool,
    pub default: ModelId,
    pub purposes: HashMap<Purpose, ModelId>,
    pub providers: HashMap<String, ProviderConfig>,
    pub fallback: HashMap<Purpose, Vec<ModelId>>,
    pub limits: AiLimits,
    pub gateway_url: Option<String>,
    pub registry: ModelRegistry,
}

impl AiConfig {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// When `gateway_url` is set, provider `base_url` is ignored for HTTP.
    pub fn uses_external_gateway(&self) -> bool {
        self.gateway_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some()
    }

    /// Effective OpenAI-compatible base URL for a provider.
    pub fn effective_base_url(&self, provider: &str) -> Result<String, ConfigError> {
        if let Some(gw) = self
            .gateway_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(gw.trim_end_matches('/').to_string());
        }
        let p = self
            .providers
            .get(provider)
            .ok_or_else(|| ConfigError::Invalid(format!("unknown provider `{provider}`")))?;
        if let Some(gw) = p
            .gateway_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(gw.trim_end_matches('/').to_string());
        }
        Ok(p.base_url.trim_end_matches('/').to_string())
    }

    /// Resolve the model for a purpose; omitted purposes fall back to `default`.
    pub fn model_for(&self, purpose: Purpose) -> &ModelId {
        self.purposes.get(&purpose).unwrap_or(&self.default)
    }

    pub fn disabled() -> Self {
        Self {
            enabled: false,
            default: ModelId(String::new()),
            purposes: HashMap::new(),
            providers: HashMap::new(),
            fallback: HashMap::new(),
            limits: AiLimits::default(),
            gateway_url: None,
            registry: ModelRegistry::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("unknown model for purpose `{purpose}`: `{model}`")]
    UnknownModel { purpose: String, model: String },
    #[error("invalid ai config: {0}")]
    Invalid(String),
}

/// Admin / JSON form of `[ai]` policy (never stores API keys).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiPolicyDocument {
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub gateway_url: Option<String>,
    #[serde(default)]
    pub purposes: HashMap<String, String>,
    #[serde(default)]
    pub providers: HashMap<String, ProviderDocument>,
    #[serde(default)]
    pub fallback: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub limits: Option<LimitsDocument>,
    #[serde(default)]
    pub models: Vec<ModelDocument>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDocument {
    pub base_url: String,
    pub api_key_env: String,
    #[serde(default)]
    pub gateway_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitsDocument {
    #[serde(default = "default_cost")]
    pub max_cost_per_run_micros: u64,
    #[serde(default = "default_tokens")]
    pub max_tokens_per_call: u32,
}

fn default_cost() -> u64 {
    5_000_000
}
fn default_tokens() -> u32 {
    8_192
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDocument {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub json_schema: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub streaming: bool,
    pub context_window: u32,
    #[serde(default)]
    pub cost_per_1k_input: f64,
    #[serde(default)]
    pub cost_per_1k_output: f64,
}

/// Load and validate `[ai]` from a profile. Absent section → disabled config.
pub fn load_ai_config(profile: &ProfileManifest) -> Result<AiConfig, ConfigError> {
    let Some(ai_value) = profile.ai.as_ref() else {
        return Ok(AiConfig::disabled());
    };
    let raw: AiPolicyDocument = ai_value
        .clone()
        .try_into()
        .map_err(|e| ConfigError::Invalid(format!("parse [ai]: {e}")))?;
    ai_config_from_document(raw)
}

/// Validate an Admin/JSON policy document into a live [`AiConfig`].
pub fn ai_config_from_document(raw: AiPolicyDocument) -> Result<AiConfig, ConfigError> {
    build_ai_config(raw)
}

/// Serialize a live config back to an Admin document (no secrets).
pub fn ai_config_to_document(cfg: &AiConfig) -> AiPolicyDocument {
    if !cfg.enabled() {
        return AiPolicyDocument {
            default: None,
            gateway_url: None,
            purposes: HashMap::new(),
            providers: HashMap::new(),
            fallback: HashMap::new(),
            limits: None,
            models: Vec::new(),
        };
    }
    let mut purposes = HashMap::new();
    for (purpose, model) in &cfg.purposes {
        purposes.insert(purpose.as_str().to_string(), model.0.clone());
    }
    let mut fallback = HashMap::new();
    for (purpose, models) in &cfg.fallback {
        fallback.insert(
            purpose.as_str().to_string(),
            models.iter().map(|m| m.0.clone()).collect(),
        );
    }
    let mut providers = HashMap::new();
    for (name, p) in &cfg.providers {
        providers.insert(
            name.clone(),
            ProviderDocument {
                base_url: p.base_url.clone(),
                api_key_env: p.api_key_env.clone(),
                gateway_url: p.gateway_url.clone(),
            },
        );
    }
    let mut models: Vec<ModelDocument> = cfg
        .registry
        .iter()
        .map(|m| ModelDocument {
            id: m.id.clone(),
            provider: m.provider.clone(),
            tools: m.capabilities.tools,
            json_schema: m.capabilities.json_schema,
            vision: m.capabilities.vision,
            streaming: m.capabilities.streaming,
            context_window: m.context_window,
            cost_per_1k_input: m.cost_per_1k_input,
            cost_per_1k_output: m.cost_per_1k_output,
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    AiPolicyDocument {
        default: Some(cfg.default.0.clone()),
        gateway_url: cfg.gateway_url.clone(),
        purposes,
        providers,
        fallback,
        limits: Some(LimitsDocument {
            max_cost_per_run_micros: cfg.limits.max_cost_per_run_micros,
            max_tokens_per_call: cfg.limits.max_tokens_per_call,
        }),
        models,
    }
}

fn build_ai_config(raw: AiPolicyDocument) -> Result<AiConfig, ConfigError> {
    if raw.models.is_empty() {
        return Err(ConfigError::Invalid(
            "[ai].models must list at least one model".into(),
        ));
    }
    let default_id = raw.default.clone().ok_or_else(|| {
        ConfigError::Invalid("[ai].default is required when [ai] is present".into())
    })?;

    let mut registry = ModelRegistry::new();
    for m in raw.models {
        if m.id.trim().is_empty() {
            return Err(ConfigError::Invalid("model id must not be empty".into()));
        }
        if m.provider.trim().is_empty() {
            return Err(ConfigError::Invalid(format!(
                "model `{}` missing provider",
                m.id
            )));
        }
        if !raw.providers.contains_key(&m.provider) {
            return Err(ConfigError::Invalid(format!(
                "model `{}` references unknown provider `{}`",
                m.id, m.provider
            )));
        }
        registry.insert(ModelDescriptor {
            id: m.id,
            provider: m.provider,
            capabilities: ModelCapabilities {
                tools: m.tools,
                json_schema: m.json_schema,
                vision: m.vision,
                streaming: m.streaming,
            },
            context_window: m.context_window,
            cost_per_1k_input: m.cost_per_1k_input,
            cost_per_1k_output: m.cost_per_1k_output,
        });
    }

    if !registry.contains(&default_id) {
        return Err(ConfigError::UnknownModel {
            purpose: "default".into(),
            model: default_id,
        });
    }

    let mut purposes = HashMap::new();
    for (key, model) in raw.purposes {
        let purpose = Purpose::parse(&key)
            .ok_or_else(|| ConfigError::Invalid(format!("unknown purpose key `{key}`")))?;
        if !registry.contains(&model) {
            return Err(ConfigError::UnknownModel {
                purpose: purpose.as_str().into(),
                model,
            });
        }
        purposes.insert(purpose, ModelId(model));
    }

    let mut fallback = HashMap::new();
    for (key, models) in raw.fallback {
        let purpose = Purpose::parse(&key)
            .ok_or_else(|| ConfigError::Invalid(format!("unknown fallback purpose `{key}`")))?;
        let mut ids = Vec::new();
        for model in models {
            if !registry.contains(&model) {
                return Err(ConfigError::UnknownModel {
                    purpose: format!("fallback:{key}"),
                    model,
                });
            }
            ids.push(ModelId(model));
        }
        fallback.insert(purpose, ids);
    }

    let mut providers = HashMap::new();
    for (name, p) in raw.providers {
        if p.api_key_env.trim().is_empty() {
            return Err(ConfigError::Invalid(format!(
                "provider `{name}` api_key_env must not be empty"
            )));
        }
        if p.base_url.trim().is_empty() {
            return Err(ConfigError::Invalid(format!(
                "provider `{name}` base_url must not be empty"
            )));
        }
        providers.insert(
            name,
            ProviderConfig {
                base_url: p.base_url,
                api_key_env: p.api_key_env,
                gateway_url: p.gateway_url,
            },
        );
    }

    let limits = raw
        .limits
        .map(|l| AiLimits {
            max_cost_per_run_micros: l.max_cost_per_run_micros,
            max_tokens_per_call: l.max_tokens_per_call,
        })
        .unwrap_or_default();

    Ok(AiConfig {
        enabled: true,
        default: ModelId(default_id),
        purposes,
        providers,
        fallback,
        limits,
        gateway_url: raw.gateway_url.filter(|s| !s.trim().is_empty()),
        registry,
    })
}
