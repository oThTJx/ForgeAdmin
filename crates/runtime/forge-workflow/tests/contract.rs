use forge_workflow::{
    ActivityDefinition, ActivityInvocation, IdempotencyClass, MemoryWorkflowEngine, StartWorkflow,
    WorkflowDefinition, WorkflowEngine, WorkflowSignal, WorkflowStatus,
};
use serde_json::json;

fn order_workflow() -> WorkflowDefinition {
    WorkflowDefinition::new("order.fulfill", "orders")
        .activity(
            ActivityDefinition::new("charge", IdempotencyClass::ExactlyOnce)
                .with_retry(3),
        )
        .activity(ActivityDefinition::new("notify", IdempotencyClass::AtLeastOnce).with_retry(2))
        .activity(ActivityDefinition::new("audit_log", IdempotencyClass::None))
}

#[tokio::test]
async fn start_query_signal_cancel_complete_fail() {
    let engine = MemoryWorkflowEngine::new();
    engine.register(order_workflow()).expect("register");

    let started = engine
        .start(StartWorkflow {
            workflow_id: "wf-1".into(),
            definition_id: "order.fulfill".into(),
            input: json!({ "order_id": "o1" }),
            search_attributes: Default::default(),
        })
        .await
        .expect("start");
    assert_eq!(started.status, WorkflowStatus::Running);

    let signaled = engine
        .signal(
            "wf-1",
            WorkflowSignal {
                name: "pause".into(),
                payload: json!({ "reason": "review" }),
            },
        )
        .await
        .expect("signal");
    assert_eq!(signaled.status, WorkflowStatus::Running);

    let completed = engine
        .complete("wf-1", json!({ "ok": true }))
        .await
        .expect("complete");
    assert_eq!(completed.status, WorkflowStatus::Completed);
    assert_eq!(completed.result, Some(json!({ "ok": true })));

    engine.register(order_workflow()).expect("re-register");
    engine
        .start(StartWorkflow {
            workflow_id: "wf-2".into(),
            definition_id: "order.fulfill".into(),
            input: json!({}),
            search_attributes: Default::default(),
        })
        .await
        .expect("start2");
    let failed = engine
        .fail("wf-2", "boom".into())
        .await
        .expect("fail");
    assert_eq!(failed.status, WorkflowStatus::Failed);
    assert_eq!(failed.error.as_deref(), Some("boom"));

    engine
        .start(StartWorkflow {
            workflow_id: "wf-3".into(),
            definition_id: "order.fulfill".into(),
            input: json!({}),
            search_attributes: Default::default(),
        })
        .await
        .expect("start3");
    let canceled = engine.cancel("wf-3").await.expect("cancel");
    assert_eq!(canceled.status, WorkflowStatus::Canceled);

    let status = engine.status("wf-3").await.expect("status");
    assert_eq!(status.status, WorkflowStatus::Canceled);
}

#[tokio::test]
async fn activity_retry_requires_idempotency_class() {
    let engine = MemoryWorkflowEngine::new();
    let bad = WorkflowDefinition::new("bad", "q").activity(
        ActivityDefinition::new("side_effect", IdempotencyClass::None).with_retry(3),
    );
    let err = engine.register(bad).expect_err("must reject");
    assert!(
        err.to_string().contains("idempotency") || err.to_string().contains("retry"),
        "{err}"
    );

    engine.register(order_workflow()).expect("register");
    engine
        .start(StartWorkflow {
            workflow_id: "wf-act".into(),
            definition_id: "order.fulfill".into(),
            input: json!({}),
            search_attributes: Default::default(),
        })
        .await
        .expect("start");

    engine
        .invoke_activity(
            "wf-act",
            ActivityInvocation {
                activity: "charge".into(),
                attempt: 1,
                input: json!({ "amount": 10 }),
                idempotency_key: Some("charge-1".into()),
            },
        )
        .await
        .expect("first attempt");

    engine
        .invoke_activity(
            "wf-act",
            ActivityInvocation {
                activity: "charge".into(),
                attempt: 2,
                input: json!({ "amount": 10 }),
                idempotency_key: Some("charge-1".into()),
            },
        )
        .await
        .expect("retry ok");

    let rejected = engine
        .invoke_activity(
            "wf-act",
            ActivityInvocation {
                activity: "audit_log".into(),
                attempt: 2,
                input: json!({}),
                idempotency_key: None,
            },
        )
        .await
        .expect_err("non-idempotent retry");
    assert!(rejected.to_string().contains("idempotent"), "{rejected}");
}
