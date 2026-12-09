//! Assistant Profile section helpers.

use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
pub struct KnowledgeTable {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub index: Option<String>,
}

/// True when `[assistant.knowledge]` is present and not explicitly disabled.
pub fn knowledge_enabled(assistant: Option<&toml::Value>) -> bool {
    knowledge_section(assistant)
        .map(|k| k.enabled.unwrap_or(true))
        .unwrap_or(false)
}

pub fn knowledge_section(assistant: Option<&toml::Value>) -> Option<KnowledgeTable> {
    let assistant = assistant?;
    let raw = assistant.get("knowledge")?;
    raw.clone().try_into().ok()
}

pub fn resolve_kb_index_path_from(
    configured: &str,
    manifest_root: &Path,
    cwd: &Path,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let p = PathBuf::from(configured);
    if p.is_absolute() {
        return p;
    }
    let from_manifest = manifest_root.join(configured);
    if exists(&from_manifest) {
        return from_manifest;
    }
    let from_cwd = cwd.join(configured);
    if exists(&from_cwd) {
        return from_cwd;
    }
    from_manifest
}

pub fn resolve_kb_index_path(configured: &str) -> PathBuf {
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let cwd = std::env::current_dir().unwrap_or_else(|_| manifest_root.clone());
    resolve_kb_index_path_from(configured, &manifest_root, &cwd, |candidate| {
        candidate.exists()
    })
}
