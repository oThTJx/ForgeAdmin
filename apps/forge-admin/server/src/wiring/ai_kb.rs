//! Knowledge-base wiring for the assistant feature.

use forge_assistant::PgDocsToolSource;
use forge_data_postgres::PgDatabase;
use serde::Deserialize;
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

fn resolve_kb_index_path(configured: &str) -> std::path::PathBuf {
    let p = std::path::PathBuf::from(configured);
    if p.is_absolute() {
        return p;
    }
    let from_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(configured);
    if from_manifest.exists() {
        return from_manifest;
    }
    p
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
