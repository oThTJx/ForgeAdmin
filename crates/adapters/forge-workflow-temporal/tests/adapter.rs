use forge_contracts::workflow::WorkflowError;
use forge_contracts::workflow::{
    ActivityDefinition, ActivityInvocation, IdempotencyClass, StartWorkflow, WorkflowDefinition,
    WorkflowEngine, WorkflowSignal, WorkflowStatus,
};
use forge_workflow_temporal::{
    FailClosedTemporalClient, RecordingTemporalClient, TemporalClient, TemporalStartWorkflow,
    TemporalWorkflowEngine,
};
use serde_json::json;

fn def() -> WorkflowDefinition {
    WorkflowDefinition::new("order.fulfill", "orders-tq")
        .activity(ActivityDefinition::new("charge", IdempotencyClass::ExactlyOnce).with_retry(3))
}

#[tokio::test]
async fn maps_forge_ids_queues_and_activities_to_temporal_shaped_calls() {
    let client = RecordingTemporalClient::shared();
    let engine = TemporalWorkflowEngine::new("forge-dev", client.clone());
    engine.register(def()).expect("register");

    let handle = engine
        .start(StartWorkflow {
            workflow_id: "wf-t1".into(),
            definition_id: "order.fulfill".into(),
            input: json!({ "n": 1 }),
            search_attributes: Default::default(),
        })
        .await
        .expect("start");
    assert!(handle.run_id.starts_with("temporal-run-"));

    {
        let starts = client.starts.lock().expect("poison");
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0].namespace, "forge-dev");
        assert_eq!(starts[0].task_queue, "orders-tq");
        assert_eq!(starts[0].workflow_type, "order.fulfill");
        assert_eq!(starts[0].workflow_id, "wf-t1");
    }

    engine
        .signal(
            "wf-t1",
            WorkflowSignal {
                name: "approve".into(),
                payload: json!({ "ok": true }),
            },
        )
        .await
        .expect("signal");
    assert_eq!(client.signals.lock().expect("poison").len(), 1);

    engine
        .invoke_activity(
            "wf-t1",
            ActivityInvocation {
                activity: "charge".into(),
                attempt: 1,
                input: json!({ "cents": 100 }),
                idempotency_key: Some("k1".into()),
            },
        )
        .await
        .expect("activity");
    {
        let acts = client.activities.lock().expect("poison");
        assert_eq!(acts[0].activity_type, "charge");
        assert_eq!(acts[0].attempt, 1);
        assert_eq!(acts[0].idempotency_key.as_deref(), Some("k1"));
    }

    let canceled = engine.cancel("wf-t1").await.expect("cancel");
    assert_eq!(canceled.status, WorkflowStatus::Canceled);
    assert_eq!(
        client.cancels.lock().expect("poison")[0],
        ("forge-dev".into(), "wf-t1".into())
    );
}

#[tokio::test]
async fn rejects_non_idempotent_activities_when_retry_enabled() {
    let client = RecordingTemporalClient::shared();
    let engine = TemporalWorkflowEngine::new("forge-dev", client.clone());
    let bad = WorkflowDefinition::new("bad", "q")
        .activity(ActivityDefinition::new("email", IdempotencyClass::None).with_retry(5));
    let err = engine.register(bad).expect_err("reject");
    assert!(
        err.to_string().contains("idempotency") || err.to_string().contains("retry"),
        "{err}"
    );
    assert!(client.starts.lock().expect("poison").is_empty());
}

#[test]
fn production_client_is_fail_closed() {
    let client = FailClosedTemporalClient::shared();
    let err = client
        .start_workflow(TemporalStartWorkflow {
            namespace: "ns".into(),
            task_queue: "q".into(),
            workflow_type: "wf".into(),
            workflow_id: "id".into(),
            input: json!({}),
        })
        .expect_err("must refuse");
    assert!(matches!(err, WorkflowError::Message(_)));
    assert!(err.to_string().contains("unavailable"));
}

#[tokio::test]
async fn production_engine_refuses_start_without_sdk() {
    let engine = TemporalWorkflowEngine::production("forge-prod");
    engine.register(def()).expect("register");
    let err = engine
        .start(StartWorkflow {
            workflow_id: "wf-prod".into(),
            definition_id: "order.fulfill".into(),
            input: json!({}),
            search_attributes: Default::default(),
        })
        .await
        .expect_err("fail-closed");
    assert!(err.to_string().contains("unavailable"), "{err}");
}
