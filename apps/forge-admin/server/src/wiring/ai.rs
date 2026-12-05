//! Optional AI surface DI: assistant + durable runs (Plan 3B / 5).

use forge_compose::ProfileManifest;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use std::sync::Arc;

const PROFILE_TOML: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

#[cfg(feature = "assistant")]
pub fn bind_assistant(b: &mut ContainerBuilder) -> Result<(), String> {
    use forge_assistant::{
        apply_skills, load_profiles_from_toml, load_skills, AssistantRuntime,
        MemoryConversationStore, ReplyModel, ToolDefinition,
    };
    use forge_kernel::core::{AttrMap, Identity};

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
        // Placeholder principal until a customer-session middleware replaces it.
        // Inject succeeds; tool handlers still self-scope on user_id.
        let principal = crate::http::CustomerPrincipal {
            user_id: "anonymous".into(),
            identity: Identity {
                user_id: Some("anonymous".into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 0,
            },
        };
        b.singleton::<crate::http::CustomerPrincipal>(move || Ok(principal.clone()))
            .map_err(|e| e.to_string())?;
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
    use forge_run::{MemoryDedupe, PgRunStore, RunTrigger};

    let store = PgRunStore::shared(db);
    store
        .ensure_schema()
        .await
        .map_err(|e| format!("agent_run schema: {e}"))?;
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
    Ok(())
}

#[cfg(feature = "agent-run")]
fn agent_runs_enabled() -> bool {
    let Ok(manifest) = toml::from_str::<ProfileManifest>(PROFILE_TOML) else {
        return false;
    };
    // `[agent.runs]` lives under top-level agent table if present; profile uses [agent.runs].
    // ProfileManifest may expose raw tables — fall back to string contains for fail-open enable.
    let _ = manifest;
    PROFILE_TOML.contains("[agent.runs]")
        && !PROFILE_TOML.contains("[agent.runs]\nenabled = false")
}

#[cfg(feature = "agent-run")]
fn agent_runs_permission() -> String {
    // Default matches apps/forge-admin/profile.toml
    "runs.create".into()
}
