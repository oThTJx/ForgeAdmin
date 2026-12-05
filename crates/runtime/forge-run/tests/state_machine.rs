//! Run state machine (Plan 5 Task 1).

use forge_kernel::core::Identity;
use forge_run::{MemoryRunStore, NewRun, RunError, RunStatus, RunStore};
use serde_json::json;

fn new_pending(store: &MemoryRunStore) -> forge_run::RunId {
    store
        .create(NewRun {
            kind: "case.review".into(),
            input: json!({"case":"A"}),
            created_by: Identity {
                user_id: Some("u1".into()),
                ..Identity::default()
            },
            tenant: None,
            idempotency_key: None,
        })
        .expect("create")
}

#[test]
fn happy_path_pending_running_review_running_succeeded() {
    let store = MemoryRunStore::new();
    let id = new_pending(&store);

    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    store
        .transition(&id, RunStatus::Running, RunStatus::WaitingReview)
        .unwrap();
    store
        .transition(&id, RunStatus::WaitingReview, RunStatus::Running)
        .unwrap();
    store
        .transition(&id, RunStatus::Running, RunStatus::Succeeded)
        .unwrap();

    let run = store.load(&id).unwrap();
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(run.created_by.user_id.as_deref(), Some("u1"));
}

#[test]
fn cancelled_cannot_restart() {
    let store = MemoryRunStore::new();
    let id = new_pending(&store);
    store
        .transition(&id, RunStatus::Pending, RunStatus::Cancelled)
        .unwrap();
    let err = store
        .transition(&id, RunStatus::Cancelled, RunStatus::Running)
        .expect_err("illegal");
    assert_eq!(
        err,
        RunError::IllegalTransition {
            from: RunStatus::Cancelled,
            to: RunStatus::Running,
        }
    );
}

#[test]
fn succeeded_cannot_restart() {
    let store = MemoryRunStore::new();
    let id = new_pending(&store);
    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    store
        .transition(&id, RunStatus::Running, RunStatus::Succeeded)
        .unwrap();
    let err = store
        .transition(&id, RunStatus::Succeeded, RunStatus::Running)
        .expect_err("illegal");
    assert_eq!(
        err,
        RunError::IllegalTransition {
            from: RunStatus::Succeeded,
            to: RunStatus::Running,
        }
    );
}

#[test]
fn checkpoint_advances_step() {
    let store = MemoryRunStore::new();
    let id = new_pending(&store);
    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    store
        .checkpoint(&id, 1, json!({"ok": true}))
        .unwrap();
    let run = store.load(&id).unwrap();
    assert_eq!(run.current_step, 1);
    assert_eq!(run.last_checkpoint, Some(json!({"ok": true})));
}

#[test]
fn idempotent_create_returns_same_id() {
    let store = MemoryRunStore::new();
    let a = store
        .create(NewRun {
            kind: "batch".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: Some("k1".into()),
        })
        .unwrap();
    let b = store
        .create(NewRun {
            kind: "batch".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: Some("k1".into()),
        })
        .unwrap();
    assert_eq!(a, b);
}
