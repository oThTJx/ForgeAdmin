//! AI policy HotSwap + optional assistant / durable runs (Plan 3A / 3B / 5).

use crate::ai_policy::{
    apply_overlay, shared_ai_config, AiPolicyStore, SharedAiConfig, SharedModelGateway,
};
#[cfg(feature = "assistant")]
use forge_compose::CapabilityCatalog;
use forge_compose::ProfileManifest;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use forge_kernel::HotSwap;
use forge_model::{load_ai_config, AiConfig, ModelGateway, OpenAiCompatProvider};
#[cfg(any(feature = "agent-run", feature = "assistant"))]
use serde::Deserialize;
use std::sync::Arc;

const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

/// Bind SharedAiConfig + optional ModelGateway HotSwap (profile baseline + DB overlay).
pub async fn bind_ai_policy(
    b: &mut ContainerBuilder,
    db: &PgDatabase,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<(SharedAiConfig, SharedModelGateway), String> {
    let manifest: ProfileManifest =
        toml::from_str(PROFILE_TOML).map_err(|e| format!("ai policy profile parse: {e}"))?;
    let baseline = load_ai_config(&manifest).map_err(|e| format!("ai policy [ai]: {e}"))?;
    let store = Arc::new(AiPolicyStore::new(db));
    store.ensure_schema().await?;
    let overlay = store.load_overlay().await?;
    let (live, source) = apply_overlay(&baseline, overlay).map_err(|e| e.to_string())?;
    tracing::info!(source, enabled = live.enabled(), "ai policy loaded");
    let shared_ai = shared_ai_config(live.clone());
    let gateway = build_model_gateway(&live, ai_vault.clone())?;
    let shared_gw = HotSwap::shared(Arc::new(gateway));
    let baseline_arc = Arc::new(baseline);
    let store_di = store.clone();
    let ai_di = shared_ai.clone();
    let gw_di = shared_gw.clone();
    b.singleton::<Arc<AiPolicyStore>>(move || Ok(store_di.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedAiConfig>(move || Ok(ai_di.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedModelGateway>(move || Ok(gw_di.clone()))
        .map_err(|e| e.to_string())?;
    // Boot baseline for POST /admin/ai/reset (profile.toml, not overlay).
    b.singleton::<Arc<AiConfig>>(move || Ok(baseline_arc.clone()))
        .map_err(|e| e.to_string())?;
    Ok((shared_ai, shared_gw))
}

/// Rebuild providers from live config + vault (Admin HotSwap).
pub fn build_model_gateway(
    ai: &AiConfig,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<ModelGateway, String> {
    if !ai.enabled() {
        return ModelGateway::new(ai.clone()).map_err(|e| format!("model gateway: {e}"));
    }
    let mut gateway =
        ModelGateway::new(ai.clone()).map_err(|e| format!("model gateway: {e}"))?;
    for provider_name in ai.providers.keys() {
        let env_provider = match OpenAiCompatProvider::from_ai_config(ai, provider_name) {
            Ok(p) => p,
            Err(_) => {
                let base = ai
                    .effective_base_url(provider_name)
                    .map_err(|e| format!("provider `{provider_name}`: {e}"))?;
                OpenAiCompatProvider::with_base_url(&base, "").map_err(|e| {
                    format!("provider `{provider_name}` base url: {e}")
                })?
            }
        };
        let provider = VaultPreferProvider {
            vault: ai_vault.clone(),
            fallback: env_provider,
            provider_name: provider_name.clone(),
        };
        gateway = gateway.with_provider(provider_name.clone(), Arc::new(provider));
    }
    Ok(gateway)
}

pub fn reload_model_gateway(
    shared_gw: &SharedModelGateway,
    ai: &AiConfig,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<(), String> {
    let next = build_model_gateway(ai, ai_vault)?;
    shared_gw.replace(Arc::new(next));
    Ok(())
}

#[cfg(feature = "agent-run")]
#[derive(Debug, Deserialize)]
struct ProfileAgentRunsFile {
    #[serde(default)]
    agent: Option<AgentTable>,
}

#[cfg(feature = "agent-run")]
#[derive(Debug, Deserialize)]
struct AgentTable {
    #[serde(default)]
    runs: Option<AgentRunsTable>,
}

#[cfg(feature = "agent-run")]
#[derive(Debug, Deserialize)]
struct AgentRunsTable {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    permission: Option<String>,
}

#[cfg(feature = "agent-run")]
fn agent_runs_section() -> Option<AgentRunsTable> {
    toml::from_str::<ProfileAgentRunsFile>(PROFILE_TOML)
        .ok()
        .and_then(|p| p.agent)
        .and_then(|a| a.runs)
}

#[cfg(feature = "assistant")]
pub async fn bind_assistant(
    b: &mut ContainerBuilder,
    db: &PgDatabase,
    capability_catalog: &CapabilityCatalog,
    shared_ai: SharedAiConfig,
    shared_gw: SharedModelGateway,
) -> Result<(), String> {
    use forge_assistant::{
        apply_skills, load_profiles_from_toml, load_skills, AssistantRuntime, CapabilityToolSource,
        ToolDefinition,
    };

    let manifest: ProfileManifest =
        toml::from_str(PROFILE_TOML).map_err(|e| format!("assistant profile parse: {e}"))?;
    let mut profiles =
        load_profiles_from_toml(PROFILE_TOML).map_err(|e| format!("assistant profiles: {e}"))?;
    if profiles.is_empty() {
        return Err(
            "feature `assistant` is on but profile has no [assistant.operator|customer]".into(),
        );
    }

    // Allow skill tool refs at load time (catalog tools arrive via ToolSource later).
    let skills = load_skills(&manifest, &[]).map_err(|e| format!("assistant.skills: {e}"))?;

    let mut sources: Vec<Arc<dyn forge_assistant::ToolSource>> = vec![Arc::new(
        CapabilityToolSource::new(capability_catalog)
            .map_err(|e| format!("assistant capability tools: {e}"))?,
    )];
    #[cfg(feature = "assistant-kb")]
    {
        let (docs, kb_gateway) = load_docs_source(db).await?;
        sources.push(docs);
        b.singleton::<crate::http::KbGateway>(move || Ok(kb_gateway.clone()))
            .map_err(|e| e.to_string())?;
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

    if !shared_ai.get().enabled() {
        return Err("feature `assistant` requires an enabled [ai] profile section".into());
    }
    let model: Arc<dyn forge_assistant::ModelLoop> =
        Arc::new(forge_assistant::GatewayModelLoop::new(shared_gw));
    let store = Arc::new(crate::assistant_store::PgConversationStore::new(db));
    store
        .ensure_schema()
        .await
        .map_err(|e| format!("assistant conversation schema: {e}"))?;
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
        // CustomerPrincipal is request-scoped from a signed bearer token.
    }

    Ok(())
}

/// Prefer Admin vault credentials for this provider name (`ai.{name}` / legacy openai); else profile env key.
struct VaultPreferProvider {
    vault: forge_module_integrations::SharedAiVault,
    fallback: forge_model::OpenAiCompatProvider,
    provider_name: String,
}

impl forge_model::Provider for VaultPreferProvider {
    fn complete<'a>(
        &'a self,
        req: forge_model::CompletionRequest,
    ) -> forge_model::ProviderFuture<'a> {
        Box::pin(async move {
            let snap = {
                let state = self.vault.get();
                state
                    .get(self.provider_name.as_str())
                    .cloned()
                    .or_else(|| {
                        // Legacy single-card vault was keyed as `openai`.
                        if self.provider_name == "openai" {
                            state.get("openai").cloned()
                        } else {
                            None
                        }
                    })
            };
            if let Some(snap) = snap {
                if snap.api_key.trim().is_empty() {
                    return Err(forge_model::ProviderError::Invalid(format!(
                        "AI vault for `{}` has an empty api key; set env key or fix 大模型 → 供应商",
                        self.provider_name
                    )));
                }
                let live = forge_model::OpenAiCompatProvider::with_base_url(
                    &snap.base_url,
                    snap.api_key.clone(),
                )
                .map_err(|e| forge_model::ProviderError::Invalid(e.to_string()))?;
                return live.complete(req).await;
            }
            if self.fallback.api_key().trim().is_empty() {
                return Err(forge_model::ProviderError::Invalid(format!(
                    "missing credentials for `{}`: set env key or enable vault (大模型 → 供应商)",
                    self.provider_name
                )));
            }
            self.fallback.complete(req).await
        })
    }
}

#[cfg(feature = "assistant")]
#[derive(Debug, Deserialize)]
struct ProfileKnowledgeFile {
    #[serde(default)]
    assistant: Option<AssistantKnowledgeTable>,
}

#[cfg(feature = "assistant")]
#[derive(Debug, Deserialize)]
struct AssistantKnowledgeTable {
    #[serde(default)]
    knowledge: Option<KnowledgeTable>,
}

#[cfg(feature = "assistant")]
#[derive(Debug, Clone, Deserialize)]
struct KnowledgeTable {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    index: Option<String>,
}

#[cfg(feature = "assistant")]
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

#[cfg(feature = "assistant")]
fn resolve_kb_index_path(configured: &str) -> std::path::PathBuf {
    let p = std::path::PathBuf::from(configured);
    if p.is_absolute() {
        return p;
    }
    // Prefer repo-relative from the workspace root (manifest/../../..).
    let from_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(configured);
    if from_manifest.exists() {
        return from_manifest;
    }
    // Fall back to CWD-relative (docker / packaged layouts).
    p
}

#[cfg(feature = "assistant-kb")]
async fn load_docs_source(
    db: &PgDatabase,
) -> Result<(Arc<dyn forge_assistant::ToolSource>, crate::http::KbGateway), String> {
    use forge_assistant::PgDocsToolSource;

    let cfg = knowledge_section();
    let enabled = cfg.enabled.unwrap_or(true);
    let tool = cfg
        .tool
        .unwrap_or_else(|| "docs.search".into());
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

#[cfg(feature = "agent-run")]
pub async fn bind_agent_runs(
    b: &mut ContainerBuilder,
    db: &PgDatabase,
    object_store: Arc<dyn forge_contracts::storage::ObjectStore>,
    run_kinds: Vec<String>,
) -> Result<(), String> {
    use forge_run::{PgDedupe, PgRunStore, RunLifecycleStore, RunTrigger};

    let store = PgRunStore::shared(db);
    store
        .ensure_schema()
        .await
        .map_err(|e| format!("agent_run schema: {e}"))?;
    let shared = crate::ops::SharedRunStore::new(store.clone() as Arc<dyn RunLifecycleStore>);
    let dedupe = Arc::new(PgDedupe::new(db));
    let enabled = agent_runs_enabled();
    let trigger = Arc::new(RunTrigger::new(store.clone(), dedupe, enabled));
    let permission = agent_runs_permission();
    // Only kinds contributed by enabled Modules are executable (fail closed otherwise).
    let supported_kinds = run_kinds;
    #[cfg(feature = "module-case-analysis")]
    let executor: Option<Arc<dyn crate::http::RunExecutor>> = {
        use forge_contracts::run::RunStore;
        use forge_module_case_analysis::{CaseAnalysisTracer, RUN_KIND};
        if supported_kinds.iter().any(|kind| kind == RUN_KIND) {
            Some(Arc::new(CaseAnalysisTracer::with_components(
                "host",
                store.clone() as Arc<dyn RunStore>,
                Arc::new(forge_run::RunArtifactStore::with_object_store(object_store)),
            )))
        } else {
            let _ = object_store;
            None
        }
    };
    #[cfg(not(feature = "module-case-analysis"))]
    let executor: Option<Arc<dyn crate::http::RunExecutor>> = {
        let _ = object_store;
        None
    };
    let gateway = crate::http::RunsGateway {
        trigger,
        store: store.clone() as Arc<dyn RunLifecycleStore>,
        create_permission: permission,
        review_permission: "runs.review".into(),
        supported_kinds,
        executor,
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_integrations::empty_ai_vault;

    #[test]
    fn model_gateway_boots_without_env_key_for_vault_hotswap() {
        let manifest: ProfileManifest = toml::from_str(
            r#"
name = "test"
bundles = ["base"]
[ai]
default = "test/model"
[ai.purposes]
tool_use = "test/model"
[ai.providers.test]
base_url = "http://127.0.0.1:9/v1"
api_key_env = "FORGE_ASSISTANT_TEST_MISSING_KEY"
[[ai.models]]
id = "test/model"
provider = "test"
tools = true
json_schema = true
vision = false
streaming = false
context_window = 8192
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
        )
        .expect("manifest");
        std::env::remove_var("FORGE_ASSISTANT_TEST_MISSING_KEY");
        let ai = load_ai_config(&manifest).expect("ai");
        build_model_gateway(&ai, empty_ai_vault()).expect("boot without env key");
    }
}
