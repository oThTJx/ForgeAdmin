//! AI policy HotSwap + optional assistant / durable runs (Plan 3A / 3B / 5).
//!
//! Assistant consumers use [`forge_module_ai_api::AiGateway`] + RouteKey (Task 18).
//! Legacy Purpose ModelGateway remains only for the old Admin policy HTTP until Task 19.

use crate::ai_policy::{
    apply_overlay, shared_ai_config, AiPolicyStore, SharedAiConfig, SharedModelGateway,
};
use crate::wiring::ai_gateway::build_model_gateway;
#[cfg(feature = "assistant")]
use forge_compose::CapabilityCatalog;
use forge_compose::ProfileManifest;
use forge_data_postgres::PgDatabase;
use forge_kernel::HotSwap;
use forge_model::{load_ai_config, AiConfig};
use std::sync::Arc;

pub use crate::wiring::ai_gateway::reload_model_gateway;

#[cfg(feature = "agent-run")]
pub use crate::wiring::ai_runs::{build_agent_runs, AgentRunHandles};

const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

/// Handles for AI policy HTTP (profile baseline + DB overlay).
#[derive(Clone)]
pub struct AiPolicyHandles {
    pub ai: SharedAiConfig,
    pub gw: SharedModelGateway,
    pub policy_store: Arc<AiPolicyStore>,
    pub baseline: Arc<AiConfig>,
}

/// Build SharedAiConfig + ModelGateway HotSwap.
pub async fn build_ai_policy(
    db: &PgDatabase,
    ai_vault: forge_module_integrations::SharedAiVault,
) -> Result<AiPolicyHandles, String> {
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
    Ok(AiPolicyHandles {
        ai: shared_ai,
        gw: shared_gw,
        policy_store: store,
        baseline: Arc::new(baseline),
    })
}

#[cfg(feature = "assistant")]
#[derive(Clone)]
pub struct AssistantHandles {
    pub operator: crate::http::AssistantGateway,
    pub customer: Option<crate::http::CustomerAssistantGateway>,
    #[cfg(feature = "assistant-kb")]
    pub kb: Option<crate::http::KbGateway>,
}

#[cfg(feature = "assistant")]
pub async fn build_assistant(
    db: &PgDatabase,
    capability_catalog: &CapabilityCatalog,
    gateway: Arc<dyn forge_module_ai_api::AiGateway>,
) -> Result<AssistantHandles, String> {
    use forge_assistant::{
        apply_skills, load_profiles_from_toml, load_skills, AssistantRuntime, CapabilityToolSource,
        GatewayModelLoop, ToolDefinition,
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

    let skills = load_skills(&manifest, &[]).map_err(|e| format!("assistant.skills: {e}"))?;

    let mut sources: Vec<Arc<dyn forge_assistant::ToolSource>> = vec![Arc::new(
        CapabilityToolSource::new(capability_catalog)
            .map_err(|e| format!("assistant capability tools: {e}"))?,
    )];
    #[cfg(feature = "assistant-kb")]
    let kb = {
        let (docs, kb_gateway) = crate::wiring::ai_kb::load_docs_source(db).await?;
        sources.push(docs);
        Some(kb_gateway)
    };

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

    let model: Arc<dyn forge_assistant::ModelLoop> =
        Arc::new(GatewayModelLoop::operator_chat(gateway));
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
    let operator = crate::http::AssistantGateway {
        runtime: runtime.clone(),
        profile: operator,
    };

    let customer = profiles
        .into_iter()
        .find(|p| p.id == "customer")
        .map(|customer| {
            let handoffs = Arc::new(forge_assistant::HandoffLog::new());
            crate::http::CustomerAssistantGateway {
                runtime,
                profile: customer,
                handoffs,
            }
        });

    Ok(AssistantHandles {
        operator,
        customer,
        #[cfg(feature = "assistant-kb")]
        kb,
    })
}
