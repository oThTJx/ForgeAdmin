//! Deferred assistant runtime slot (post-preflight / post-migration).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use forge_admin_runtime::AuditSink;
use forge_assistant::{
    apply_skills, load_profiles_from_value, load_skills_from_value, AssistantAuthority,
    AssistantProfile, AssistantToolCatalog, AssistantTurnService, Audience, CapabilityToolSource,
    GatewayAgentModel, HandoffLog, ModelAttemptStore, PgAssistantAgentStore, TenantScope,
    ToolSource,
};
use forge_compose::CapabilityCatalog;
use forge_data_postgres::PgDatabase;
use forge_module_ai_api::AiGateway;

use crate::audit_adapter::AdminAssistantAuditAdapter;
use crate::cost_lookup::InvocationCostLookup;
use crate::metrics_telemetry::MetricsTelemetry;

use crate::config::{knowledge_enabled, knowledge_section, resolve_kb_index_path};
use crate::http::kb::KbGateway;
use crate::http::CustomerSessionSigner;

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

/// Operator turn handles published after deferred initialize.
#[derive(Clone)]
pub struct OperatorRuntimeState {
    pub turns: Arc<AssistantTurnService>,
    pub profile: AssistantProfile,
    /// Optional model invocation ledger for run-summary cost projection.
    pub invocations: Option<Arc<dyn forge_model::InvocationSink>>,
}

/// Customer turn handles published after deferred initialize.
#[derive(Clone)]
pub struct CustomerRuntimeState {
    pub turns: Arc<AssistantTurnService>,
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
    customer_signer: Option<Arc<CustomerSessionSigner>>,
    /// Host `FORGE_TENANT_MODE=multi` closed at assemble time.
    tenant_scoped: bool,
    state: OnceLock<AssistantRuntimeState>,
}

/// Typed one-shot slot shared between Host assemble and Module routes.
#[derive(Clone)]
pub struct AssistantRuntimeSlot {
    inner: Arc<SlotInner>,
}

impl AssistantRuntimeSlot {
    /// Parse assistant config. Rejects an empty profile list.
    pub fn new(
        assistant: Option<toml::Value>,
        customer_signer: Option<Arc<CustomerSessionSigner>>,
        tenant_scoped: bool,
    ) -> Result<Self, AssistantStartupError> {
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
                customer_signer,
                tenant_scoped,
                state: OnceLock::new(),
            }),
        })
    }

    /// Test / fixture helper: slot already holding ready state.
    pub fn from_ready(
        state: AssistantRuntimeState,
        customer_signer: Option<Arc<CustomerSessionSigner>>,
        tenant_scoped: bool,
    ) -> Self {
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
                customer_signer,
                tenant_scoped,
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

    pub fn customer_signer(&self) -> Option<Arc<CustomerSessionSigner>> {
        self.inner.customer_signer.clone()
    }

    /// Host `FORGE_TENANT_MODE=multi` closed at assemble time.
    pub fn tenant_scoped(&self) -> bool {
        self.inner.tenant_scoped
    }

    /// One recovery pass over expired leases / stale in-flight effects, then
    /// resume each orphaned non-terminal run under a single owner format.
    pub async fn recover_tick(&self, now_unix: u64) -> Result<crate::RecoveryReport, String> {
        let state = self
            .get()
            .ok_or_else(|| "assistant runtime not initialized".to_string())?;
        let report =
            crate::recover_assistant_tick(state.operator.turns.store.as_ref(), now_unix, 5 * 60)
                .await
                .map_err(|e| e.to_string())?;
        let pid = std::process::id();
        for run_id in &report.resumable {
            let owner = format!("recovery:{pid}:{run_id}");
            match self.wake_run(run_id, &owner).await {
                Ok(()) => state.operator.turns.record_recovery("resumed"),
                Err(err) => {
                    state.operator.turns.record_recovery("failed");
                    tracing::warn!(run_id = %run_id, error = %err, "recovery resume skipped");
                }
            }
        }
        Ok(report)
    }

    /// Lease + `resume_run` after `NOTIFY assistant_run_wake` (or recovery).
    /// Owner format for recovery must be `recovery:<pid>:<run_id>` only.
    pub async fn wake_run(&self, run_id: &str, owner_id: &str) -> Result<(), String> {
        let state = self
            .get()
            .ok_or_else(|| "assistant runtime not initialized".to_string())?;
        state
            .operator
            .turns
            .resume_run(run_id, owner_id)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Build runtime after capability preflight + migrations.
    pub fn initialize<'a>(
        &'a self,
        db: &'a PgDatabase,
        gateway: Arc<dyn AiGateway>,
        catalog: &'a CapabilityCatalog,
        audit: Arc<dyn AuditSink>,
        invocations: Option<Arc<dyn forge_model::InvocationSink>>,
    ) -> Pin<Box<dyn Future<Output = Result<(), AssistantStartupError>> + Send + 'a>> {
        Box::pin(async move {
            if self.inner.state.get().is_some() {
                return Err(AssistantStartupError::Message(
                    "assistant runtime already initialized".into(),
                ));
            }

            let mut profiles = self.inner.profiles.clone();
            let mut base: Vec<String> = Vec::new();
            for p in &profiles {
                for t in &p.tools {
                    if !base.iter().any(|b| b == t) {
                        base.push(t.clone());
                    }
                }
            }

            let skills = load_skills_from_value(self.inner.raw.as_ref(), &base)?;
            for s in &skills {
                for t in &s.tools {
                    if !base.iter().any(|b| b == t) {
                        base.push(t.clone());
                    }
                }
            }

            for p in &mut profiles {
                let (instructions, tools) = apply_skills(p, &skills, &base);
                p.instructions = instructions;
                p.tools = tools;
            }

            let mut docs_tool: Option<forge_assistant::PgDocsToolSource> = None;
            let kb = if self.inner.has_knowledge {
                let cfg = knowledge_section(self.inner.raw.as_ref()).ok_or_else(|| {
                    "assistant knowledge flag set but [assistant.knowledge] is missing".to_string()
                })?;
                let enabled = cfg.enabled.unwrap_or(true);
                let tool = cfg
                    .tool
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "docs.search".into());
                let index_rel = cfg.index.filter(|p| !p.trim().is_empty()).ok_or_else(|| {
                    "[assistant.knowledge].index is required when knowledge is enabled".to_string()
                })?;
                let index = resolve_kb_index_path(&index_rel);
                let src = forge_assistant::PgDocsToolSource::new(db);
                if enabled && index.exists() {
                    src.load_index_file(&index)
                        .await
                        .map_err(|e| format!("kb index: {e}"))?;
                }
                docs_tool = Some(src.clone());
                Some(KbGateway::pg(enabled, tool, index, src))
            } else {
                None
            };

            let operator = profiles
                .iter()
                .find(|p| p.id == "operator")
                .cloned()
                .ok_or_else(|| "missing [assistant.operator]".to_string())?;

            let mut proj_profile = operator.clone();
            proj_profile.tools = base.clone();
            for p in &profiles {
                for s in &p.sources {
                    if !proj_profile.sources.iter().any(|x| x == s) {
                        proj_profile.sources.push(s.clone());
                    }
                }
            }

            let mut sources: Vec<Arc<dyn ToolSource>> = Vec::new();
            sources.push(Arc::new(
                CapabilityToolSource::new(catalog).map_err(|e| e.to_string())?,
            ));
            if let Some(docs) = docs_tool {
                sources.push(Arc::new(docs));
            }

            let bootstrap = AssistantAuthority {
                actor_user_id: "system".into(),
                tenant: TenantScope::default_tenant(),
                permission_version: 0,
                permissions: vec!["*".into()],
                allowed_tools: base.clone(),
                profile_id: "bootstrap".into(),
                audience: Audience::Operator,
            };
            let tool_catalog = AssistantToolCatalog::project(&proj_profile, &bootstrap, sources)
                .map_err(|e| e.to_string())?;
            let tools = tool_catalog.into_driving_registry();

            let agent_model = Arc::new(GatewayAgentModel::new(
                Arc::clone(&gateway),
                forge_module_ai_api::RouteKey::parse(
                    forge_assistant::ROUTE_ASSISTANT_OPERATOR_CHAT,
                )
                .map_err(|e| e.to_string())?,
            ));
            let store = Arc::new(PgAssistantAgentStore::new(db));
            let attempts: Arc<dyn ModelAttemptStore> = store.clone();
            let mut turns = AssistantTurnService::new(
                agent_model,
                tools,
                store,
                Arc::new(AdminAssistantAuditAdapter::new(audit)),
                attempts,
            );
            if let Some(telem) = MetricsTelemetry::from_installed() {
                turns = turns.with_telemetry(Arc::new(telem));
            }
            if let Some(sink) = invocations.as_ref() {
                turns =
                    turns.with_cost_lookup(Arc::new(InvocationCostLookup::new(Arc::clone(sink))));
            }
            let turns = Arc::new(turns);

            let customer =
                profiles
                    .into_iter()
                    .find(|p| p.id == "customer")
                    .map(|p| CustomerRuntimeState {
                        turns: Arc::clone(&turns),
                        profile: p,
                        handoffs: Arc::new(HandoffLog::new()),
                    });

            let state = AssistantRuntimeState {
                operator: OperatorRuntimeState {
                    turns,
                    profile: operator,
                    invocations,
                },
                customer,
                kb,
            };

            self.inner.state.set(state).map_err(|_| {
                AssistantStartupError::Message("assistant runtime already initialized".into())
            })?;
            Ok(())
        })
    }
}
