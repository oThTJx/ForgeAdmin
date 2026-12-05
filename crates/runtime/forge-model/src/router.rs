//! Purpose → model routing with capability eligibility (Plan 3A Task 3).

use crate::config::{AiConfig, Purpose};
use crate::registry::ModelId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Requirements {
    pub tools: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub min_context: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteError {
    #[error("no eligible model for purpose {purpose:?}; missing {missing:?}")]
    NoEligibleModel {
        purpose: Purpose,
        missing: Vec<&'static str>,
    },
    #[error("unknown model `{0}`")]
    UnknownModel(String),
    #[error("ai config disabled")]
    Disabled,
}

/// Deterministic: purpose mapping → eligibility → fallback chain.
pub fn resolve(
    config: &AiConfig,
    purpose: Purpose,
    req: Requirements,
) -> Result<ModelId, RouteError> {
    if !config.enabled() {
        return Err(RouteError::Disabled);
    }

    let mut candidates = Vec::new();
    candidates.push(config.model_for(purpose).clone());
    if let Some(fb) = config.fallback.get(&purpose) {
        candidates.extend(fb.iter().cloned());
    }

    let mut last_missing = Vec::new();
    for id in candidates {
        let Some(desc) = config.registry.get(id.as_str()) else {
            return Err(RouteError::UnknownModel(id.0));
        };
        let mut missing = Vec::new();
        if req.tools && !desc.capabilities.tools {
            missing.push("tools");
        }
        if req.json_schema && !desc.capabilities.json_schema {
            missing.push("json_schema");
        }
        if req.vision && !desc.capabilities.vision {
            missing.push("vision");
        }
        if req.min_context > 0 && desc.context_window < req.min_context {
            missing.push("context");
        }
        if missing.is_empty() {
            return Ok(id);
        }
        last_missing = missing;
    }

    Err(RouteError::NoEligibleModel {
        purpose,
        missing: last_missing,
    })
}
