//! Production AI gateway runtime: UnifiedModelGateway + shared control plane.

#![cfg(feature = "module-ai")]

use std::sync::Arc;

use forge_data_postgres::PgDatabase;
use forge_model::{
    shared_prompt_store, AdapterRegistry, CredentialPool, InMemoryAdmissionController,
    ModelGatewayBuilder, RateLimitPolicy, SharedPromptStore, SnapshotStore, UnifiedModelGateway,
};
use forge_module_ai::{
    apply_if_control_plane_empty, AdminPlane, AdminPlaneOptions, AiBootstrapSeed,
    ControlPlaneStore, PgBudgetLedger, PgInvocationSink, PgMediaJobSink, SharedAdminPlane,
    SharedAiGateway,
};
use forge_secret::SecretStore;

/// Bridges gateway metering to the runtime usage sink installed by the host.
struct RuntimeUsageRecorder;

impl forge_model::UsageRecorder for RuntimeUsageRecorder {
    fn record_invocation(
        &self,
        tenant_product_id: &str,
        event_id: &str,
        tokens: u64,
        occurred_at_unix: u64,
    ) {
        let _ = forge_admin_runtime::usage::emit(forge_admin_runtime::usage::UsageEvent {
            id: event_id.to_string(),
            tenant_product_id: tenant_product_id.to_string(),
            metric: "ai.tokens".into(),
            amount: tokens,
            occurred_at_unix,
        });
    }
}

/// Shared handles built once and consumed by Module assemble + assistant/runs.
pub struct AiRuntime {
    pub gateway: SharedAiGateway,
    pub snapshot: SnapshotStore,
    pub plane: SharedAdminPlane,
    pub store: ControlPlaneStore,
    pub credential_pool: Arc<CredentialPool>,
    pub prompts: SharedPromptStore,
    pub invocations: Arc<dyn forge_model::InvocationSink>,
    pub bootstrap: Option<AiBootstrapSeed>,
}

/// Construct the live gateway before Module assemble.
///
/// Control-plane rows are hydrated **after** migrations via [`AiRuntime::publish_after_migrate`].
pub fn build(
    db: &PgDatabase,
    secrets: Arc<dyn SecretStore>,
    bootstrap: Option<AiBootstrapSeed>,
) -> Result<AiRuntime, String> {
    let snapshot = SnapshotStore::empty();
    let store = ControlPlaneStore::new(db.clone());
    let credential_pool = Arc::new(CredentialPool::new(Arc::clone(&secrets)));
    let prompts = shared_prompt_store();

    let mut adapters = AdapterRegistry::new();
    forge_model_providers::register_builtins(&mut adapters)
        .map_err(|e| format!("ai adapter registry: {e}"))?;

    let budget: Arc<PgBudgetLedger> = Arc::new(PgBudgetLedger::new(db.clone()));
    let invocations = Arc::new(PgInvocationSink::new(db.clone()));
    let media_jobs = Arc::new(PgMediaJobSink::new(db.clone()));
    let admission = Arc::new(
        InMemoryAdmissionController::new(RateLimitPolicy::default())
            .with_control_plane(snapshot.shared()),
    );

    let gateway: Arc<UnifiedModelGateway> = Arc::new(
        ModelGatewayBuilder::new()
            .control_plane(snapshot.shared())
            .adapters(adapters)
            .credentials(Arc::clone(&credential_pool))
            .admission(admission)
            .budget(Arc::clone(&budget) as Arc<dyn forge_model::BudgetLedger>)
            .prompts(Arc::clone(&prompts))
            .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
            .media_jobs(media_jobs as Arc<dyn forge_model::MediaJobSink>)
            .usage_recorder(Arc::new(RuntimeUsageRecorder))
            .build()
            .map_err(|e| format!("ai gateway build: {e}"))?,
    );

    let plane = AdminPlane::shared_with_options(AdminPlaneOptions {
        live: snapshot.clone(),
        secrets,
        store: Some(store.clone()),
        credential_pool: Some(Arc::clone(&credential_pool)),
        prompts: Some(Arc::clone(&prompts)),
        budget: Some(Arc::clone(&budget) as Arc<dyn forge_model::BudgetLedger>),
        http: None,
    });

    Ok(AiRuntime {
        gateway: gateway as SharedAiGateway,
        snapshot,
        plane,
        store,
        credential_pool,
        prompts,
        invocations: invocations as Arc<dyn forge_model::InvocationSink>,
        bootstrap,
    })
}

impl AiRuntime {
    /// Apply optional bootstrap seed, load durable control plane into the live snapshot + AdminPlane.
    pub async fn publish_after_migrate(&self) -> Result<(), String> {
        if let Some(seed) = &self.bootstrap {
            apply_if_control_plane_empty(&self.store, &self.snapshot, seed)
                .await
                .map_err(|e| format!("ai bootstrap seed: {e}"))?;
        }
        self.plane
            .hydrate_from_store()
            .await
            .map_err(|e| format!("ai control-plane hydrate: {e}"))?;
        // Pool already updated inside hydrate via replace_state; reload credentials explicitly
        // in case hydrate skipped empty pool edge cases.
        let credentials = self
            .store
            .load_credentials()
            .await
            .map_err(|e| format!("ai credentials load: {e}"))?;
        for cred in credentials {
            self.credential_pool
                .upsert(cred)
                .map_err(|e| format!("ai credential pool: {e}"))?;
        }
        let loaded = self
            .store
            .load_prompt_store()
            .await
            .map_err(|e| format!("ai prompt store load: {e}"))?;
        {
            let mut guard = self
                .prompts
                .write()
                .map_err(|_| "ai prompt store lock poisoned".to_string())?;
            *guard = loaded;
        }
        Ok(())
    }
}
