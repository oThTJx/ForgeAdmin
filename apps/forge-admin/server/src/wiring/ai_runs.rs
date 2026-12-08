//! Durable agent-run wiring (feature `agent-run`).

use forge_data_postgres::PgDatabase;
use serde::Deserialize;
use std::sync::Arc;

const PROFILE_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));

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

fn agent_runs_enabled() -> bool {
    agent_runs_section()
        .map(|r| r.enabled.unwrap_or(true))
        .unwrap_or(false)
}

fn agent_runs_permission() -> String {
    agent_runs_section()
        .and_then(|r| r.permission)
        .unwrap_or_else(|| "runs.create".into())
}

#[derive(Clone)]
pub struct AgentRunHandles {
    pub gateway: crate::http::RunsGateway,
    pub shared_store: crate::ops::SharedRunStore,
}

pub async fn build_agent_runs(
    db: &PgDatabase,
    object_store: Arc<dyn forge_contracts::storage::ObjectStore>,
    run_kinds: Vec<String>,
) -> Result<AgentRunHandles, String> {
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
    Ok(AgentRunHandles {
        gateway,
        shared_store: shared,
    })
}
