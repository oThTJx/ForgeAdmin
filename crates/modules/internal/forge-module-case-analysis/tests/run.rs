//! Case-analysis durable run tracer (Plan 5 Task 7).

use forge_kernel::core::{Identity, TenantId};
use forge_module_case_analysis::{CaseAnalysisTracer, RUN_KIND};
use forge_run::{MemoryRunStore, NewRun, RunArtifactStore, RunStatus, RunStore};
use serde_json::json;
use std::sync::Arc;

#[test]
fn descriptor_does_not_claim_capabilities_without_bindings() {
    let descriptor = forge_module_case_analysis::catalog_descriptor();
    assert!(
        !descriptor
            .provides
            .iter()
            .any(|seam| seam.starts_with("capability.")),
        "{:?}",
        descriptor.provides
    );
}

#[test]
fn register_contributes_run_kind() {
    use forge_assembly::ContributedModule;
    use forge_module_case_analysis::CaseAnalysisModule;
    let contributions = CaseAnalysisModule.contribute().expect("contributions");
    assert_eq!(contributions.run_kinds.kinds, vec![RUN_KIND.to_string()]);
}

#[tokio::test]
async fn approve_path_produces_cited_draft_and_final_report() {
    let tracer = CaseAnalysisTracer::new();
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"fixture-1","body":"order dispute"}),
            created_by: Identity {
                user_id: Some("analyst".into()),
                ..Identity::default()
            },
            tenant: Some(TenantId::new("tenant-a".to_string()).expect("tenant")),
            idempotency_key: Some("case-1".into()),
        })
        .await
        .expect("start");

    assert_eq!(
        tracer.store.load(&id).unwrap().status,
        RunStatus::WaitingReview
    );
    assert_eq!(tracer.store.load(&id).unwrap().artifacts.len(), 1);
    let review = tracer.reviews.get(&id).expect("review item");
    assert_eq!(review.step, "review");
    let cites = review.proposed_artifact["citations"]
        .as_array()
        .expect("citations");
    assert!(!cites.is_empty());
    assert_eq!(cites[0]["path"], "docs/kb/faq-public.md");
    assert_eq!(cites[0]["version"], "v1");

    tracer.approve_and_finalize(&id).await.expect("finalize");
    assert_eq!(tracer.store.load(&id).unwrap().status, RunStatus::Succeeded);
    assert_eq!(tracer.store.load(&id).unwrap().artifacts.len(), 2);
}

#[tokio::test]
async fn execute_existing_pending_run_reaches_review() {
    let store = Arc::new(MemoryRunStore::new());
    let tracer = CaseAnalysisTracer::with_components(
        store.clone(),
        Arc::new(RunArtifactStore::new()),
    );
    let id = store
        .create(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"queued"}),
            created_by: Identity::default(),
            tenant: Some(TenantId::new("tenant-a".to_string()).expect("tenant")),
            idempotency_key: Some("queued-1".into()),
        })
        .unwrap();
    tracer.execute(&id).await.expect("execute");
    assert_eq!(store.load(&id).unwrap().status, RunStatus::WaitingReview);
    assert!(tracer.reviews.get(&id).is_some());
}

#[tokio::test]
async fn restarted_tracer_hydrates_pending_review_from_run_checkpoint() {
    let store = Arc::new(MemoryRunStore::new());
    let first = CaseAnalysisTracer::with_components(
        store.clone(),
        Arc::new(RunArtifactStore::new()),
    );
    let id = first
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"restart-review"}),
            created_by: Identity::default(),
            tenant: Some(TenantId::new("tenant-a".to_string()).expect("tenant")),
            idempotency_key: Some("restart-review-1".into()),
        })
        .await
        .expect("start");

    let restarted = CaseAnalysisTracer::with_components(
        store,
        Arc::new(RunArtifactStore::new()),
    );
    restarted
        .approve_and_finalize(&id)
        .await
        .expect("approve after restart");
}

#[tokio::test]
async fn reject_ends_failed() {
    let tracer = CaseAnalysisTracer::new();
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"bad"}),
            created_by: Identity::default(),
            tenant: Some(TenantId::new("tenant-a".to_string()).expect("tenant")),
            idempotency_key: None,
        })
        .await
        .unwrap();
    let status = tracer.reject(&id, "insufficient evidence").unwrap();
    assert_eq!(status, RunStatus::Failed);
}

#[tokio::test]
async fn finalize_blocked_without_approval() {
    let tracer = CaseAnalysisTracer::new();
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: Some(TenantId::new("tenant-a".to_string()).expect("tenant")),
            idempotency_key: None,
        })
        .await
        .unwrap();
    // Force Running without approve flag — finalize must refuse.
    tracer
        .store
        .transition(&id, RunStatus::WaitingReview, RunStatus::Running)
        .unwrap();
    let runner = forge_run::LocalRunner::new(tracer.store.clone(), tracer.steps());
    runner.restore_completed([
        "ingest".into(),
        "extract".into(),
        "retrieve".into(),
        "draft".into(),
    ]);
    let err = runner.run(&id).await.expect_err("must block");
    let msg = err.to_string();
    assert!(
        msg.contains("finalize") || msg.contains("blocked") || msg.contains("Fatal"),
        "{msg}"
    );
}

#[tokio::test]
async fn tenant_less_run_is_rejected() {
    let store = Arc::new(MemoryRunStore::new());
    let tracer = CaseAnalysisTracer::with_components(
        store.clone(),
        Arc::new(RunArtifactStore::new()),
    );
    let id = store
        .create(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"no-tenant"}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();
    let err = tracer.execute(&id).await.expect_err("tenant required");
    assert!(err.contains("tenant_required"), "{err}");
}
