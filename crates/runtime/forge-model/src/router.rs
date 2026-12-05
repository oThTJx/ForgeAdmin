//! Deterministic purpose → model routing with eligibility + fallback.

use crate::config::{AiConfig, Purpose};
use crate::registry::{ModelDescriptor, ModelId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Requirements {
    pub tools: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub min_context: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteError {
    #[error("no eligible model for purpose `{purpose:?}`: missing {missing:?}")]
    NoEligibleModel {
        purpose: Purpose,
        missing: Vec<&'static str>,
    },
    #[error("unknown model `{0}`")]
    UnknownModel(String),
}

/// Resolve a model for `purpose` under `req`. Order: primary → fallbacks.
pub fn resolve(
    config: &AiConfig,
    purpose: Purpose,
    req: Requirements,
) -> Result<ModelId, RouteError> {
    if !config.enabled() {
        return Err(RouteError::NoEligibleModel {
            purpose,
            missing: vec!["ai_disabled"],
        });
    }

    let mut candidates: Vec<String> = Vec::new();
    candidates.push(config.model_for(purpose).0.clone());
    if let Some(fb) = config.fallback.get(&purpose) {
        for id in fb {
            if !candidates.iter().any(|c| c == &id.0) {
                candidates.push(id.0.clone());
            }
        }
    }

    let mut last_missing = Vec::new();
    for id in &candidates {
        let Some(desc) = config.registry.get(id) else {
            return Err(RouteError::UnknownModel(id.clone()));
        };
        match eligibility(desc, req) {
            Ok(()) => return Ok(ModelId(id.clone())),
            Err(missing) => last_missing = missing,
        }
    }

    Err(RouteError::NoEligibleModel {
        purpose,
        missing: last_missing,
    })
}

fn eligibility(desc: &ModelDescriptor, req: Requirements) -> Result<(), Vec<&'static str>> {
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
        missing.push("context_window");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}
