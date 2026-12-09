//! Optional assistant / durable runs wiring.
//!
//! Chat consumers use [`forge_module_ai_api::AiGateway`] + RouteKey.

#[cfg(feature = "assistant")]
use forge_compose::{CapabilityCatalog, ProfileManifest};
#[cfg(feature = "assistant")]
use forge_data_postgres::PgDatabase;
#[cfg(feature = "assistant")]
use std::sync::Arc;

#[cfg(feature = "agent-run")]
pub use crate::wiring::ai_runs::{build_agent_runs, AgentRunHandles};

#[cfg(feature = "assistant")]
const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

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
