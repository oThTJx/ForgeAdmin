//! Case-analysis durable run tracer (Plan 5 Task 7).

use forge_kernel::core::Identity;
use forge_module_case_analysis::{CaseAnalysisTracer, RUN_KIND};
use forge_run::{NewRun, RunStatus, RunStore};
use serde_json::json;

#[tokio::test]
async fn approve_path_produces_cited_draft_and_final_report() {
    let tracer = CaseAnalysisTracer::new("tenant-a");
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"fixture-1","body":"order dispute"}),
            created_by: Identity {
                user_id: Some("analyst".into()),
                ..Identity::default()
            },
            tenant: None,
            idempotency_key: Some("case-1".into()),
        })
        .await
        .expect("start");

    assert_eq!(
        tracer.store.load(&id).unwrap().status,
        RunStatus::WaitingReview
    );
    let review = tracer.reviews.get(&id).expect("review item");
    assert_eq!(review.step, "review");
    let cites = review.proposed_artifact["citations"]
        .as_array()
        .expect("citations");
    assert!(!cites.is_empty());
    assert_eq!(cites[0]["path"], "docs/kb/faq-public.md");
    assert_eq!(cites[0]["version"], "v1");

    tracer.approve_and_finalize(&id).await.expect("finalize");
    assert_eq!(
        tracer.store.load(&id).unwrap().status,
        RunStatus::Succeeded
    );
}

#[tokio::test]
async fn reject_ends_failed() {
    let tracer = CaseAnalysisTracer::new("tenant-b");
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({"case":"bad"}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .await
        .unwrap();
    let status = tracer.reject(&id, "insufficient evidence").unwrap();
    assert_eq!(status, RunStatus::Failed);
}

#[tokio::test]
async fn finalize_blocked_without_approval() {
    let tracer = CaseAnalysisTracer::new("tenant-c");
    let id = tracer
        .start(NewRun {
            kind: RUN_KIND.into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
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
