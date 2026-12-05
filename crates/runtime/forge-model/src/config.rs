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

/// Resolved HTTP endpoint for a named provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEndpoint {
    pub base_url: String,
    pub api_key_env: String,
    pub via_gateway: bool,
    pub budget_advisory: bool,
    pub budget_owner: Option<String>,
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

    /// Resolve the model for a purpose; omitted purposes fall back to `default`.
    pub fn model_for(&self, purpose: Purpose) -> &ModelId {
        self.purposes.get(&purpose).unwrap_or(&self.default)
    }

    /// Effective OpenAI-compatible base URL: top-level `gateway_url` wins.
    ///
    /// When a gateway is set, local budget checks become advisory (`budget_advisory`).
    pub fn provider_endpoint(&self, provider: &str) -> Option<ProviderEndpoint> {
        let cfg = self.providers.get(provider)?;
        let (base_url, via_gateway) = if let Some(gw) = self
            .gateway_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            (gw.trim_end_matches('/').to_string(), true)
        } else if let Some(gw) = cfg.gateway_url.as_deref().filter(|s| !s.trim().is_empty()) {
            (gw.trim_end_matches('/').to_string(), true)
        } else {
            (cfg.base_url.trim_end_matches('/').to_string(), false)
        };
        Some(ProviderEndpoint {
            base_url,
            api_key_env: cfg.api_key_env.clone(),
            via_gateway,
            budget_advisory: via_gateway,
            budget_owner: if via_gateway {
                Some("external_gateway".into())
            } else {
                None
            },
        })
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

#[derive(Debug, Deserialize)]
struct AiToml {
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    gateway_url: Option<String>,
    #[serde(default)]
    purposes: HashMap<String, String>,
    #[serde(default)]
    providers: HashMap<String, ProviderToml>,
    #[serde(default)]
    fallback: HashMap<String, Vec<String>>,
    #[serde(default)]
    limits: Option<LimitsToml>,
    #[serde(default)]
    models: Vec<ModelToml>,
}

#[derive(Debug, Deserialize)]
struct ProviderToml {
    base_url: String,
    api_key_env: String,
    #[serde(default)]
    gateway_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LimitsToml {
    #[serde(default = "default_cost")]
    max_cost_per_run_micros: u64,
    #[serde(default = "default_tokens")]
    max_tokens_per_call: u32,
}

fn default_cost() -> u64 {
    5_000_000
}
fn default_tokens() -> u32 {
    8_192
}

#[derive(Debug, Deserialize)]
struct ModelToml {
    id: String,
    provider: String,
    #[serde(default)]
    tools: bool,
    #[serde(default)]
    json_schema: bool,
    #[serde(default)]
    vision: bool,
    #[serde(default)]
    streaming: bool,
    context_window: u32,
    #[serde(default)]
    cost_per_1k_input: f64,
    #[serde(default)]
    cost_per_1k_output: f64,
}

/// Load and validate `[ai]` from a profile. Absent section → disabled config.
pub fn load_ai_config(profile: &ProfileManifest) -> Result<AiConfig, ConfigError> {
    let Some(ai_value) = profile.ai.as_ref() else {
        return Ok(AiConfig::disabled());
    };
    let raw: AiToml = ai_value
        .clone()
        .try_into()
        .map_err(|e| ConfigError::Invalid(format!("parse [ai]: {e}")))?;
    build_ai_config(raw)
}

fn build_ai_config(raw: AiToml) -> Result<AiConfig, ConfigError> {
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
