//! Case-analysis durable run tracer (Plan 5 Task 7).
//!
//! Steps: ingest → extract → retrieve → draft → review → finalize.
//! `finalize` is blocked until review approves.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use forge_kernel::core::ModuleContext;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_contracts::run::RunStore;
use forge_run::{
    Citation, LocalRunner, MemoryRunStore, NewArtifact, NewRun, ReviewItem, ReviewQueue,
    RunArtifactStore, RunId, RunStatus, RunStep, StepError, StepOutput,
};
use serde_json::{json, Value};

pub const MODULE_ID: &str = "forge.module.case_analysis";
pub const RUN_KIND: &str = "case.analysis";

#[derive(Debug, Default, Clone, Copy)]
pub struct CaseAnalysisModule;

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("agent.run.case_analysis")
        .provides("capability.case.extract")
        .provides("capability.case.draft")
        .provides("capability.case.report")
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    catalog_descriptor,
    |_| Ok(std::sync::Arc::new(CaseAnalysisModule) as std::sync::Arc<dyn Module>)
);

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for CaseAnalysisModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        Ok(())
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
pub struct CaseAnalysisTracer {
    pub store: Arc<dyn RunStore>,
    pub artifacts: Arc<RunArtifactStore>,
    pub reviews: Arc<ReviewQueue>,
    pub approved: Arc<AtomicBool>,
    pub tenant: String,
}

impl CaseAnalysisTracer {
    /// In-memory store for unit tests / local demos.
    pub fn new(tenant: impl Into<String>) -> Self {
        Self::with_store(tenant, Arc::new(MemoryRunStore::new()))
    }

    /// Product hosts should pass [`forge_run::PgRunStore`] (or any [`RunStore`]).
    pub fn with_store(tenant: impl Into<String>, store: Arc<dyn RunStore>) -> Self {
        Self {
            store,
            artifacts: Arc::new(RunArtifactStore::new()),
            reviews: Arc::new(ReviewQueue::new()),
            approved: Arc::new(AtomicBool::new(false)),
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
        let runner = LocalRunner::new(self.store.clone(), self.steps());
        let id = runner.create(new).map_err(|e| e.to_string())?;
        let run = runner.run(&id).await.map_err(|e| e.to_string())?;
        if run.status != RunStatus::WaitingReview {
            return Err(format!("expected WaitingReview, got {:?}", run.status));
        }
        // Persist draft artifact with citations from retrieve/draft checkpoint.
        let draft = self
            .artifacts
            .put(
                &self.tenant,
                &id,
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
        self.reviews.enqueue(ReviewItem {
            run_id: id.clone(),
            step: "review".into(),
            proposed_artifact: json!({"key": draft.key, "citations": draft.citations}),
            assignee_scope: "ops".into(),
        });
        Ok(id)
    }

    pub async fn approve_and_finalize(&self, id: &RunId) -> Result<(), String> {
        self.reviews
            .approve(self.store.as_ref(), id)
            .map_err(|e| e.to_string())?;
        self.approved.store(true, Ordering::SeqCst);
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
        let _final = self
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
        Ok(())
    }

    pub fn reject(&self, id: &RunId, reason: &str) -> Result<RunStatus, String> {
        self.reviews
            .reject(self.store.as_ref(), id, reason)
            .map_err(|e| e.to_string())
    }
}

struct FinalizeStep {
    approved: Arc<AtomicBool>,
}

impl RunStep for FinalizeStep {
    fn name(&self) -> &'static str {
        "finalize"
    }

    fn execute<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<StepOutput, StepError>> + Send + 'a>> {
        Box::pin(async move {
            if !self.approved.load(Ordering::SeqCst) {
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
