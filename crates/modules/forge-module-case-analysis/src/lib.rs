//! Case-analysis durable run tracer (Plan 5 Task 7 / Task 29D).
//!
//! **Proof / optional tracer** — not a product Admin CRUD module. Default-off;
//! enable via host feature `module-case-analysis` + Bundle/Profile. UI entry is a
//! Proof-labeled menu that reuses the durable Runs page (`ops.runs`).
//!
//! Steps: ingest → extract → retrieve → draft → review → finalize.
//! `finalize` is blocked until review approves.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;

use forge_admin_runtime::{i18n_map, MenuContribution, MenuSeed};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::run::RunStore;
use forge_kernel::core::ModuleContext;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_run::{
    Citation, LocalRunner, MemoryRunStore, NewArtifact, NewRun, ReviewItem, ReviewQueue,
    RunArtifactStore, RunId, RunKindContribution, RunStatus, RunStep, StepError, StepOutput,
};
use serde_json::{json, Value};

pub const MODULE_ID: &str = "forge.module.case_analysis";
pub const RUN_KIND: &str = "case.analysis";
/// Proof menu id (not a separate registry page — reuses `ops.runs`).
pub const MENU_ID: &str = "ops.case_analysis";
/// Shared with host `agent-run` Runs page so enablement never leaves a dead menu.
pub const COMPONENT_KEY: &str = "ops.runs";

#[derive(Debug, Default, Clone, Copy)]
pub struct CaseAnalysisModule;

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("agent.run.case_analysis")
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: MENU_ID.into(),
        parent_id: None,
        title: "案例分析（Proof）".into(),
        title_i18n: i18n_map("案例分析（Proof）", "Case analysis (Proof)"),
        path: Some("/ops/runs".into()),
        component_key: Some(COMPONENT_KEY.into()),
        permission: Some("runs.create".into()),
        menu_type: "menu".into(),
        sort: 38,
        owner_id: MODULE_ID.into(),
        icon: Some("ri:file-search-line".into()),
        ..MenuSeed::default()
    }]
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(CaseAnalysisModule))
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
///
/// Empty by design: this Module reuses the host-owned durable-run catalogue
/// (`runs.create` / `runs.review`, feature `agent-run`) and publishes no codes
/// of its own.
pub fn contributed_permission_codes() -> Vec<String> {
    Vec::new()
}

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for CaseAnalysisModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for CaseAnalysisModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            run_kinds: RunKindContribution::single(RUN_KIND),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            ..ModuleContributions::default()
        })
    }
}

struct NamedStep {
    name: &'static str,
    next: Option<&'static str>,
    body: fn(Value) -> Value,
}

impl RunStep for NamedStep {
    fn name(&self) -> &'static str {
        self.name
    }

    fn execute<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<StepOutput, StepError>> + Send + 'a>> {
        Box::pin(async move {
            Ok(StepOutput {
                output: (self.body)(input),
                next: self.next.map(|s| s.to_string()),
                artifacts: vec![],
            })
        })
    }
}

/// Orchestrates a case-analysis run with review gating finalize.
#[derive(Clone)]
pub struct CaseAnalysisTracer {
    pub store: Arc<dyn RunStore>,
    pub artifacts: Arc<RunArtifactStore>,
    pub reviews: Arc<ReviewQueue>,
    approved: Arc<Mutex<HashSet<String>>>,
    pub tenant: String,
}

impl CaseAnalysisTracer {
    /// In-memory store for unit tests / local demos.
    pub fn new(tenant: impl Into<String>) -> Self {
        Self::with_store(tenant, Arc::new(MemoryRunStore::new()))
    }

    /// Product hosts should pass [`forge_run::PgRunStore`] (or any [`RunStore`]).
    pub fn with_store(tenant: impl Into<String>, store: Arc<dyn RunStore>) -> Self {
        Self::with_components(tenant, store, Arc::new(RunArtifactStore::new()))
    }

    pub fn with_components(
        tenant: impl Into<String>,
        store: Arc<dyn RunStore>,
        artifacts: Arc<RunArtifactStore>,
    ) -> Self {
        Self {
            store,
            artifacts,
            reviews: Arc::new(ReviewQueue::new()),
            approved: Arc::new(Mutex::new(HashSet::new())),
            tenant: tenant.into(),
        }
    }

    pub fn steps(&self) -> Vec<Arc<dyn RunStep>> {
        let approved = self.approved.clone();
        vec![
            Arc::new(NamedStep {
                name: "ingest",
                next: None,
                body: |input| json!({"ingested": input}),
            }),
            Arc::new(NamedStep {
                name: "extract",
                next: None,
                body: |input| json!({"extracted": input, "capability": "case.extract"}),
            }),
            Arc::new(NamedStep {
                name: "retrieve",
                next: None,
                body: |input| {
                    json!({
                        "retrieved": input,
                        "citations": [{"path":"docs/kb/faq-public.md","version":"v1"}]
                    })
                },
            }),
            Arc::new(NamedStep {
                name: "draft",
                next: Some("review"),
                body: |input| json!({"draft": input, "capability": "case.draft"}),
            }),
            Arc::new(FinalizeStep { approved }),
        ]
    }

    pub async fn start(&self, new: NewRun) -> Result<RunId, String> {
        let id = self.store.create(new).map_err(|e| e.to_string())?;
        self.execute(&id).await?;
        Ok(id)
    }

    pub async fn execute(&self, id: &RunId) -> Result<(), String> {
        let runner = LocalRunner::new(self.store.clone(), self.steps());
        let run = runner.run(id).await.map_err(|e| e.to_string())?;
        if run.status != RunStatus::WaitingReview {
            return Err(format!("expected WaitingReview, got {:?}", run.status));
        }
        // Persist draft artifact with citations from retrieve/draft checkpoint.
        let draft = self
            .artifacts
            .put(
                &self.tenant,
                id,
                NewArtifact {
                    name: "draft".into(),
                    kind: "case.draft".into(),
                    bytes: b"draft-body".to_vec(),
                    citations: vec![Citation {
                        path: "docs/kb/faq-public.md".into(),
                        version: "v1".into(),
                    }],
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        self.store
            .add_artifact(id, draft.reference.clone())
            .map_err(|e| e.to_string())?;
        let review = ReviewItem {
            run_id: id.clone(),
            step: "review".into(),
            proposed_artifact: json!({"key": draft.key, "citations": draft.citations}),
            assignee_scope: "ops".into(),
        };
        self.store
            .checkpoint(
                id,
                run.current_step,
                json!({
                    "step": "review",
                    "review": {
                        "key": draft.key,
                        "citations": draft.citations,
                        "assignee_scope": "ops"
                    }
                }),
            )
            .map_err(|e| e.to_string())?;
        self.reviews.enqueue(review);
        Ok(())
    }

    pub async fn approve_and_finalize(&self, id: &RunId) -> Result<(), String> {
        self.hydrate_review(id)?;
        self.reviews
            .approve(self.store.as_ref(), id)
            .map_err(|e| e.to_string())?;
        self.approved.lock().expect("poison").insert(id.0.clone());
        // Resume remaining steps (finalize only; earlier steps restored).
        let runner = LocalRunner::new(self.store.clone(), self.steps());
        runner.restore_completed([
            "ingest".into(),
            "extract".into(),
            "retrieve".into(),
            "draft".into(),
        ]);
        let run = runner.run(id).await.map_err(|e| e.to_string())?;
        if run.status != RunStatus::Succeeded {
            return Err(format!("expected Succeeded, got {:?}", run.status));
        }
        let final_artifact = self
            .artifacts
            .put(
                &self.tenant,
                id,
                NewArtifact {
                    name: "report".into(),
                    kind: "case.report".into(),
                    bytes: b"final-report".to_vec(),
                    citations: vec![Citation {
                        path: "docs/kb/faq-public.md".into(),
                        version: "v1".into(),
                    }],
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        self.store
            .add_artifact(id, final_artifact.reference)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn reject(&self, id: &RunId, reason: &str) -> Result<RunStatus, String> {
        self.hydrate_review(id)?;
        self.approved.lock().expect("poison").remove(&id.0);
        self.reviews
            .reject(self.store.as_ref(), id, reason)
            .map_err(|e| e.to_string())
    }

    fn hydrate_review(&self, id: &RunId) -> Result<(), String> {
        if self.reviews.get(id).is_some() {
            return Ok(());
        }
        let run = self.store.load(id).map_err(|e| e.to_string())?;
        let review = run
            .last_checkpoint
            .as_ref()
            .and_then(|checkpoint| checkpoint.get("review"))
            .ok_or_else(|| "review checkpoint not found".to_string())?;
        let key = review
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "review artifact key missing".to_string())?;
        let citations: Vec<Citation> = serde_json::from_value(
            review
                .get("citations")
                .cloned()
                .unwrap_or_else(|| json!([])),
        )
        .map_err(|e| format!("review citations: {e}"))?;
        let assignee_scope = review
            .get("assignee_scope")
            .and_then(Value::as_str)
            .unwrap_or("ops")
            .to_string();
        self.reviews.enqueue(ReviewItem {
            run_id: id.clone(),
            step: "review".into(),
            proposed_artifact: json!({"key": key, "citations": citations}),
            assignee_scope,
        });
        Ok(())
    }
}

struct FinalizeStep {
    approved: Arc<Mutex<HashSet<String>>>,
}

impl RunStep for FinalizeStep {
    fn name(&self) -> &'static str {
        "finalize"
    }

    fn execute<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<StepOutput, StepError>> + Send + 'a>> {
        Box::pin(async move {
            if !self
                .approved
                .lock()
                .expect("poison")
                .contains(&ctx.trace_id)
            {
                return Err(StepError::Fatal(
                    "finalize blocked until review approves".into(),
                ));
            }
            Ok(StepOutput {
                output: json!({"finalized": input, "capability": "case.report"}),
                next: None,
                artifacts: vec![],
            })
        })
    }
}
