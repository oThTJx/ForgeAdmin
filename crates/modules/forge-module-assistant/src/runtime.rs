//! Deferred assistant runtime slot (post-preflight / post-migration).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use forge_assistant::{
    apply_skills, load_profiles_from_value, load_skills_from_value, AssistantProfile,
    AssistantRuntime, CapabilityToolSource, GatewayModelLoop, HandoffLog, ToolDefinition,
};
use forge_compose::CapabilityCatalog;
use forge_data_postgres::PgDatabase;
use forge_module_ai_api::AiGateway;

use crate::config::{knowledge_enabled, knowledge_section, resolve_kb_index_path};
use crate::http::kb::KbGateway;
use crate::store::PgConversationStore;

/// Fail-closed startup errors for assistant Module boot.
#[derive(Debug, thiserror::Error)]
pub enum AssistantStartupError {
    #[error("{0}")]
    Message(String),
}

impl From<String> for AssistantStartupError {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

/// Operator chat handles published after deferred initialize.
#[derive(Clone)]
pub struct OperatorRuntimeState {
    pub runtime: Arc<AssistantRuntime>,
    pub profile: AssistantProfile,
}

/// Customer chat handles published after deferred initialize.
#[derive(Clone)]
pub struct CustomerRuntimeState {
    pub runtime: Arc<AssistantRuntime>,
    pub profile: AssistantProfile,
    pub handoffs: Arc<HandoffLog>,
}

/// Fully initialized assistant runtime (operator + optional customer/KB).
#[derive(Clone)]
pub struct AssistantRuntimeState {
    pub operator: OperatorRuntimeState,
    pub customer: Option<CustomerRuntimeState>,
    /// Populated when `[assistant.knowledge]` is enabled.
    pub kb: Option<KbGateway>,
}

struct SlotInner {
    raw: Option<toml::Value>,
    profiles: Vec<AssistantProfile>,
    has_customer: bool,
    has_knowledge: bool,
    state: OnceLock<AssistantRuntimeState>,
}

/// Typed one-shot slot shared between Host assemble and Module routes.
#[derive(Clone)]
pub struct AssistantRuntimeSlot {
    inner: Arc<SlotInner>,
}

impl AssistantRuntimeSlot {
    /// Parse assistant config. Rejects an empty profile list.
    pub fn new(assistant: Option<toml::Value>) -> Result<Self, AssistantStartupError> {
        let profiles = load_profiles_from_value(assistant.as_ref())?;
        if profiles.is_empty() {
            return Err(AssistantStartupError::Message(
                "assistant module enabled but profile has no [assistant.operator|customer]".into(),
            ));
        }
        let has_customer = profiles.iter().any(|p| p.id == "customer");
        let has_knowledge = knowledge_enabled(assistant.as_ref());
        Ok(Self {
            inner: Arc::new(SlotInner {
                raw: assistant,
                profiles,
                has_customer,
                has_knowledge,
                state: OnceLock::new(),
            }),
        })
    }

    /// Test / fixture helper: slot already holding ready state.
    pub fn from_ready(state: AssistantRuntimeState) -> Self {
        let has_customer = state.customer.is_some();
        let has_knowledge = state.kb.is_some();
        let profiles = {
            let mut out = vec![state.operator.profile.clone()];
            if let Some(customer) = &state.customer {
                out.push(customer.profile.clone());
            }
            out
        };
        let slot = OnceLock::new();
        let _ = slot.set(state);
        Self {
            inner: Arc::new(SlotInner {
                raw: None,
                profiles,
                has_customer,
                has_knowledge,
                state: slot,
            }),
        }
    }

    pub fn get(&self) -> Option<&AssistantRuntimeState> {
        self.inner.state.get()
    }

    pub fn has_customer(&self) -> bool {
        self.inner.has_customer
    }

    pub fn has_knowledge(&self) -> bool {
        self.inner.has_knowledge
    }

    /// Build runtime after capability preflight + migrations.
    pub fn initialize<'a>(
        &'a self,
        db: &'a PgDatabase,
        gateway: Arc<dyn AiGateway>,
        catalog: &'a CapabilityCatalog,
    ) -> Pin<Box<dyn Future<Output = Result<(), AssistantStartupError>> + Send + 'a>> {
        Box::pin(async move {
            if self.inner.state.get().is_some() {
                return Err(AssistantStartupError::Message(
                    "assistant runtime already initialized".into(),
                ));
            }

            let mut profiles = self.inner.profiles.clone();
            let mut base: Vec<ToolDefinition> = Vec::new();
            for p in &profiles {
                for t in &p.tools {
                    if !base.iter().any(|b| b.name == *t) {
                        base.push(ToolDefinition::new(t, t));
                    }
                }
            }

            let skills = load_skills_from_value(self.inner.raw.as_ref(), &base)?;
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

            let mut sources: Vec<Arc<dyn forge_assistant::ToolSource>> = vec![Arc::new(
                CapabilityToolSource::new(catalog)
                    .map_err(|e| format!("assistant capability tools: {e}"))?,
            )];

            // Schema for conversation + KB FTS is owned by MigrationContribution
            // (local versions 2/3). Do not dual-create tables at initialize.
            let kb = if self.inner.has_knowledge {
                let cfg = knowledge_section(self.inner.raw.as_ref()).ok_or_else(|| {
                    "assistant knowledge flag set but [assistant.knowledge] is missing".to_string()
                })?;
                let enabled = cfg.enabled.unwrap_or(true);
                let tool = cfg
                    .tool
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "docs.search".into());
                let index_rel = cfg
                    .index
                    .filter(|p| !p.trim().is_empty())
                    .ok_or_else(|| {
                        "[assistant.knowledge].index is required when knowledge is enabled"
                            .to_string()
                    })?;
                let index = resolve_kb_index_path(&index_rel);
                let src = forge_assistant::PgDocsToolSource::new(db);
                if enabled && index.exists() {
                    src.load_index_file(&index)
                        .await
                        .map_err(|e| format!("kb index: {e}"))?;
                }
                sources.push(Arc::new(src.clone()));
                Some(KbGateway::pg(enabled, tool, index, src))
            } else {
                None
            };

            let model: Arc<dyn forge_assistant::ModelLoop> =
                Arc::new(GatewayModelLoop::operator_chat(gateway));
            let store = Arc::new(PgConversationStore::new(db));
            let runtime = Arc::new(AssistantRuntime::new(model, sources, store));

            let operator = profiles
                .iter()
                .find(|p| p.id == "operator")
                .cloned()
                .ok_or_else(|| "missing [assistant.operator]".to_string())?;

            let customer = profiles.into_iter().find(|p| p.id == "customer").map(|p| {
                CustomerRuntimeState {
                    runtime: runtime.clone(),
                    profile: p,
                    handoffs: Arc::new(HandoffLog::new()),
                }
            });

            let state = AssistantRuntimeState {
                operator: OperatorRuntimeState {
                    runtime,
                    profile: operator,
                },
                customer,
                kb,
            };

            self.inner
                .state
                .set(state)
                .map_err(|_| AssistantStartupError::Message(
                    "assistant runtime already initialized".into(),
                ))?;
            Ok(())
        })
    }
}
