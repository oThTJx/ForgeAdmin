//! Review checkpoint (Plan 5 Task 5).

use forge_kernel::core::Identity;
use forge_run::{
    MemoryRunStore, NewRun, ReviewItem, ReviewQueue, RunId, RunStatus, RunStore,
};
use serde_json::json;

fn seed_waiting(store: &MemoryRunStore) -> RunId {
    let id = store
        .create(NewRun {
            kind: "case".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();
    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    id
}

#[test]
fn approve_resumes_once_reject_fails() {
    let store = MemoryRunStore::new();
    let queue = ReviewQueue::new();
    let id = seed_waiting(&store);

    queue
        .request_review(
            &store,
            ReviewItem {
                run_id: id.clone(),
                step: "draft".into(),
                proposed_artifact: json!({"draft": true}),
                assignee_scope: "ops".into(),
            },
        )
        .unwrap();
    assert_eq!(store.load(&id).unwrap().status, RunStatus::WaitingReview);

    let status = queue.approve(&store, &id).unwrap();
    assert_eq!(status, RunStatus::Running);

    // Duplicate approve is a no-op.
    let again = queue.approve(&store, &id).unwrap();
    assert_eq!(again, RunStatus::Running);

    // Fresh reject path on another run.
    let id2 = seed_waiting(&store);
    queue
        .request_review(
            &store,
            ReviewItem {
                run_id: id2.clone(),
                step: "draft".into(),
                proposed_artifact: json!({}),
                assignee_scope: "ops".into(),
            },
        )
        .unwrap();
    let failed = queue.reject(&store, &id2, "bad draft").unwrap();
    assert_eq!(failed, RunStatus::Failed);
    let dup = queue.reject(&store, &id2, "again").unwrap();
    assert_eq!(dup, RunStatus::Failed);
}
