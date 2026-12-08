//! Knowledge-base wiring for the assistant feature.

use forge_assistant::PgDocsToolSource;
use forge_data_postgres::PgDatabase;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

#[derive(Debug, Deserialize)]
struct ProfileKnowledgeFile {
    #[serde(default)]
    assistant: Option<AssistantKnowledgeTable>,
}

#[derive(Debug, Deserialize)]
struct AssistantKnowledgeTable {
    #[serde(default)]
    knowledge: Option<KnowledgeTable>,
}

#[derive(Debug, Clone, Deserialize)]
struct KnowledgeTable {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    index: Option<String>,
}

fn knowledge_section() -> KnowledgeTable {
    toml::from_str::<ProfileKnowledgeFile>(PROFILE_TOML)
        .ok()
        .and_then(|p| p.assistant)
        .and_then(|a| a.knowledge)
        .unwrap_or(KnowledgeTable {
            enabled: Some(false),
            tool: Some("docs.search".into()),
            index: Some("scripts/kb/out/index.json".into()),
        })
}

fn resolve_kb_index_path_from(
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
    // Keep a stable absolute path so a later rebuild can use the same location
    // after the index is generated.
    from_manifest
}

fn resolve_kb_index_path(configured: &str) -> PathBuf {
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let cwd = std::env::current_dir().unwrap_or_else(|_| manifest_root.clone());
    resolve_kb_index_path_from(configured, &manifest_root, &cwd, |candidate| {
        candidate.exists()
    })
}

pub async fn load_docs_source(
    db: &PgDatabase,
) -> Result<(Arc<dyn forge_assistant::ToolSource>, crate::http::KbGateway), String> {
    let cfg = knowledge_section();
    let enabled = cfg.enabled.unwrap_or(true);
    let tool = cfg.tool.unwrap_or_else(|| "docs.search".into());
    let index_rel = cfg
        .index
        .unwrap_or_else(|| "scripts/kb/out/index.json".into());
    let index = resolve_kb_index_path(&index_rel);

    let src = PgDocsToolSource::new(db);
    src.ensure_schema()
        .await
        .map_err(|e| format!("kb schema: {e}"))?;
    if enabled && index.exists() {
        src.load_index_file(&index)
            .await
            .map_err(|e| format!("kb index: {e}"))?;
    }
    let gateway = crate::http::KbGateway::pg(enabled, tool, index, src.clone());
    Ok((Arc::new(src), gateway))
}

#[cfg(test)]
mod tests {
    use super::resolve_kb_index_path_from;
    use std::path::{Path, PathBuf};

    const INDEX: &str = "scripts/kb/out/index.json";

    #[test]
    fn resolves_a_relative_index_from_the_process_working_directory() {
        let manifest_root = Path::new("/build/app");
        let cwd = Path::new("/runtime/app");
        let resolved = resolve_kb_index_path_from(INDEX, manifest_root, cwd, |candidate| {
            candidate == cwd.join(INDEX)
        });

        assert_eq!(resolved, cwd.join(INDEX));
    }

    #[test]
    fn keeps_the_expected_build_path_when_the_index_does_not_exist_yet() {
        let manifest_root = Path::new("/build/app");
        let cwd = Path::new("/runtime/app");
        let resolved = resolve_kb_index_path_from(INDEX, manifest_root, cwd, |_| false);

        assert_eq!(resolved, PathBuf::from("/build/app").join(INDEX));
    }
}
