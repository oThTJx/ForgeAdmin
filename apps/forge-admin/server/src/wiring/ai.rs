//! Optional AI surface DI: assistant + durable runs (Plan 3B / 5).

use forge_compose::ProfileManifest;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use serde::Deserialize;
use std::sync::Arc;

const PROFILE_TOML: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

#[derive(Debug, Deserialize)]
struct ProfileAgentRunsFile {
    #[serde(default)]
    agent: Option<AgentTable>,
}

#[derive(Debug, Deserialize)]
struct AgentTable {
    #[serde(default)]
    runs: Option<AgentRunsTable>,
}

#[derive(Debug, Deserialize)]
struct AgentRunsTable {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    permission: Option<String>,
}

fn agent_runs_section() -> Option<AgentRunsTable> {
    toml::from_str::<ProfileAgentRunsFile>(PROFILE_TOML)
        .ok()
        .and_then(|p| p.agent)
        .and_then(|a| a.runs)
}

#[cfg(feature = "assistant")]
pub fn bind_assistant(b: &mut ContainerBuilder) -> Result<(), String> {
    use forge_assistant::{
        apply_skills, load_profiles_from_toml, load_skills, AssistantRuntime,
        MemoryConversationStore, ReplyModel, ToolDefinition,
    };

    let manifest: ProfileManifest =
        toml::from_str(PROFILE_TOML).map_err(|e| format!("assistant profile parse: {e}"))?;
    let mut profiles = load_profiles_from_toml(PROFILE_TOML)
        .map_err(|e| format!("assistant profiles: {e}"))?;
    if profiles.is_empty() {
        return Err(
            "feature `assistant` is on but profile has no [assistant.operator|customer]".into(),
        );
    }

    // Allow skill tool refs at load time (catalog tools arrive via ToolSource later).
    let skills = load_skills(&manifest, &[]).map_err(|e| format!("assistant.skills: {e}"))?;

    let mut sources: Vec<Arc<dyn forge_assistant::ToolSource>> = Vec::new();
    #[cfg(feature = "assistant-kb")]
    {
        sources.push(Arc::new(load_docs_source()?));
    }

    // Base tool defs from profile allowlists + skills so apply_skills can filter.
    let mut base: Vec<ToolDefinition> = Vec::new();
    for p in &profiles {
        for t in &p.tools {
            if !base.iter().any(|b| b.name == *t) {
                base.push(ToolDefinition::new(t, t));
            }
        }
    }
    for s in &skills {
        for t in &s.tools {
            if !base.iter().any(|b| b.name == *t) {
                base.push(ToolDefinition::new(t, t));
            }
        }
    }

    for p in &mut profiles {
        let (instructions, tools) = apply_skills(p, &skills, &base);
        p.instructions = instructions;
        p.tools = tools.into_iter().map(|t| t.name).collect();
    }

    let model = Arc::new(ReplyModel::online());
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = Arc::new(AssistantRuntime::new(model, sources, store));

    let operator = profiles
        .iter()
        .find(|p| p.id == "operator")
        .cloned()
        .ok_or_else(|| "missing [assistant.operator]".to_string())?;
    let gateway = crate::http::AssistantGateway {
        runtime: runtime.clone(),
        profile: operator,
    };
    b.singleton::<crate::http::AssistantGateway>(move || Ok(gateway.clone()))
        .map_err(|e| e.to_string())?;

    if let Some(customer) = profiles.into_iter().find(|p| p.id == "customer") {
        let handoffs = Arc::new(forge_assistant::HandoffLog::new());
        let cg = crate::http::CustomerAssistantGateway {
            runtime,
            profile: customer,
            handoffs,
        };
        b.singleton::<crate::http::CustomerAssistantGateway>(move || Ok(cg.clone()))
            .map_err(|e| e.to_string())?;
        // CustomerPrincipal is request-scoped via `x-forge-customer-id` (no DI singleton).
    }

    Ok(())
}

#[cfg(feature = "assistant-kb")]
fn load_docs_source() -> Result<forge_assistant::DocsToolSource, String> {
    use forge_assistant::{content_version, DocAudience, DocsToolSource, MemoryKb};
    use serde_json::Value;

    let src = DocsToolSource::new(MemoryKb::new());
    let index = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/kb/out/index.json");
    if !index.exists() {
        // Fail soft: empty corpus; indexer is optional at boot.
        return Ok(src);
    }
    let raw = std::fs::read_to_string(&index).map_err(|e| format!("kb index: {e}"))?;
    let doc: Value = serde_json::from_str(&raw).map_err(|e| format!("kb index json: {e}"))?;
    let Some(arr) = doc.get("documents").and_then(|v| v.as_array()) else {
        return Ok(src);
    };
    for entry in arr {
        let path = entry
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let body = entry
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let audience = entry
            .get("audience")
            .and_then(|v| v.as_str())
            .and_then(DocAudience::parse)
            .unwrap_or(DocAudience::Public);
        if path.is_empty() || body.is_empty() {
            continue;
        }
        let _ = content_version(body);
        src.index(path, body, audience);
    }
    Ok(src)
}

#[cfg(feature = "agent-run")]
pub async fn bind_agent_runs(b: &mut ContainerBuilder, db: &PgDatabase) -> Result<(), String> {
    use forge_run::{MemoryDedupe, PgRunStore, RunLifecycleStore, RunTrigger};

    let store = PgRunStore::shared(db);
    store
        .ensure_schema()
        .await
        .map_err(|e| format!("agent_run schema: {e}"))?;
    let shared = crate::ops::SharedRunStore::new(store.clone() as Arc<dyn RunLifecycleStore>);
    let dedupe = Arc::new(MemoryDedupe::new());
    let enabled = agent_runs_enabled();
    let trigger = Arc::new(RunTrigger::new(store, dedupe, enabled));
    let permission = agent_runs_permission();
    let gateway = crate::http::RunsGateway {
        trigger,
        required_permission: permission,
    };
    b.singleton::<crate::http::RunsGateway>(move || Ok(gateway.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<crate::ops::SharedRunStore>(move || Ok(shared.clone()))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(feature = "agent-run")]
fn agent_runs_enabled() -> bool {
    agent_runs_section()
        .map(|r| r.enabled.unwrap_or(true))
        .unwrap_or(false)
}

#[cfg(feature = "agent-run")]
fn agent_runs_permission() -> String {
    agent_runs_section()
        .and_then(|r| r.permission)
        .unwrap_or_else(|| "runs.create".into())
}
