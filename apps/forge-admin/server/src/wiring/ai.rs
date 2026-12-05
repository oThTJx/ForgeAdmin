//! Optional AI surface DI: assistant + durable runs (Plan 3B / 5).

#[cfg(feature = "assistant")]
use forge_compose::{CapabilityCatalog, ProfileManifest};
#[cfg(any(feature = "assistant", feature = "agent-run"))]
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
#[cfg(feature = "agent-run")]
use serde::Deserialize;
use std::sync::Arc;

const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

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
    ai_vault: forge_module_integrations::SharedAiVault,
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
        sources.push(load_docs_source(db).await?);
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

    let model = assistant_model(&manifest, ai_vault)?;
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

#[cfg(feature = "assistant")]
fn assistant_model(
    manifest: &ProfileManifest,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<Arc<dyn forge_assistant::ModelLoop>, String> {
    use forge_assistant::GatewayModelLoop;
    use forge_model::{load_ai_config, ModelGateway, OpenAiCompatProvider};

    let ai = load_ai_config(manifest).map_err(|e| format!("assistant [ai] config: {e}"))?;
    if !ai.enabled() {
        return Err("feature `assistant` requires an enabled [ai] profile section".into());
    }
    let mut gateway =
        ModelGateway::new(ai.clone()).map_err(|e| format!("assistant model gateway: {e}"))?;
    for provider_name in ai.providers.keys() {
        let env_provider = OpenAiCompatProvider::from_ai_config(&ai, provider_name)
            .map_err(|e| format!("assistant provider `{provider_name}`: {e}"))?;
        let provider = VaultPreferProvider {
            vault: ai_vault.clone(),
            fallback: env_provider,
        };
        gateway = gateway.with_provider(provider_name.clone(), Arc::new(provider));
    }
    Ok(Arc::new(GatewayModelLoop::new(Arc::new(gateway))))
}

/// Prefer Admin vault `openai_compat` credentials when enabled; else profile env key.
#[cfg(feature = "assistant")]
struct VaultPreferProvider {
    vault: forge_module_integrations::SharedAiVault,
    fallback: forge_model::OpenAiCompatProvider,
}

#[cfg(feature = "assistant")]
impl forge_model::Provider for VaultPreferProvider {
    fn complete<'a>(
        &'a self,
        req: forge_model::CompletionRequest,
    ) -> forge_model::ProviderFuture<'a> {
        Box::pin(async move {
            if let Some(snap) = self.vault.get().as_ref() {
                let live = forge_model::OpenAiCompatProvider::with_base_url(
                    &snap.base_url,
                    snap.api_key.clone(),
                )
                .map_err(|e| forge_model::ProviderError::Invalid(e.to_string()))?;
                return live.complete(req).await;
            }
            self.fallback.complete(req).await
        })
    }
}

#[cfg(feature = "assistant-kb")]
async fn load_docs_source(db: &PgDatabase) -> Result<Arc<dyn forge_assistant::ToolSource>, String> {
    use forge_assistant::{DocAudience, PgDocsToolSource};
    use serde_json::Value;

    let src = PgDocsToolSource::new(db);
    src.ensure_schema()
        .await
        .map_err(|e| format!("kb schema: {e}"))?;
    let index = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/kb/out/index.json");
    if !index.exists() {
        return Ok(Arc::new(src));
    }
    let raw = std::fs::read_to_string(&index).map_err(|e| format!("kb index: {e}"))?;
    let doc: Value = serde_json::from_str(&raw).map_err(|e| format!("kb index json: {e}"))?;
    let Some(arr) = doc.get("documents").and_then(|v| v.as_array()) else {
        return Ok(Arc::new(src));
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
        src.index(path, body, audience)
            .await
            .map_err(|e| format!("kb index {path}: {e}"))?;
    }
    Ok(Arc::new(src))
}

#[cfg(feature = "agent-run")]
pub async fn bind_agent_runs(
    b: &mut ContainerBuilder,
    db: &PgDatabase,
    object_store: Arc<dyn forge_contracts::storage::ObjectStore>,
    run_kinds: Vec<String>,
) -> Result<(), String> {
    use forge_run::{PgDedupe, PgRunStore, RunLifecycleStore, RunStore, RunTrigger};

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
        required_permission: permission,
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

#[cfg(all(test, feature = "assistant"))]
mod tests {
    use super::*;

    #[test]
    fn assistant_model_fails_closed_when_provider_key_is_missing() {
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
        let err = match assistant_model(&manifest) {
            Ok(_) => panic!("missing key must fail closed"),
            Err(err) => err,
        };
        assert!(err.contains("FORGE_ASSISTANT_TEST_MISSING_KEY"), "{err}");
    }
}
