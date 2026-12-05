//! Run retention (Plan 5 Task 8).

use std::sync::Mutex;

use forge_kernel::core::Identity;
use forge_run::{
    apply_retention, MemoryRunStore, NewRun, RetentionPolicy, RunId, RunStatus, RunStore,
};
use serde_json::json;

fn seed(store: &MemoryRunStore, status: RunStatus) -> RunId {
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
    match status {
        RunStatus::Succeeded => {
            store
                .transition(&id, RunStatus::Running, RunStatus::Succeeded)
                .unwrap();
        }
        RunStatus::Failed => {
            store
                .transition(&id, RunStatus::Running, RunStatus::Failed)
                .unwrap();
            store
                .checkpoint(&id, 2, json!({"trace":"kept"}))
                .unwrap();
        }
        other => panic!("unsupported seed {other:?}"),
    }
    id
}

#[test]
fn expired_succeeded_purged_failed_keeps_trace() {
    let store = MemoryRunStore::new();
    let ok = seed(&store, RunStatus::Succeeded);
    let bad = seed(&store, RunStatus::Failed);

    let now = 1_700_000_000u64;
    // Succeeded finished 40 days ago; failed 10 days ago.
    store.set_completed_at(&ok, now - 40 * 86_400);
    store.set_completed_at(&bad, now - 10 * 86_400);

    let purged_artifacts = Mutex::new(Vec::<String>::new());
    let report = apply_retention(
        &store,
        &RetentionPolicy {
            completed_days: 30,
            failed_days: 90,
        },
        now,
        &mut |id| {
            purged_artifacts
                .lock()
                .unwrap()
                .push(id.0.clone());
        },
    );

    assert!(report.purged.iter().any(|id| id == &ok));
    assert!(!report.purged.iter().any(|id| id == &bad));
    assert!(report.retained_failed.iter().any(|id| id == &bad));
    assert!(store.load(&ok).is_err());
    let failed = store.load(&bad).unwrap();
    assert_eq!(failed.status, RunStatus::Failed);
    assert_eq!(failed.last_checkpoint, Some(json!({"trace":"kept"})));
    assert!(purged_artifacts.lock().unwrap().contains(&ok.0));
}
