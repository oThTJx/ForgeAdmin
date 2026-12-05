//! Trigger deduplication (Plan 5 Task 6).

use std::sync::Arc;

use forge_kernel::core::Identity;
use forge_run::{
    MemoryDedupe, MemoryRunStore, RunTrigger, TriggerError, TriggerRequest,
};
use serde_json::json;

#[test]
fn identical_dedupe_key_creates_one_run() {
    let store = Arc::new(MemoryRunStore::new());
    let dedupe = Arc::new(MemoryDedupe::new());
    let trigger = RunTrigger::new(store, dedupe, true);

    let a = trigger
        .trigger(TriggerRequest {
            kind: "case.review".into(),
            input: json!({"n": 1}),
            dedupe_key: Some("batch-1".into()),
            created_by: Identity::default(),
            tenant: None,
        })
        .unwrap();
    let b = trigger
        .trigger(TriggerRequest {
            kind: "case.review".into(),
            input: json!({"n": 2}),
            dedupe_key: Some("batch-1".into()),
            created_by: Identity::default(),
            tenant: None,
        })
        .unwrap();
    assert!(a.created);
    assert!(!b.created);
    assert_eq!(a.run_id, b.run_id);
}

#[test]
fn disabled_trigger_fails_closed() {
    let store = Arc::new(MemoryRunStore::new());
    let dedupe = Arc::new(MemoryDedupe::new());
    let trigger = RunTrigger::new(store, dedupe, false);
    let err = trigger
        .trigger(TriggerRequest {
            kind: "case.review".into(),
            input: json!({}),
            dedupe_key: None,
            created_by: Identity::default(),
            tenant: None,
        })
        .unwrap_err();
    assert_eq!(err, TriggerError::Disabled);
}
