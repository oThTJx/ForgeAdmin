//! Assistant Profile section helpers.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct KnowledgeTable {
    #[serde(default)]
    enabled: Option<bool>,
}

/// True when `[assistant.knowledge]` is present and not explicitly disabled.
pub fn knowledge_enabled(assistant: Option<&toml::Value>) -> bool {
    let Some(assistant) = assistant else {
        return false;
    };
    let Some(raw) = assistant.get("knowledge") else {
        return false;
    };
    match raw.clone().try_into::<KnowledgeTable>() {
        Ok(k) => k.enabled.unwrap_or(true),
        Err(_) => true,
    }
}
